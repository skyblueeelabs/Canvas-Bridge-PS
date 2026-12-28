use std::fs::{self, File, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, OnceLock, RwLock};

use chrono::{Duration, Local, NaiveDate, Utc};
use serde::Serialize;
use tauri::{AppHandle, Emitter};

const LOG_RETENTION_DAYS: i64 = 14;

static LOG_DIR: OnceLock<RwLock<PathBuf>> = OnceLock::new();
static APP_HANDLE: OnceLock<AppHandle> = OnceLock::new();
static LOG_TX: OnceLock<mpsc::Sender<LogWriteMsg>> = OnceLock::new();
static EVENT_SEQ: AtomicU64 = AtomicU64::new(1);

enum LogWriteMsg {
    Line {
        dir: PathBuf,
        date_str: String,
        line: String,
    },
    Prune(PathBuf),
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogEntry {
    pub id: String,
    pub time: String,
    pub level: String,
    pub text: String,
    pub detail: Option<String>,
}

fn ensure_writer_tx() -> &'static mpsc::Sender<LogWriteMsg> {
    LOG_TX.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<LogWriteMsg>();
        let _ = std::thread::Builder::new()
            .name("cb-logger".to_string())
            .spawn(move || {
                let mut open_key: Option<(PathBuf, String)> = None;
                let mut writer: Option<BufWriter<File>> = None;

                while let Ok(msg) = rx.recv() {
                    match msg {
                        LogWriteMsg::Prune(dir) => {
                            prune_old_logs(&dir);
                        }
                        LogWriteMsg::Line {
                            dir,
                            date_str,
                            line,
                        } => {
                            write_line_buffered(&mut open_key, &mut writer, dir, date_str, &line);
                            // 排空同批次已到达的日志后再统一 flush，降低系统调用次数
                            while let Ok(next) = rx.try_recv() {
                                match next {
                                    LogWriteMsg::Prune(d) => prune_old_logs(&d),
                                    LogWriteMsg::Line {
                                        dir: d,
                                        date_str: ds,
                                        line: l,
                                    } => {
                                        write_line_buffered(&mut open_key, &mut writer, d, ds, &l);
                                    }
                                }
                            }
                            if let Some(ref mut w) = writer {
                                let _ = w.flush();
                            }
                        }
                    }
                }
            });
        tx
    })
}

fn write_line_buffered(
    open_key: &mut Option<(PathBuf, String)>,
    writer: &mut Option<BufWriter<File>>,
    dir: PathBuf,
    date_str: String,
    line: &str,
) {
    let need_reopen = open_key
        .as_ref()
        .map(|(d, ds)| d != &dir || ds != &date_str)
        .unwrap_or(true);
    if need_reopen {
        if let Some(ref mut w) = writer {
            let _ = w.flush();
        }
        *writer = None;
        let _ = fs::create_dir_all(&dir);
        let path = dir.join(format!("app-{}.log", date_str));
        if let Ok(file) = OpenOptions::new().create(true).append(true).open(&path) {
            *writer = Some(BufWriter::with_capacity(8192, file));
            *open_key = Some((dir, date_str));
        }
    }
    if let Some(ref mut w) = writer {
        let _ = w.write_all(line.as_bytes());
    }
}

fn prune_old_logs(dir: &PathBuf) {
    let cutoff = Local::now().date_naive() - Duration::days(LOG_RETENTION_DAYS);
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if let Some(date_str) = name
            .strip_prefix("app-")
            .and_then(|s| s.strip_suffix(".log"))
        {
            if let Ok(d) = NaiveDate::parse_from_str(date_str, "%Y-%m-%d") {
                if d < cutoff {
                    let _ = fs::remove_file(&path);
                }
            }
        }
    }
}

pub fn set_dir(dir: PathBuf) {
    let dir_for_prune = dir.clone();
    match LOG_DIR.get() {
        Some(lock) => {
            if let Ok(mut guard) = lock.write() {
                *guard = dir;
            }
        }
        None => {
            let _ = LOG_DIR.set(RwLock::new(dir));
        }
    }
    // 异步清理旧日志，不阻塞启动主线程
    let _ = ensure_writer_tx().send(LogWriteMsg::Prune(dir_for_prune));
}

pub fn attach_app(app: AppHandle) {
    let _ = APP_HANDLE.set(app);
}

fn read_dir_path() -> Option<PathBuf> {
    let lock = LOG_DIR.get()?;
    lock.read().ok().map(|guard| guard.clone())
}

pub fn current_dir() -> Option<PathBuf> {
    read_dir_path()
}

pub fn current_file() -> Option<PathBuf> {
    let dir = read_dir_path()?;
    if dir.as_os_str().is_empty() {
        return None;
    }
    Some(dir.join(format!("app-{}.log", Local::now().format("%Y-%m-%d"))))
}

pub fn log(level: &str, text: &str, detail: Option<&str>) {
    let now = Local::now();
    let detail_clean = detail
        .map(|d| d.replace(['\r', '\n'], " | "))
        .filter(|d| !d.trim().is_empty());
    if let Some(dir) = read_dir_path() {
        if !dir.as_os_str().is_empty() {
            let date_str = now.format("%Y-%m-%d").to_string();
            let line = match &detail_clean {
                Some(d) => format!(
                    "{} [{}] {} | {}\n",
                    now.format("%Y-%m-%d %H:%M:%S"),
                    level.to_uppercase(),
                    text,
                    d
                ),
                None => format!(
                    "{} [{}] {}\n",
                    now.format("%Y-%m-%d %H:%M:%S"),
                    level.to_uppercase(),
                    text
                ),
            };
            let _ = ensure_writer_tx().send(LogWriteMsg::Line {
                dir,
                date_str,
                line,
            });
        }
    }
    if let Some(app) = APP_HANDLE.get() {
        let seq = EVENT_SEQ.fetch_add(1, Ordering::Relaxed);
        let entry = LogEntry {
            id: format!("be_{}_{}", Utc::now().timestamp_millis(), seq),
            time: now.format("%H:%M:%S").to_string(),
            level: level.to_string(),
            text: text.to_string(),
            detail: detail_clean,
        };
        let _ = app.emit("app:log", &entry);
    }
}

pub fn info(text: &str, detail: Option<&str>) {
    log("info", text, detail);
}

pub fn ok(text: &str, detail: Option<&str>) {
    log("ok", text, detail);
}

pub fn warn(text: &str, detail: Option<&str>) {
    log("warn", text, detail);
}

pub fn error(text: &str, detail: Option<&str>) {
    log("error", text, detail);
}

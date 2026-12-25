use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock, RwLock};

use chrono::{Duration, Local, NaiveDate, Utc};
use serde::Serialize;
use tauri::{AppHandle, Emitter};

const LOG_RETENTION_DAYS: i64 = 14;

static LOG_DIR: OnceLock<RwLock<PathBuf>> = OnceLock::new();
static APP_HANDLE: OnceLock<AppHandle> = OnceLock::new();
static WRITE_LOCK: Mutex<()> = Mutex::new(());
static EVENT_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogEntry {
    pub id: String,
    pub time: String,
    pub level: String,
    pub text: String,
    pub detail: Option<String>,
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
    prune_old_logs(&dir);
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
            let _guard = WRITE_LOCK.lock();
            let _ = fs::create_dir_all(&dir);
            let path = dir.join(format!("app-{}.log", now.format("%Y-%m-%d")));
            if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) {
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
                let _ = file.write_all(line.as_bytes());
            }
        }
    }
    if let Some(app) = APP_HANDLE.get() {
        let seq = EVENT_SEQ.fetch_add(1, Ordering::Relaxed);
        let entry = LogEntry {
            id: format!(
                "be_{}_{}",
                Utc::now().timestamp_millis(),
                seq
            ),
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

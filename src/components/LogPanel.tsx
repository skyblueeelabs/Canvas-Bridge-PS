import React, { useMemo, useState } from "react";
import { useLogs } from "../stores/runtimeStores";
import type { LogLevel } from "../types";

const LEVEL_LABEL: Record<string, string> = {
  info: "信息",
  ok: "成功",
  warn: "提示",
  error: "错误"
};

interface LogPanelProps {
  onClear: () => void;
  onOpenLogsDir: () => void;
}

export const LogPanel: React.FC<LogPanelProps> = React.memo(({ onClear, onOpenLogsDir }) => {
  const logs = useLogs();
  const [copied, setCopied] = useState(false);
  const [levelFilter, setLevelFilter] = useState<"all" | LogLevel>("all");
  const [keyword, setKeyword] = useState("");

  const counts = useMemo(() => {
    const c = { all: logs.length, info: 0, ok: 0, warn: 0, error: 0 };
    for (const l of logs) {
      if (l.level in c) {
        c[l.level as LogLevel] += 1;
      }
    }
    return c;
  }, [logs]);

  const filteredLogs = useMemo(() => {
    const kw = keyword.trim().toLowerCase();
    return logs.filter((l) => {
      if (levelFilter !== "all" && l.level !== levelFilter) return false;
      if (!kw) return true;
      return (
        l.text.toLowerCase().includes(kw) ||
        (l.detail && l.detail.toLowerCase().includes(kw)) ||
        l.time.toLowerCase().includes(kw)
      );
    });
  }, [logs, levelFilter, keyword]);

  const handleCopy = async () => {
    const source = filteredLogs.length > 0 ? filteredLogs : logs;
    const text = source
      .slice()
      .reverse()
      .map((l) => {
        const level = LEVEL_LABEL[l.level] || l.level;
        return `[${l.time}] [${level}] ${l.text}${l.detail ? ` | ${l.detail}` : ""}`;
      })
      .join("\n");
    try {
      await navigator.clipboard.writeText(text);
    } catch {
      const ta = document.createElement("textarea");
      ta.value = text;
      ta.style.position = "fixed";
      ta.style.opacity = "0";
      document.body.appendChild(ta);
      ta.select();
      try {
        document.execCommand("copy");
      } catch {
        // ignore clipboard fallback errors
      }
      document.body.removeChild(ta);
    }
    setCopied(true);
    window.setTimeout(() => setCopied(false), 1600);
  };

  return (
    <div className="log-console">
      <div className="log-console-head">
        <div className="log-console-top">
          <div className="log-console-title-wrap">
            <span className="wb-stage-eyebrow">运行控制台</span>
            <span className="label">
              {filteredLogs.length === logs.length
                ? `本次会话 ${logs.length} 条`
                : `筛选 ${filteredLogs.length} / ${logs.length} 条`}
            </span>
          </div>
          <div className="row wrap gap-4">
            <button
              type="button"
              className="btn btn-xs btn-tint"
              disabled={logs.length === 0}
              title="复制当前显示的日志，可直接发给排查人员"
              onClick={handleCopy}
            >
              {copied ? "✓ 已复制" : "复制日志"}
            </button>
            <button
              type="button"
              className="btn btn-xs"
              title="打开软件数据目录下的 logs 文件夹（自动按天写入 app-日期.log）"
              onClick={onOpenLogsDir}
            >
              日志目录
            </button>
            <button
              type="button"
              className="btn btn-xs btn-ghost"
              disabled={logs.length === 0}
              onClick={onClear}
            >
              清空日志
            </button>
          </div>
        </div>

        <div className="log-console-toolbar">
          <div className="log-level-filters" role="group" aria-label="日志级别筛选">
            {(
              [
                ["all", "全部", counts.all],
                ["error", "错误", counts.error],
                ["warn", "提示", counts.warn],
                ["ok", "成功", counts.ok],
                ["info", "信息", counts.info]
              ] as const
            ).map(([lv, label, cnt]) => (
              <button
                key={lv}
                type="button"
                className={`log-filter-pill level-${lv} ${levelFilter === lv ? "active" : ""}`}
                onClick={() => setLevelFilter(lv)}
              >
                <span>{label}</span>
                <span className="log-filter-cnt">{cnt}</span>
              </button>
            ))}
          </div>
          <div className="log-search-wrap">
            <input
              type="search"
              className="input log-search-input"
              value={keyword}
              onChange={(e) => setKeyword(e.target.value)}
              placeholder="过滤关键词、模型名、任务 ID 或报错…"
            />
          </div>
        </div>

        <div className="log-console-hint">
          日志会异步缓冲写入「软件数据目录\logs\app-日期.log」，重启后仍保留；反馈报错时复制日志或直接发该日志文件即可。
        </div>
      </div>

      <div className="log-console-body">
        {logs.length === 0 ? (
          <div className="empty-box">暂无日志。捕获、生成、回贴与桥接状态变化都会记录在这里。</div>
        ) : filteredLogs.length === 0 ? (
          <div className="empty-box">当前筛选条件下暂无匹配日志。</div>
        ) : (
          <div className="log-list">
            {filteredLogs.map((l) => (
              <div key={l.id} className={`log-row log-${l.level}`}>
                <span className="log-time">{l.time}</span>
                <span className={`log-level log-level-${l.level}`}>
                  {LEVEL_LABEL[l.level] || l.level}
                </span>
                <div className="log-body">
                  <div className="log-text">{l.text}</div>
                  {l.detail && <div className="log-detail">{l.detail}</div>}
                </div>
              </div>
            ))}
          </div>
        )}
      </div>
    </div>
  );
});

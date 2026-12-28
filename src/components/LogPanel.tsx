import React, { useState } from "react";
import { useLogs } from "../stores/runtimeStores";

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

  const handleCopy = async () => {
    const text = logs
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
    <div className="stack gap-8">
      <div className="row between wrap gap-6">
        <span className="label">运行日志（本次会话 {logs.length} 条）</span>
        <div className="row gap-4">
          <button
            type="button"
            className="btn btn-xs"
            disabled={logs.length === 0}
            title="复制当前会话全部日志，可直接发给排查人员"
            onClick={handleCopy}
          >
            {copied ? "已复制" : "复制日志"}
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
      <div className="backup-hint">
        日志会异步缓冲写入「软件数据目录\logs\app-日期.log」，重启后仍保留；反馈报错时复制日志或直接发该日志文件即可。
      </div>
      {logs.length === 0 ? (
        <div className="empty-box">暂无日志。捕获、生成、回贴与桥接状态变化都会记录在这里。</div>
      ) : (
        <div className="log-list">
          {logs.map((l) => (
            <div key={l.id} className={`log-row log-${l.level}`}>
              <span className="log-time">{l.time}</span>
              <span className={`log-level log-level-${l.level}`}>{LEVEL_LABEL[l.level] || l.level}</span>
              <div className="log-body">
                <div className="log-text">{l.text}</div>
                {l.detail && <div className="log-detail">{l.detail}</div>}
              </div>
            </div>
          ))}
        </div>
      )}
    </div>
  );
});

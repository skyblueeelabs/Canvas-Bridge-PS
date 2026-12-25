import React, { useEffect, useState } from "react";
import { Update } from "@tauri-apps/plugin-updater";
import { relaunch } from "@tauri-apps/plugin-process";
import type { UpdateMetadata } from "../types";

interface UpdateModalProps {
  open: boolean;
  metadata: UpdateMetadata | null;
  onSkip: (version: string) => void;
  onClose: () => void;
}

export const UpdateModal: React.FC<UpdateModalProps> = ({
  open,
  metadata,
  onSkip,
  onClose
}) => {
  const [phase, setPhase] = useState<"idle" | "downloading" | "installing" | "ready" | "error">(
    "idle"
  );
  const [downloaded, setDownloaded] = useState(0);
  const [total, setTotal] = useState(0);
  const [errorText, setErrorText] = useState("");

  useEffect(() => {
    if (open) {
      setPhase("idle");
      setDownloaded(0);
      setTotal(0);
      setErrorText("");
    }
  }, [open, metadata?.version]);

  useEffect(() => {
    if (!open) return;
    const onKey = (ev: KeyboardEvent) => {
      if (ev.key === "Escape" && phase !== "downloading" && phase !== "installing") {
        onClose();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [open, phase, onClose]);

  if (!open || !metadata) return null;

  const pct = total > 0 ? Math.min(100, Math.round((downloaded / total) * 100)) : 0;
  const mb = (bytes: number) => `${(bytes / (1024 * 1024)).toFixed(1)} MB`;

  const handleInstall = async () => {
    setPhase("downloading");
    setErrorText("");
    setDownloaded(0);
    setTotal(0);
    try {
      const update = new Update({
        rid: metadata.rid,
        currentVersion: metadata.currentVersion,
        version: metadata.version,
        date: metadata.date ?? undefined,
        body: metadata.body ?? undefined,
        rawJson: metadata.rawJson
      });
      await update.downloadAndInstall((event) => {
        if (event.event === "Started") {
          setTotal(event.data.contentLength || 0);
        } else if (event.event === "Progress") {
          setDownloaded((prev) => prev + event.data.chunkLength);
        } else if (event.event === "Finished") {
          setPhase("installing");
        }
      });
      setPhase("ready");
    } catch (e) {
      setPhase("error");
      setErrorText(String(e));
    }
  };

  const handleRelaunch = async () => {
    try {
      await relaunch();
    } catch (e) {
      setErrorText(`重启失败，请手动重新打开软件：${String(e)}`);
    }
  };

  return (
    <div
      className="modal-overlay"
      onMouseDown={() => {
        if (phase !== "downloading" && phase !== "installing") onClose();
      }}
    >
      <div className="modal-sheet update-sheet" onMouseDown={(e) => e.stopPropagation()}>
        <div className="modal-head">
          <div>
            <strong>发现新版本 v{metadata.version}</strong>
            <span className="muted-inline">当前 v{metadata.currentVersion}</span>
          </div>
          <button
            type="button"
            className="btn btn-sm btn-ghost"
            disabled={phase === "downloading" || phase === "installing"}
            onClick={onClose}
          >
            关闭
          </button>
        </div>

        <div className="update-notes-box">
          {metadata.body?.trim() || "包含常规功能改进与稳定性修复。"}
        </div>

        {(phase === "downloading" || phase === "installing") && (
          <div className="stack gap-4">
            <div className="row between muted-xs">
              <span>
                {phase === "installing" ? "正在校验签名并安装更新…" : "正在下载更新包…"}
              </span>
              <span>
                {total > 0 ? `${pct}% · ${mb(downloaded)} / ${mb(total)}` : mb(downloaded)}
              </span>
            </div>
            <div className="update-progress-track">
              <div
                className="update-progress-bar"
                style={{ width: `${phase === "installing" ? 100 : Math.max(4, pct)}%` }}
              />
            </div>
          </div>
        )}

        {phase === "ready" && (
          <div className="backup-hint">
            更新包已校验并安装完成，点击「立即重启」即可启用新版本。
          </div>
        )}

        {errorText && <div className="task-error">{errorText}</div>}

        <div className="row between wrap gap-6 pt-4">
          <button
            type="button"
            className="btn btn-xs btn-ghost"
            disabled={phase === "downloading" || phase === "installing"}
            onClick={() => {
              onSkip(metadata.version);
              onClose();
            }}
          >
            跳过此版本
          </button>
          <div className="row gap-6">
            {phase === "ready" ? (
              <button type="button" className="btn btn-sm btn-primary" onClick={handleRelaunch}>
                立即重启
              </button>
            ) : (
              <>
                <button
                  type="button"
                  className="btn btn-sm"
                  disabled={phase === "downloading" || phase === "installing"}
                  onClick={onClose}
                >
                  稍后提醒
                </button>
                <button
                  type="button"
                  className="btn btn-sm btn-primary"
                  disabled={phase === "downloading" || phase === "installing"}
                  onClick={handleInstall}
                >
                  {phase === "downloading"
                    ? "下载中…"
                    : phase === "installing"
                      ? "安装中…"
                      : phase === "error"
                        ? "重试下载"
                        : "立即下载并安装"}
                </button>
              </>
            )}
          </div>
        </div>
      </div>
    </div>
  );
};

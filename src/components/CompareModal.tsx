import React, { useEffect, useRef, useState } from "react";
import type { GeneratedImage, SelectionBounds } from "../types";
import { protocolFullUrlFrom } from "../stores/runtimeStores";

interface CompareModalProps {
  open: boolean;
  generated: GeneratedImage | null;
  generatedFullUrl?: string | null;
  results?: GeneratedImage[];
  originalUrl?: string | null;
  modelName: string;
  bounds?: SelectionBounds | null;
  defaultFitMode: string;
  onSwitchImage?: (image: GeneratedImage) => void;
  onPlace: (fitMode: string, preserveAspect: boolean) => void;
  onClose: () => void;
}

const MIN_ZOOM = 1;
const MAX_ZOOM = 5;

export const CompareModal: React.FC<CompareModalProps> = React.memo(({
  open,
  generated,
  generatedFullUrl,
  results = [],
  originalUrl,
  modelName,
  bounds,
  defaultFitMode,
  onSwitchImage,
  onPlace,
  onClose
}) => {
  const [zoom, setZoom] = useState(1);
  const [fitMode, setFitMode] = useState(defaultFitMode || "selection");
  const [preserveAspect, setPreserveAspect] = useState(false);
  const [blinkOriginal, setBlinkOriginal] = useState(false);

  const stageRef = useRef<HTMLDivElement>(null);
  const sliderRef = useRef<HTMLInputElement>(null);
  const splitRef = useRef(50);
  const panRef = useRef({ x: 0, y: 0 });
  const zoomRef = useRef(1);
  const rafIdRef = useRef<number | null>(null);
  const dragModeRef = useRef<"none" | "split" | "pan">("none");
  const panStartRef = useRef({ x: 0, y: 0, panX: 0, panY: 0 });

  // 144Hz GPU 直驱：拖拽滑块/缩放平移仅更新 DOM CSS 变量，0 次 React 重渲染
  const flushVisualVars = () => {
    rafIdRef.current = null;
    const el = stageRef.current;
    if (!el) return;
    el.style.setProperty("--cb-split", `${splitRef.current}%`);
    el.style.setProperty("--cb-tx", `${panRef.current.x}px`);
    el.style.setProperty("--cb-ty", `${panRef.current.y}px`);
    el.style.setProperty("--cb-scale", `${zoomRef.current}`);
    if (sliderRef.current) {
      sliderRef.current.value = String(Math.round(splitRef.current));
    }
  };

  const scheduleVisualFlush = () => {
    if (rafIdRef.current === null) {
      rafIdRef.current = window.requestAnimationFrame(flushVisualVars);
    }
  };

  useEffect(() => {
    if (open) {
      splitRef.current = 50;
      panRef.current = { x: 0, y: 0 };
      zoomRef.current = 1;
      setZoom(1);
      setBlinkOriginal(false);
      setFitMode(defaultFitMode || "selection");
      scheduleVisualFlush();
    }
    return () => {
      if (rafIdRef.current !== null) {
        window.cancelAnimationFrame(rafIdRef.current);
        rafIdRef.current = null;
      }
    };
  }, [open, generated?.id, defaultFitMode]);

  useEffect(() => {
    if (!open) return;
    const onKeyDown = (ev: KeyboardEvent) => {
      if (ev.key === "Escape") {
        onClose();
      } else if (ev.code === "Space" && originalUrl && !ev.repeat) {
        ev.preventDefault();
        setBlinkOriginal(true);
      } else if (ev.key === "0" && (ev.ctrlKey || ev.metaKey)) {
        ev.preventDefault();
        zoomRef.current = 1;
        panRef.current = { x: 0, y: 0 };
        setZoom(1);
        scheduleVisualFlush();
      } else if (results.length > 1 && generated && onSwitchImage) {
        const idx = results.findIndex((r) => r.id === generated.id);
        if (idx < 0) return;
        if (ev.key === "ArrowLeft") {
          ev.preventDefault();
          onSwitchImage(results[(idx - 1 + results.length) % results.length]);
        } else if (ev.key === "ArrowRight") {
          ev.preventDefault();
          onSwitchImage(results[(idx + 1) % results.length]);
        }
      }
    };
    const onKeyUp = (ev: KeyboardEvent) => {
      if (ev.code === "Space") {
        setBlinkOriginal(false);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("keyup", onKeyUp);
    return () => {
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("keyup", onKeyUp);
    };
  }, [open, generated, results, originalUrl, onSwitchImage, onClose]);

  if (!open || !generated) return null;

  const displayModel = generated.model || modelName;
  const generatedSrc =
    generatedFullUrl ||
    protocolFullUrlFrom(generated.previewDataUrl) ||
    generated.previewDataUrl;

  const clampPan = (x: number, y: number, z: number) => {
    if (z <= 1) return { x: 0, y: 0 };
    const rect = stageRef.current?.getBoundingClientRect();
    if (!rect) return { x, y };
    const maxX = (rect.width * (z - 1)) / 2;
    const maxY = (rect.height * (z - 1)) / 2;
    return {
      x: Math.max(-maxX, Math.min(maxX, x)),
      y: Math.max(-maxY, Math.min(maxY, y))
    };
  };

  const applyZoom = (nextZoom: number) => {
    const clamped = Math.max(MIN_ZOOM, Math.min(MAX_ZOOM, Math.round(nextZoom * 100) / 100));
    zoomRef.current = clamped;
    panRef.current = clampPan(panRef.current.x, panRef.current.y, clamped);
    setZoom(clamped);
    scheduleVisualFlush();
  };

  const updateSplitFromClientX = (clientX: number) => {
    const rect = stageRef.current?.getBoundingClientRect();
    if (!rect || rect.width <= 0) return;
    const pct = ((clientX - rect.left) / rect.width) * 100;
    splitRef.current = Math.max(0, Math.min(100, pct));
    scheduleVisualFlush();
  };

  const canvasStyle: React.CSSProperties = {
    transform: "translate3d(var(--cb-tx, 0px), var(--cb-ty, 0px), 0) scale(var(--cb-scale, 1))"
  };

  return (
    <div className="modal-overlay" onMouseDown={onClose}>
      <div className="modal-sheet modal-wide" onMouseDown={(e) => e.stopPropagation()}>
        <div className="modal-head">
          <div className="row wrap gap-6">
            <strong>效果预览</strong>
            <span className="muted-inline">
              {displayModel} · {generated.width}×{generated.height}
            </span>
          </div>
          <div className="row gap-4">
            <div className="zoom-controls">
              <button
                type="button"
                className="btn btn-xs"
                disabled={zoom <= MIN_ZOOM}
                title="缩小"
                onClick={() => applyZoom(zoom / 1.25)}
              >
                −
              </button>
              <button
                type="button"
                className={`btn btn-xs ${zoom === 1 ? "btn-tint" : ""}`}
                title="重置为适应窗口 (100%)"
                onClick={() => applyZoom(1)}
              >
                {Math.round(zoom * 100)}%
              </button>
              <button
                type="button"
                className={`btn btn-xs ${zoom === 2 ? "btn-tint" : ""}`}
                title="放大到 200% 查看细节"
                onClick={() => applyZoom(2)}
              >
                2×
              </button>
              <button
                type="button"
                className="btn btn-xs"
                disabled={zoom >= MAX_ZOOM}
                title="放大（也可用鼠标滚轮缩放）"
                onClick={() => applyZoom(zoom * 1.25)}
              >
                ＋
              </button>
            </div>
            <button type="button" className="btn btn-sm btn-ghost" onClick={onClose}>
              关闭
            </button>
          </div>
        </div>

        <div
          className={`compare-stage ${zoom > 1 ? "zoomed" : originalUrl ? "comparing" : ""}`}
          ref={stageRef}
          onWheel={(e) => {
            e.preventDefault();
            const factor = e.deltaY < 0 ? 1.18 : 1 / 1.18;
            applyZoom(zoomRef.current * factor);
          }}
          onPointerDown={(e) => {
            if (zoomRef.current > 1) {
              dragModeRef.current = "pan";
              panStartRef.current = {
                x: e.clientX,
                y: e.clientY,
                panX: panRef.current.x,
                panY: panRef.current.y
              };
              e.currentTarget.setPointerCapture(e.pointerId);
            } else if (originalUrl) {
              dragModeRef.current = "split";
              e.currentTarget.setPointerCapture(e.pointerId);
              updateSplitFromClientX(e.clientX);
            }
          }}
          onPointerMove={(e) => {
            if (dragModeRef.current === "split" && originalUrl) {
              updateSplitFromClientX(e.clientX);
            } else if (dragModeRef.current === "pan") {
              const dx = e.clientX - panStartRef.current.x;
              const dy = e.clientY - panStartRef.current.y;
              panRef.current = clampPan(
                panStartRef.current.panX + dx,
                panStartRef.current.panY + dy,
                zoomRef.current
              );
              scheduleVisualFlush();
            }
          }}
          onPointerUp={(e) => {
            dragModeRef.current = "none";
            try {
              e.currentTarget.releasePointerCapture(e.pointerId);
            } catch {
              // ignore
            }
          }}
          onPointerCancel={() => {
            dragModeRef.current = "none";
          }}
          onDoubleClick={() => {
            if (zoomRef.current > 1) {
              applyZoom(1);
            } else if (originalUrl) {
              splitRef.current = 50;
              scheduleVisualFlush();
            }
          }}
        >
          <div className="compare-canvas" style={canvasStyle}>
            <img
              src={generatedSrc}
              alt="Generated"
              className="compare-img"
              decoding="async"
              draggable={false}
            />
          </div>
          {originalUrl && (
            <div
              className="compare-overlay"
              style={{
                clipPath: blinkOriginal
                  ? "inset(0 0% 0 0)"
                  : "inset(0 calc(100% - var(--cb-split, 50%)) 0 0)"
              }}
            >
              <div className="compare-canvas" style={canvasStyle}>
                <img
                  src={originalUrl}
                  alt="Original"
                  className="compare-img"
                  decoding="async"
                  draggable={false}
                />
              </div>
            </div>
          )}
          {originalUrl && (
            <div
              className="compare-divider"
              style={{ left: "var(--cb-split, 50%)", opacity: blinkOriginal ? 0 : 1 }}
              onPointerDown={(e) => {
                e.stopPropagation();
                dragModeRef.current = "split";
                stageRef.current?.setPointerCapture(e.pointerId);
                updateSplitFromClientX(e.clientX);
              }}
            >
              <span className="compare-handle" title="左右拖动对比原图与 AI 生成" />
            </div>
          )}
          <span className="compare-hint-pill">
            {blinkOriginal
              ? "正在查看原图（松开空格恢复）"
              : zoom > 1
                ? "拖动平移 · 滚轮缩放 · 按住空格眨眼看原图 · 双击复原"
                : originalUrl
                  ? "左右拖动对比 · 按住空格眨眼看原图 · 滚轮放大细节"
                  : "滚轮放大查看细节"}
          </span>
        </div>

        {originalUrl && (
          <div className="compare-slider-row">
            <span className="muted-xs">原图</span>
            <input
              ref={sliderRef}
              type="range"
              min={0}
              max={100}
              defaultValue={50}
              onInput={(e) => {
                splitRef.current = Number((e.target as HTMLInputElement).value);
                scheduleVisualFlush();
              }}
            />
            <span className="muted-xs">AI 生成</span>
          </div>
        )}

        {results.length > 1 && (
          <div className="compare-thumbs">
            {results.map((img, idx) => (
              <button
                key={img.id}
                type="button"
                className={`compare-thumb ${img.id === generated.id ? "active" : ""}`}
                title={img.model ? `${img.model} · ${img.providerName || ""}` : `第 ${idx + 1} 张`}
                onClick={() => onSwitchImage?.(img)}
              >
                <img src={img.previewDataUrl} alt={`result-${idx + 1}`} loading="lazy" decoding="async" />
                <span>{img.model || `#${idx + 1}`}</span>
              </button>
            ))}
          </div>
        )}

        <div className="row between wrap gap-6">
          <div className="row wrap gap-6">
            <div className="segmented compact">
              <button
                type="button"
                className={`seg-btn ${fitMode === "selection" ? "active" : ""}`}
                disabled={!bounds}
                onClick={() => setFitMode("selection")}
              >
                贴合选区
              </button>
              <button
                type="button"
                className={`seg-btn ${fitMode === "canvas" ? "active" : ""}`}
                onClick={() => setFitMode("canvas")}
              >
                铺满画布
              </button>
              <button
                type="button"
                className={`seg-btn ${fitMode === "center" ? "active" : ""}`}
                onClick={() => setFitMode("center")}
              >
                居中置入
              </button>
            </div>
            {fitMode !== "center" && (
              <label className="check-label" title="开启后按原图比例等比缩放，避免拉伸变形">
                <input
                  type="checkbox"
                  checked={preserveAspect}
                  onChange={(e) => setPreserveAspect(e.target.checked)}
                />
                <span>保持比例</span>
              </label>
            )}
          </div>
          <button
            type="button"
            className="btn btn-primary"
            onClick={() => {
              onPlace(fitMode, preserveAspect);
              onClose();
            }}
          >
            回贴到 Photoshop
          </button>
        </div>
      </div>
    </div>
  );
});

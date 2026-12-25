import React, { useEffect, useRef, useState } from "react";
import type { GeneratedImage, SelectionBounds } from "../types";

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

export const CompareModal: React.FC<CompareModalProps> = ({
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
  const [split, setSplit] = useState(50);
  const [zoom, setZoom] = useState(1);
  const [pan, setPan] = useState({ x: 0, y: 0 });
  const [fitMode, setFitMode] = useState(defaultFitMode || "selection");
  const [preserveAspect, setPreserveAspect] = useState(false);

  const stageRef = useRef<HTMLDivElement>(null);
  const dragModeRef = useRef<"none" | "split" | "pan">("none");
  const panStartRef = useRef({ x: 0, y: 0, panX: 0, panY: 0 });

  useEffect(() => {
    if (open) {
      setSplit(50);
      setZoom(1);
      setPan({ x: 0, y: 0 });
      setFitMode(defaultFitMode || "selection");
    }
  }, [open, generated?.id, defaultFitMode]);

  useEffect(() => {
    if (!open) return;
    const onKey = (ev: KeyboardEvent) => {
      if (ev.key === "Escape") {
        onClose();
      } else if (ev.key === "0" && (ev.ctrlKey || ev.metaKey)) {
        ev.preventDefault();
        setZoom(1);
        setPan({ x: 0, y: 0 });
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
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [open, generated, results, onSwitchImage, onClose]);

  if (!open || !generated) return null;

  const displayModel = generated.model || modelName;
  const generatedSrc = generatedFullUrl || generated.previewDataUrl;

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
    setZoom(clamped);
    setPan((prev) => clampPan(prev.x, prev.y, clamped));
  };

  const updateSplitFromClientX = (clientX: number) => {
    const rect = stageRef.current?.getBoundingClientRect();
    if (!rect || rect.width <= 0) return;
    const pct = ((clientX - rect.left) / rect.width) * 100;
    setSplit(Math.max(0, Math.min(100, Math.round(pct))));
  };

  const canvasTransform = `translate(${pan.x}px, ${pan.y}px) scale(${zoom})`;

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
            applyZoom(zoom * factor);
          }}
          onPointerDown={(e) => {
            if (zoom > 1) {
              dragModeRef.current = "pan";
              panStartRef.current = { x: e.clientX, y: e.clientY, panX: pan.x, panY: pan.y };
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
              setPan(clampPan(panStartRef.current.panX + dx, panStartRef.current.panY + dy, zoom));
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
            if (zoom > 1) {
              applyZoom(1);
            } else if (originalUrl) {
              setSplit(50);
            }
          }}
        >
          <div className="compare-canvas" style={{ transform: canvasTransform }}>
            <img
              src={generatedSrc}
              alt="Generated"
              className="compare-img"
              draggable={false}
            />
          </div>
          {originalUrl && (
            <div
              className="compare-overlay"
              style={{ clipPath: `inset(0 ${100 - split}% 0 0)` }}
            >
              <div className="compare-canvas" style={{ transform: canvasTransform }}>
                <img
                  src={originalUrl}
                  alt="Original"
                  className="compare-img"
                  draggable={false}
                />
              </div>
            </div>
          )}
          {originalUrl && (
            <div
              className="compare-divider"
              style={{ left: `${split}%` }}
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
            {zoom > 1
              ? "拖动画面平移 · 拖动绿线对比 · 滚轮缩放 · 双击复原"
              : originalUrl
                ? "左右拖动对比 · 滚轮放大细节 · 双击回中"
                : "滚轮放大查看细节"}
          </span>
        </div>

        {originalUrl && (
          <div className="compare-slider-row">
            <span className="muted-xs">原图</span>
            <input
              type="range"
              min={0}
              max={100}
              value={split}
              onChange={(e) => setSplit(Number(e.target.value))}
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
                <img src={img.previewDataUrl} alt={`result-${idx + 1}`} />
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
};

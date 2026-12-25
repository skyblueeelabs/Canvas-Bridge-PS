import React, { useEffect, useRef, useState } from "react";
import type { GeneratedImage, SelectionBounds } from "../types";

interface CompareModalProps {
  open: boolean;
  generated: GeneratedImage | null;
  results?: GeneratedImage[];
  originalUrl?: string | null;
  modelName: string;
  bounds?: SelectionBounds | null;
  defaultFitMode: string;
  onSwitchImage?: (image: GeneratedImage) => void;
  onPlace: (fitMode: string) => void;
  onClose: () => void;
}

export const CompareModal: React.FC<CompareModalProps> = ({
  open,
  generated,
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
  const [fitMode, setFitMode] = useState(defaultFitMode || "selection");
  const stageRef = useRef<HTMLDivElement>(null);
  const draggingRef = useRef(false);

  useEffect(() => {
    if (open) {
      setSplit(50);
      setFitMode(defaultFitMode || "selection");
    }
  }, [open, generated?.id, defaultFitMode]);

  if (!open || !generated) return null;

  const displayModel = generated.model || modelName;

  const updateSplitFromClientX = (clientX: number) => {
    const rect = stageRef.current?.getBoundingClientRect();
    if (!rect || rect.width <= 0) return;
    const pct = ((clientX - rect.left) / rect.width) * 100;
    setSplit(Math.max(0, Math.min(100, Math.round(pct))));
  };

  return (
    <div className="modal-overlay" onMouseDown={onClose}>
      <div className="modal-sheet modal-wide" onMouseDown={(e) => e.stopPropagation()}>
        <div className="modal-head">
          <div>
            <strong>效果预览</strong>
            <span className="muted-inline">
              {displayModel} · {generated.width}×{generated.height}
            </span>
          </div>
          <button type="button" className="btn btn-sm btn-ghost" onClick={onClose}>
            关闭
          </button>
        </div>

        <div
          className={`compare-stage ${originalUrl ? "comparing" : ""}`}
          ref={stageRef}
          onPointerDown={(e) => {
            if (!originalUrl) return;
            draggingRef.current = true;
            e.currentTarget.setPointerCapture(e.pointerId);
            updateSplitFromClientX(e.clientX);
          }}
          onPointerMove={(e) => {
            if (!draggingRef.current || !originalUrl) return;
            updateSplitFromClientX(e.clientX);
          }}
          onPointerUp={(e) => {
            draggingRef.current = false;
            try {
              e.currentTarget.releasePointerCapture(e.pointerId);
            } catch {
              // ignore
            }
          }}
          onPointerCancel={() => {
            draggingRef.current = false;
          }}
          onDoubleClick={() => {
            if (originalUrl) setSplit(50);
          }}
        >
          <img
            src={generated.previewDataUrl}
            alt="Generated"
            className="compare-img"
          />
          {originalUrl && (
            <div
              className="compare-overlay"
              style={{ clipPath: `inset(0 ${100 - split}% 0 0)` }}
            >
              <img src={originalUrl} alt="Original" className="compare-img" />
            </div>
          )}
          {originalUrl && (
            <div className="compare-divider" style={{ left: `${split}%` }} />
          )}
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
          <button
            type="button"
            className="btn btn-primary"
            onClick={() => {
              onPlace(fitMode);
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

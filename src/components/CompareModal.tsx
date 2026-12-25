import React, { useState } from "react";
import type { GeneratedImage, SelectionBounds } from "../types";

interface CompareModalProps {
  open: boolean;
  generated: GeneratedImage | null;
  originalUrl?: string | null;
  modelName: string;
  bounds?: SelectionBounds | null;
  defaultFitMode: string;
  onPlace: (fitMode: string) => void;
  onClose: () => void;
}

export const CompareModal: React.FC<CompareModalProps> = ({
  open,
  generated,
  originalUrl,
  modelName,
  bounds,
  defaultFitMode,
  onPlace,
  onClose
}) => {
  const [split, setSplit] = useState(50);
  const [fitMode, setFitMode] = useState(defaultFitMode || "selection");

  if (!open || !generated) return null;

  return (
    <div className="modal-overlay" onMouseDown={onClose}>
      <div className="modal-sheet modal-wide" onMouseDown={(e) => e.stopPropagation()}>
        <div className="modal-head">
          <div>
            <strong>效果预览</strong>
            <span className="muted-inline">
              {modelName} · {generated.width}×{generated.height}
            </span>
          </div>
          <button type="button" className="btn btn-sm btn-ghost" onClick={onClose}>
            关闭
          </button>
        </div>

        <div className="compare-stage">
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

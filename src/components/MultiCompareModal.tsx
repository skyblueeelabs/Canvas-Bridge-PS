import React, { useEffect } from "react";
import type { GeneratedImage } from "../types";

interface MultiCompareModalProps {
  open: boolean;
  originalUrl?: string | null;
  results: GeneratedImage[];
  modelSummary?: string;
  onView: (image: GeneratedImage) => void;
  onPlace: (image: GeneratedImage) => void;
  onClose: () => void;
}

export const MultiCompareModal: React.FC<MultiCompareModalProps> = ({
  open,
  originalUrl,
  results,
  modelSummary,
  onView,
  onPlace,
  onClose
}) => {
  useEffect(() => {
    if (!open) return;
    const onKey = (ev: KeyboardEvent) => {
      if (ev.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [open, onClose]);

  if (!open) return null;

  return (
    <div className="modal-overlay" onMouseDown={onClose}>
      <div className="modal-sheet overview-sheet" onMouseDown={(e) => e.stopPropagation()}>
        <div className="modal-head">
          <div>
            <strong>效果总览</strong>
            <span className="muted-inline">
              {results.length} 张{modelSummary ? ` · ${modelSummary}` : ""}
            </span>
          </div>
          <button type="button" className="btn btn-sm btn-ghost" onClick={onClose}>
            关闭
          </button>
        </div>

        <div className="overview-scroll">
          {originalUrl && (
            <div className="overview-original">
              <span className="overview-label">原图</span>
              <img src={originalUrl} alt="Original" />
            </div>
          )}

          <div className="overview-grid">
            {results.map((img, idx) => (
              <div key={img.id} className="overview-tile">
                <button
                  type="button"
                  className="overview-thumb"
                  title="点击查看原图对比"
                  onClick={() => onView(img)}
                >
                  <img src={img.previewDataUrl} alt={`result-${idx + 1}`} />
                  <span className="overview-index">#{idx + 1}</span>
                </button>
                <div className="overview-meta">
                  <span className="overview-model" title={img.model || ""}>
                    {img.model || "AI"}
                  </span>
                  <div className="row gap-4">
                    <button
                      type="button"
                      className="btn btn-xs"
                      onClick={() => onView(img)}
                    >
                      对比
                    </button>
                    <button
                      type="button"
                      className="btn btn-xs btn-primary"
                      onClick={() => onPlace(img)}
                    >
                      回贴 PS
                    </button>
                  </div>
                </div>
              </div>
            ))}
          </div>
        </div>
      </div>
    </div>
  );
};

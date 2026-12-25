import React, { useMemo, useState } from "react";

interface ModelPickerProps {
  open: boolean;
  selectedModel: string;
  imageModels: string[];
  allModels: string[];
  loading: boolean;
  onSelect: (model: string) => void;
  onRefresh: () => void;
  onClose: () => void;
}

export const ModelPicker: React.FC<ModelPickerProps> = ({
  open,
  selectedModel,
  imageModels,
  allModels,
  loading,
  onSelect,
  onRefresh,
  onClose
}) => {
  const [keyword, setKeyword] = useState("");
  const [showAll, setShowAll] = useState(false);
  const [manualInput, setManualInput] = useState("");

  const list = useMemo(() => {
    const base = showAll || imageModels.length === 0 ? allModels : imageModels;
    const kw = keyword.trim().toLowerCase();
    if (!kw) return base;
    return base.filter((m) => m.toLowerCase().includes(kw));
  }, [showAll, imageModels, allModels, keyword]);

  if (!open) return null;

  return (
    <div className="modal-overlay" onMouseDown={onClose}>
      <div className="modal-sheet" onMouseDown={(e) => e.stopPropagation()}>
        <div className="modal-head">
          <strong>选择生图模型</strong>
          <div className="row gap-6">
            <button
              type="button"
              className="btn btn-sm"
              disabled={loading}
              onClick={onRefresh}
            >
              {loading ? "拉取中..." : "刷新模型"}
            </button>
            <button type="button" className="btn btn-sm btn-ghost" onClick={onClose}>
              关闭
            </button>
          </div>
        </div>

        <input
          className="input"
          type="text"
          autoFocus
          value={keyword}
          onChange={(e) => setKeyword(e.target.value)}
          placeholder="搜索模型名（如 qwen / wan / flux / gemini / gpt-image）..."
        />

        <div className="segmented">
          <button
            type="button"
            className={`seg-btn ${!showAll ? "active" : ""}`}
            onClick={() => setShowAll(false)}
          >
            生图模型 ({imageModels.length})
          </button>
          <button
            type="button"
            className={`seg-btn ${showAll ? "active" : ""}`}
            onClick={() => setShowAll(true)}
          >
            全部模型 ({allModels.length})
          </button>
        </div>

        <div className="model-list">
          {list.length === 0 ? (
            <div className="empty-box">
              {allModels.length === 0
                ? "当前渠道尚未拉取模型，请先点右上角「刷新模型」或在下方手动输入。"
                : "没有匹配的模型，可切换到「全部模型」或清空搜索词。"}
            </div>
          ) : (
            list.map((m) => {
              const active = m === selectedModel;
              return (
                <button
                  key={m}
                  type="button"
                  className={`model-row ${active ? "active" : ""}`}
                  onClick={() => {
                    onSelect(m);
                    onClose();
                  }}
                >
                  <span className="model-name">{m}</span>
                  {active && <span className="tag tag-accent">当前</span>}
                </button>
              );
            })
          )}
        </div>

        <div className="manual-model-row">
          <input
            className="input"
            type="text"
            value={manualInput}
            onChange={(e) => setManualInput(e.target.value)}
            placeholder="或直接输入任意模型 ID..."
            onKeyDown={(e) => {
              if (e.key === "Enter" && manualInput.trim()) {
                onSelect(manualInput.trim());
                setManualInput("");
                onClose();
              }
            }}
          />
          <button
            type="button"
            className="btn btn-sm btn-primary"
            disabled={!manualInput.trim()}
            onClick={() => {
              if (!manualInput.trim()) return;
              onSelect(manualInput.trim());
              setManualInput("");
              onClose();
            }}
          >
            使用
          </button>
        </div>
      </div>
    </div>
  );
};

import React, { useEffect, useMemo, useRef, useState } from "react";

interface ModelSelectProps {
  selectedModel: string;
  imageModels: string[];
  allModels: string[];
  loading: boolean;
  onSelect: (model: string) => void;
  onRefresh: () => void;
}

export const ModelSelect: React.FC<ModelSelectProps> = ({
  selectedModel,
  imageModels,
  allModels,
  loading,
  onSelect,
  onRefresh
}) => {
  const [open, setOpen] = useState(false);
  const [keyword, setKeyword] = useState("");
  const [showAll, setShowAll] = useState(false);
  const [manualInput, setManualInput] = useState("");
  const rootRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!open) return;
    const onDown = (ev: MouseEvent) => {
      if (!rootRef.current?.contains(ev.target as Node)) setOpen(false);
    };
    const onKey = (ev: KeyboardEvent) => {
      if (ev.key === "Escape") setOpen(false);
    };
    document.addEventListener("mousedown", onDown);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDown);
      document.removeEventListener("keydown", onKey);
    };
  }, [open]);

  useEffect(() => {
    if (!open) {
      setKeyword("");
      setManualInput("");
      setShowAll(false);
    }
  }, [open]);

  const list = useMemo(() => {
    const base = showAll || imageModels.length === 0 ? allModels : imageModels;
    const kw = keyword.trim().toLowerCase();
    if (!kw) return base;
    return base.filter((m) => m.toLowerCase().includes(kw));
  }, [showAll, imageModels, allModels, keyword]);

  const pick = (model: string) => {
    onSelect(model);
    setOpen(false);
  };

  return (
    <div className="dropdown model-select-dd" ref={rootRef}>
      <button
        type="button"
        className="slot-model-btn"
        title={selectedModel ? `${selectedModel}（点击切换模型）` : "点击选择模型"}
        onClick={() => setOpen((v) => !v)}
      >
        <span className="model-glyph">✦</span>
        <span className="selector-text">{selectedModel || "选择模型..."}</span>
        <span className="caret">▾</span>
      </button>

      {open && (
        <div className="dropdown-menu model-select-menu">
          <div className="model-menu-top">
            <input
              className="input input-sm"
              type="text"
              autoFocus
              value={keyword}
              onChange={(e) => setKeyword(e.target.value)}
              placeholder="搜索模型..."
            />
            <button
              type="button"
              className="btn btn-xs"
              disabled={loading}
              title="拉取当前供应商的全量模型列表"
              onClick={onRefresh}
            >
              {loading ? "…" : "刷新"}
            </button>
          </div>

          <div className="model-tabs">
            <button
              type="button"
              className={`model-tab ${!showAll ? "active" : ""}`}
              onClick={() => setShowAll(false)}
            >
              生图 {imageModels.length}
            </button>
            <button
              type="button"
              className={`model-tab ${showAll ? "active" : ""}`}
              onClick={() => setShowAll(true)}
            >
              全部 {allModels.length}
            </button>
          </div>

          <div className="model-select-list">
            {list.length === 0 ? (
              <div className="menu-empty">
                {allModels.length === 0
                  ? "尚未拉取模型，点「刷新」或直接在下方输入模型 ID。"
                  : "没有匹配的模型，可切换「全部」或清空搜索词。"}
              </div>
            ) : (
              list.map((m) => {
                const active = m === selectedModel;
                return (
                  <button
                    key={m}
                    type="button"
                    className={`model-row ${active ? "active" : ""}`}
                    title={m}
                    onClick={() => pick(m)}
                  >
                    <span className="model-name">{m}</span>
                    {active && <span className="tick">✓</span>}
                  </button>
                );
              })
            )}
          </div>

          <div className="manual-model-row">
            <input
              className="input input-sm"
              type="text"
              value={manualInput}
              onChange={(e) => setManualInput(e.target.value)}
              placeholder="手动输入模型 ID..."
              onKeyDown={(e) => {
                if (e.key === "Enter" && manualInput.trim()) {
                  pick(manualInput.trim());
                  setManualInput("");
                }
              }}
            />
            <button
              type="button"
              className="btn btn-xs btn-primary"
              disabled={!manualInput.trim()}
              onClick={() => {
                if (!manualInput.trim()) return;
                pick(manualInput.trim());
                setManualInput("");
              }}
            >
              使用
            </button>
          </div>
        </div>
      )}
    </div>
  );
};

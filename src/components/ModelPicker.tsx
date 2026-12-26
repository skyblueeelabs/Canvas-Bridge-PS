import React, { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";

const CHAT_EXCLUDED = [
  "embedding", "whisper", "tts", "audio", "asr", "moderation", "transcribe", "realtime",
  "video", "sora", "veo", "kling", "rerank", "i2v", "t2v", "r2v", "v2v", "happywan",
  "happyhorse", "videoedit", "decision", "lingdt", "agentar",
  "image", "imagen", "dall-e", "dalle", "flux", "seedream", "seededit", "sdxl", "sd3",
  "stable-diffusion", "wan", "kolors", "ideogram", "midjourney", "recraft", "hidream",
  "kontext", "bagel", "banana", "cogview", "hunyuan"
];

export function chatModelsFrom(allModels: string[]): string[] {
  return allModels.filter((m) => {
    const lower = m.toLowerCase();
    return !CHAT_EXCLUDED.some((k) => lower.includes(k));
  });
}

interface ModelPickerProps {
  selectedModel: string;
  imageModels: string[];
  allModels: string[];
  loading: boolean;
  kind?: "image" | "chat";
  compact?: boolean;
  slotVariant?: boolean;
  prefix?: string;
  placeholder?: string;
  onSelect: (model: string) => void;
  onRefresh: () => void;
}

export const ModelPicker: React.FC<ModelPickerProps> = ({
  selectedModel,
  imageModels,
  allModels,
  loading,
  kind = "image",
  compact = false,
  slotVariant = false,
  prefix,
  placeholder,
  onSelect,
  onRefresh
}) => {
  const [open, setOpen] = useState(false);
  const [keyword, setKeyword] = useState("");
  const [showAll, setShowAll] = useState(false);
  const [manualInput, setManualInput] = useState("");
  const [menuPos, setMenuPos] = useState<{ openUp: boolean; maxHeight: number }>({
    openUp: false,
    maxHeight: 340
  });
  const rootRef = useRef<HTMLDivElement>(null);

  useLayoutEffect(() => {
    if (!open) return;
    const updatePosition = () => {
      const el = rootRef.current;
      if (!el) return;
      const rect = el.getBoundingClientRect();
      const spaceBelow = window.innerHeight - rect.bottom - 12;
      const spaceAbove = rect.top - 12;
      const openUp = spaceBelow < 310 && spaceAbove > spaceBelow;
      const avail = openUp ? spaceAbove : spaceBelow;
      setMenuPos({
        openUp,
        maxHeight: Math.max(180, Math.min(360, Math.floor(avail)))
      });
    };
    updatePosition();
    window.addEventListener("resize", updatePosition);
    window.addEventListener("scroll", updatePosition, true);
    return () => {
      window.removeEventListener("resize", updatePosition);
      window.removeEventListener("scroll", updatePosition, true);
    };
  }, [open]);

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

  const chatModels = useMemo(() => chatModelsFrom(allModels), [allModels]);
  const primaryModels = kind === "chat" ? chatModels : imageModels;
  const primaryLabel = kind === "chat" ? "对话" : "生图";

  const list = useMemo(() => {
    const base = showAll || primaryModels.length === 0 ? allModels : primaryModels;
    const kw = keyword.trim().toLowerCase();
    if (!kw) return base;
    return base.filter((m) => m.toLowerCase().includes(kw));
  }, [showAll, primaryModels, allModels, keyword]);

  const pick = (model: string) => {
    onSelect(model);
    setOpen(false);
    setKeyword("");
  };

  const emptyHint =
    allModels.length === 0
      ? kind === "chat"
        ? "尚未获取模型，点「获取」拉取当前渠道的模型列表。"
        : "尚未拉取模型，点「刷新」或直接在下方输入模型 ID。"
      : "没有匹配的模型，可切换「全部」或清空搜索词。";

  return (
    <div
      className={
        slotVariant
          ? "dropdown model-select-dd"
          : `dropdown model-dd ${compact ? "compact" : "flex-1"}`
      }
      ref={rootRef}
    >
      <button
        type="button"
        className={slotVariant ? "slot-model-btn" : "selector-btn model-selector"}
        title={
          selectedModel
            ? `${selectedModel}（点击切换${kind === "chat" ? "润饰" : ""}模型）`
            : kind === "chat"
              ? "点击选择 AI 润饰用的对话模型"
              : "点击选择生图模型"
        }
        onClick={() => setOpen((v) => !v)}
      >
        <span className="model-glyph">✦</span>
        {prefix && <span className="selector-prefix">{prefix}</span>}
        <span className="selector-text">
          {selectedModel || placeholder || (kind === "chat" ? "选择润饰模型" : "选择模型")}
        </span>
        <span className="caret">▾</span>
      </button>

      {open && (
        <div
          className={`dropdown-menu ${slotVariant ? "model-select-menu" : "model-menu"} ${
            menuPos.openUp ? "open-up" : ""
          }`}
          style={{ maxHeight: `${menuPos.maxHeight}px` }}
        >
          <div className="model-menu-top">
            <input
              className="input input-sm"
              type="text"
              autoFocus
              value={keyword}
              onChange={(e) => setKeyword(e.target.value)}
              placeholder={kind === "chat" ? "搜索对话模型..." : "搜索模型..."}
            />
            <button
              type="button"
              className="btn btn-xs"
              disabled={loading}
              title="拉取当前渠道的全量模型列表"
              onClick={onRefresh}
            >
              {loading ? "…" : kind === "chat" ? "获取" : "刷新"}
            </button>
          </div>

          <div className="model-tabs">
            <button
              type="button"
              className={`model-tab ${!showAll ? "active" : ""}`}
              onClick={() => setShowAll(false)}
            >
              {primaryLabel} {primaryModels.length}
            </button>
            <button
              type="button"
              className={`model-tab ${showAll ? "active" : ""}`}
              onClick={() => setShowAll(true)}
            >
              全部 {allModels.length}
            </button>
          </div>

          <div className={slotVariant ? "model-select-list" : "model-list compact"}>
            {list.length === 0 ? (
              <div className="menu-empty">{emptyHint}</div>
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

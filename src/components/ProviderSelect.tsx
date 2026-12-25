import React, { useEffect, useRef, useState } from "react";
import type { ProviderProfile } from "../types";

export function hostOf(url: string): string {
  try {
    return new URL(url).host;
  } catch {
    return url.replace(/^https?:\/\//, "").split("/")[0] || url;
  }
}

export function profileTone(p: ProviderProfile | null | undefined): "openai" | "gemini" | "custom" {
  if (!p) return "custom";
  if (p.presetTag === "openai") return "openai";
  if (p.protocol === "gemini") return "gemini";
  return "custom";
}

const PRESET_META: Record<string, { short: string; glyph: string }> = {
  openai: { short: "OpenAI", glyph: "O" },
  gemini: { short: "Gemini", glyph: "G" },
  dashscope: { short: "百炼", glyph: "通" },
  ark: { short: "方舟", glyph: "豆" },
  bigmodel: { short: "智谱", glyph: "智" },
  siliconflow: { short: "硅基", glyph: "硅" },
  hunyuan: { short: "混元", glyph: "混" },
  deepseek: { short: "DeepSeek", glyph: "D" },
  moonshot: { short: "Kimi", glyph: "K" },
  minimax: { short: "MiniMax", glyph: "M" },
  longcat: { short: "LongCat", glyph: "龙" },
  mimo: { short: "MiMo", glyph: "米" }
};

export function profileGlyph(p: ProviderProfile | null | undefined): string {
  if (!p) return "?";
  const meta = PRESET_META[p.presetTag];
  if (meta) return meta.glyph;
  if (p.protocol === "gemini") return "G";
  return "⇄";
}

const ICON_BG: Record<string, string> = {
  openai: "#10a37f",
  gemini: "#7c5cff",
  dashscope: "#ff6a00",
  ark: "#2f6bff",
  bigmodel: "#2563eb",
  siliconflow: "#5b5bd6",
  hunyuan: "#0a66ff",
  deepseek: "#4d6bfe",
  moonshot: "#111827",
  minimax: "#00b5ad",
  longcat: "#ff6a00",
  mimo: "#ff6900",
  custom: "#64748b"
};

export const ProviderIcon: React.FC<{ profile?: ProviderProfile | null; size?: number }> = ({
  profile,
  size = 18
}) => {
  const tag =
    profile?.presetTag && PRESET_META[profile.presetTag]
      ? profile.presetTag
      : profile?.protocol === "gemini"
        ? "gemini"
        : "custom";
  const bg = ICON_BG[tag] || ICON_BG.custom;
  let mark: React.ReactNode;
  switch (tag) {
    case "openai":
      mark = (
        <g fill="none" stroke="#fff" strokeWidth="2.1">
          <circle cx="12" cy="12" r="5" />
          <circle cx="12" cy="12" r="1.4" fill="#fff" stroke="none" />
        </g>
      );
      break;
    case "gemini":
      mark = (
        <path
          d="M12 4.2l1.9 5.9 5.9 1.9-5.9 1.9L12 19.8l-1.9-5.9L4.2 12l5.9-1.9z"
          fill="#fff"
        />
      );
      break;
    case "dashscope":
      mark = (
        <g>
          <path
            d="M7.4 16.2a4.1 4.1 0 0 1 .4-8.2 5.1 5.1 0 0 1 9.6 1.5 3.4 3.4 0 0 1-.4 6.7H7.4z"
            fill="#fff"
          />
          <path d="M9.5 12.6h6" stroke="#ff6a00" strokeWidth="1.3" strokeLinecap="round" />
        </g>
      );
      break;
    case "ark":
      mark = (
        <g>
          <path
            d="M12 5c3.4 0 6 2.5 6 6.1 0 4-2.6 7.9-6 7.9s-6-3.9-6-7.9C6 7.5 8.6 5 12 5z"
            fill="#fff"
          />
          <path d="M12 5c-1.1 2.4-1.1 5.6 0 8.5 1.1-2.9 1.1-6.1 0-8.5z" fill="#2f6bff" opacity=".8" />
        </g>
      );
      break;
    case "bigmodel":
      mark = (
        <path
          d="M7.2 7h9.6l-6.8 10h6.8"
          fill="none"
          stroke="#fff"
          strokeWidth="2.2"
          strokeLinejoin="round"
          strokeLinecap="round"
        />
      );
      break;
    case "siliconflow":
      mark = (
        <path
          d="M5.2 10c2.3-2 4.6-2 6.9 0s4.6 2 6.9 0M5.2 15c2.3-2 4.6-2 6.9 0s4.6 2 6.9 0"
          fill="none"
          stroke="#fff"
          strokeWidth="1.9"
          strokeLinecap="round"
        />
      );
      break;
    case "hunyuan":
      mark = (
        <g fill="none" stroke="#fff" strokeWidth="2">
          <path d="M12 5.2a6.8 6.8 0 1 0 6.8 6.8" strokeLinecap="round" />
          <circle cx="12" cy="12" r="2" fill="#fff" stroke="none" />
        </g>
      );
      break;
    case "deepseek":
      mark = (
        <path
          d="M12 5.2c3.4 3.8 5.3 6.4 5.3 9a5.3 5.3 0 0 1-10.6 0c0-2.6 1.9-5.2 5.3-9z"
          fill="#fff"
        />
      );
      break;
    case "moonshot":
      mark = (
        <path
          d="M15.4 4.6a7.6 7.6 0 1 0 3.9 12.3 6.3 6.3 0 0 1-3.9-12.3z"
          fill="#fff"
        />
      );
      break;
    case "minimax":
      mark = (
        <path
          d="M6 17V8l6 5.8L18 8v9"
          fill="none"
          stroke="#fff"
          strokeWidth="2.3"
          strokeLinejoin="round"
          strokeLinecap="round"
        />
      );
      break;
    case "longcat":
      mark = (
        <g>
          <path d="M6.6 11.2 4.9 5l4.7 2.4z" fill="#fff" />
          <path d="M17.4 11.2 19.1 5l-4.7 2.4z" fill="#fff" />
          <circle cx="12" cy="13.4" r="4.9" fill="#fff" />
          <circle cx="10.1" cy="13" r="0.9" fill="#ff6a00" />
          <circle cx="13.9" cy="13" r="0.9" fill="#ff6a00" />
          <path
            d="M10.7 15.6c.8.5 1.8.5 2.6 0"
            fill="none"
            stroke="#ff6a00"
            strokeWidth="1"
            strokeLinecap="round"
          />
        </g>
      );
      break;
    case "mimo":
      mark = (
        <text
          x="12"
          y="16.1"
          textAnchor="middle"
          fontSize="11.5"
          fontWeight="800"
          fontFamily="Segoe UI, Arial, sans-serif"
          fill="#fff"
        >
          mi
        </text>
      );
      break;
    default:
      mark = (
        <path
          d="M7 9.2h10.8l-3-3M17 14.8H6.2l3 3"
          fill="none"
          stroke="#fff"
          strokeWidth="2"
          strokeLinecap="round"
          strokeLinejoin="round"
        />
      );
  }
  return (
    <svg className="prov-svg" width={size} height={size} viewBox="0 0 24 24" aria-hidden="true">
      <rect x="0" y="0" width="24" height="24" rx="7" fill={bg} />
      {mark}
    </svg>
  );
};

export function profileShortName(p: ProviderProfile): string {
  const meta = PRESET_META[p.presetTag];
  if (meta) return meta.short;
  const n = p.name.trim();
  const cleaned = n
    .replace(/^(新)?自定义(中转|供应商)?\s*/u, "")
    .replace(/\s*[（(][^）)]*[）)]\s*$/u, "")
    .trim();
  return cleaned || "自定义";
}

export function capabilityText(p: ProviderProfile): string {
  if (p.supportsImage && p.supportsText) return "图像/文本";
  if (p.supportsImage) return "图像";
  if (p.supportsText) return "文本";
  return "未启用";
}

interface ProviderSelectProps {
  profiles: ProviderProfile[];
  activeId: string;
  compact?: boolean;
  onSelect: (id: string) => void;
  onManage: () => void;
}

export const ProviderSelect: React.FC<ProviderSelectProps> = ({
  profiles,
  activeId,
  compact = false,
  onSelect,
  onManage
}) => {
  const [open, setOpen] = useState(false);
  const rootRef = useRef<HTMLDivElement>(null);
  const active = profiles.find((p) => p.id === activeId) || profiles[0] || null;
  const groups = [
    { label: "已配置 API", items: profiles.filter((p) => p.apiKey.trim() !== "") },
    { label: "未配置 API", items: profiles.filter((p) => p.apiKey.trim() === "") }
  ].filter((g) => g.items.length > 0);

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

  return (
    <div className={`dropdown provider-dd ${compact ? "compact" : ""}`} ref={rootRef}>
      <button
        type="button"
        className="selector-btn provider-btn"
        title={active ? `${active.name}\n${capabilityText(active)} · ${active.baseUrl}` : "选择 AI 供应商"}
        onClick={() => setOpen((v) => !v)}
      >
        <ProviderIcon profile={active} />
        <span className="selector-text">{active ? profileShortName(active) : "未配置"}</span>
        <span className="caret">▾</span>
      </button>

      {open && (
        <div className="dropdown-menu provider-menu">
          {profiles.length === 0 && (
            <div className="menu-empty">暂无渠道，请先新建一个 AI 渠道。</div>
          )}
          {groups.map((group, idx) => (
            <React.Fragment key={group.label}>
              {idx > 0 && <div className="dropdown-sep" />}
              <div className="menu-group-label">
                {group.label} · {group.items.length}
              </div>
              {group.items.map((p) => (
                <button
                  key={p.id}
                  type="button"
                  className={`dropdown-item ${p.id === active?.id ? "active" : ""}`}
                  title={`${p.name}\n${p.baseUrl}`}
                  onClick={() => {
                    onSelect(p.id);
                    setOpen(false);
                  }}
                >
                  <ProviderIcon profile={p} />
                  <span className="item-main">
                    <span className="item-title">{p.name}</span>
                    <span className="item-sub">{hostOf(p.baseUrl)} · {capabilityText(p)}</span>
                  </span>
                  {p.id === active?.id && <span className="tick">✓</span>}
                </button>
              ))}
            </React.Fragment>
          ))}
          <div className="dropdown-sep" />
          <button
            type="button"
            className="dropdown-item manage-item"
            onClick={() => {
              setOpen(false);
              onManage();
            }}
          >
            <span className="manage-glyph">⚙</span>
            <span className="item-main">
              <span className="item-title">管理渠道…</span>
            </span>
          </button>
        </div>
      )}
    </div>
  );
};

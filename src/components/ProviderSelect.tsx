import React, { useEffect, useRef, useState } from "react";
import type { ProviderProfile } from "../types";
import openaiIcon from "../assets/providers/openai.svg";
import geminiIcon from "../assets/providers/gemini.svg";
import dashscopeIcon from "../assets/providers/dashscope.svg";
import arkIcon from "../assets/providers/ark.svg";
import bigmodelIcon from "../assets/providers/bigmodel.svg";
import siliconflowIcon from "../assets/providers/siliconflow.svg";
import hunyuanIcon from "../assets/providers/hunyuan.svg";
import deepseekIcon from "../assets/providers/deepseek.svg";
import moonshotIcon from "../assets/providers/moonshot.svg";
import minimaxIcon from "../assets/providers/minimax.svg";
import longcatIcon from "../assets/providers/longcat.svg";
import mimoIcon from "../assets/providers/mimo.svg";

export function hostOf(url: string): string {
  try {
    return new URL(url).host;
  } catch {
    return url.replace(/^https?:\/\//, "").split("/")[0] || url;
  }
}

const PRESET_META: Record<string, { short: string; icon: string }> = {
  openai: { short: "OpenAI", icon: openaiIcon },
  gemini: { short: "Gemini", icon: geminiIcon },
  dashscope: { short: "百炼", icon: dashscopeIcon },
  ark: { short: "方舟", icon: arkIcon },
  bigmodel: { short: "智谱", icon: bigmodelIcon },
  siliconflow: { short: "硅基", icon: siliconflowIcon },
  hunyuan: { short: "混元", icon: hunyuanIcon },
  deepseek: { short: "DeepSeek", icon: deepseekIcon },
  moonshot: { short: "Kimi", icon: moonshotIcon },
  minimax: { short: "MiniMax", icon: minimaxIcon },
  longcat: { short: "LongCat", icon: longcatIcon },
  mimo: { short: "MiMo", icon: mimoIcon }
};

function resolveBrandTag(profile?: ProviderProfile | null): string {
  if (!profile) return "custom";
  if (profile.presetTag && PRESET_META[profile.presetTag]) {
    return profile.presetTag;
  }
  const url = (profile.baseUrl || "").toLowerCase();
  if (url.includes("openai.com")) return "openai";
  if (url.includes("googleapis.com") || profile.protocol === "gemini") return "gemini";
  if (url.includes("dashscope.aliyuncs.com")) return "dashscope";
  if (url.includes("volces.com")) return "ark";
  if (url.includes("bigmodel.cn")) return "bigmodel";
  if (url.includes("siliconflow")) return "siliconflow";
  if (url.includes("hunyuan.cloud.tencent.com")) return "hunyuan";
  if (url.includes("deepseek.com")) return "deepseek";
  if (url.includes("moonshot.cn")) return "moonshot";
  if (url.includes("minimax")) return "minimax";
  if (url.includes("longcat.chat")) return "longcat";
  if (url.includes("xiaomimimo.com")) return "mimo";
  return "custom";
}

export const ProviderIcon: React.FC<{ profile?: ProviderProfile | null; size?: number }> = ({
  profile,
  size = 18
}) => {
  const tag = resolveBrandTag(profile);
  const meta = PRESET_META[tag];

  if (meta) {
    return (
      <span
        className="prov-badge"
        style={{ width: size, height: size }}
        aria-hidden="true"
      >
        <img src={meta.icon} alt="" draggable={false} />
      </span>
    );
  }

  return (
    <svg className="prov-svg" width={size} height={size} viewBox="0 0 24 24" aria-hidden="true">
      <rect x="0" y="0" width="24" height="24" rx="6" fill="#475569" />
      <path
        d="M7 9.2h10.8l-3-3M17 14.8H6.2l3 3"
        fill="none"
        stroke="#fff"
        strokeWidth="2"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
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

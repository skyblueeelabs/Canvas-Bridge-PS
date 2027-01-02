import React, { useEffect, useId, useRef, useState } from "react";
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

const PRESET_META: Record<string, { short: string; icon?: string }> = {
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
  mimo: { short: "MiMo", icon: mimoIcon },
  runninghub: { short: "RunningHub" },
  tokeness: { short: "Tokeness" },
  antdigital: { short: "蚂蚁数科" },
  sdwebui: { short: "SD WebUI" },
  comfyui: { short: "ComfyUI" }
};

export function resolveBrandTag(profile?: ProviderProfile | null): string {
  if (!profile) return "custom";
  if (profile.presetTag && PRESET_META[profile.presetTag]) {
    return profile.presetTag;
  }
  if (profile.protocol === "running-hub") return "runninghub";
  if (profile.protocol === "comfy-ui") return "comfyui";
  if (profile.protocol === "sd-web-ui") return "sdwebui";
  const url = (profile.baseUrl || "").toLowerCase();
  if (url.includes(":8188") || url.includes("comfyui")) return "comfyui";
  if (url.includes(":7860") || url.includes("sdapi")) return "sdwebui";
  if (url.includes("runninghub.cn") || url.includes("runninghub.ai")) return "runninghub";
  if (url.includes("tokeness")) return "tokeness";
  if (url.includes("antdigital.com") || url.includes("antfin.com") || url.includes("maas-api.ant")) {
    return "antdigital";
  }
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
  const uid = useId();
  const tag = resolveBrandTag(profile);
  const meta = PRESET_META[tag];

  if (tag === "runninghub") {
    const gradId = `rh-grad-${uid}`;
    return (
      <span
        className="prov-badge"
        style={{ width: size, height: size }}
        aria-hidden="true"
      >
        <svg viewBox="0 0 24 24" aria-hidden="true">
          <defs>
            <linearGradient id={gradId} x1="0" y1="0" x2="1" y2="1">
              <stop offset="0%" stopColor="#3B82F6" />
              <stop offset="55%" stopColor="#6366F1" />
              <stop offset="100%" stopColor="#8B5CF6" />
            </linearGradient>
          </defs>
          <path
            d="M12 12L12 5M12 12L18 15.6M12 12L6 15.6"
            stroke={`url(#${gradId})`}
            strokeWidth="2.2"
            strokeLinecap="round"
          />
          <circle cx="12" cy="12" r="3.4" fill={`url(#${gradId})`} />
          <circle cx="12" cy="4.6" r="2.3" fill="#3B82F6" />
          <circle cx="18.3" cy="15.8" r="2.3" fill="#6366F1" />
          <circle cx="5.7" cy="15.8" r="2.3" fill="#8B5CF6" />
        </svg>
      </span>
    );
  }

  if (tag === "tokeness") {
    const gradId = `tk-grad-${uid}`;
    return (
      <span
        className="prov-badge"
        style={{ width: size, height: size }}
        aria-hidden="true"
      >
        <svg viewBox="0 0 24 24" aria-hidden="true">
          <defs>
            <linearGradient id={gradId} x1="0" y1="0" x2="1" y2="1">
              <stop offset="0%" stopColor="#0EA5E9" />
              <stop offset="100%" stopColor="#4F46E5" />
            </linearGradient>
          </defs>
          <rect x="1.5" y="1.5" width="21" height="21" rx="5.5" fill={`url(#${gradId})`} />
          <path
            d="M6.8 8h10.4M12 8v9"
            stroke="#FFFFFF"
            strokeWidth="2.7"
            strokeLinecap="round"
          />
        </svg>
      </span>
    );
  }

  if (tag === "antdigital") {
    const gradId = `ant-grad-${uid}`;
    return (
      <span
        className="prov-badge"
        style={{ width: size, height: size }}
        aria-hidden="true"
      >
        <svg viewBox="0 0 24 24" aria-hidden="true">
          <defs>
            <linearGradient id={gradId} x1="0" y1="0" x2="1" y2="1">
              <stop offset="0%" stopColor="#1677FF" />
              <stop offset="100%" stopColor="#06B6D4" />
            </linearGradient>
          </defs>
          <rect x="1.5" y="1.5" width="21" height="21" rx="5.5" fill={`url(#${gradId})`} />
          <path
            d="M12 5.6L17.4 17.4h-2.5l-1.1-2.6h-3.6l-1.1 2.6H6.6L12 5.6zm0 4.2l-1.1 2.9h2.2L12 9.8z"
            fill="#FFFFFF"
          />
        </svg>
      </span>
    );
  }

  if (tag === "comfyui") {
    const gradId = `comfy-grad-${uid}`;
    return (
      <span
        className="prov-badge"
        style={{ width: size, height: size }}
        aria-hidden="true"
      >
        <svg viewBox="0 0 24 24" aria-hidden="true">
          <defs>
            <linearGradient id={gradId} x1="0" y1="0" x2="1" y2="1">
              <stop offset="0%" stopColor="#10B981" />
              <stop offset="55%" stopColor="#0EA5E9" />
              <stop offset="100%" stopColor="#6366F1" />
            </linearGradient>
          </defs>
          <rect x="1.5" y="1.5" width="21" height="21" rx="5.5" fill={`url(#${gradId})`} />
          <path
            d="M8 8.2C11.2 8.2 12.6 15.8 16 15.8M8 15.8C11.2 15.8 12.6 8.2 16 8.2"
            fill="none"
            stroke="#FFFFFF"
            strokeWidth="1.9"
            strokeLinecap="round"
            opacity="0.92"
          />
          <circle cx="7.4" cy="8.2" r="2.1" fill="#FFFFFF" />
          <circle cx="7.4" cy="15.8" r="2.1" fill="#BAE6FD" />
          <circle cx="16.6" cy="8.2" r="2.1" fill="#A7F3D0" />
          <circle cx="16.6" cy="15.8" r="2.1" fill="#FFFFFF" />
        </svg>
      </span>
    );
  }

  if (tag === "sdwebui") {
    const gradId = `sd-grad-${uid}`;
    return (
      <span
        className="prov-badge"
        style={{ width: size, height: size }}
        aria-hidden="true"
      >
        <svg viewBox="0 0 24 24" aria-hidden="true">
          <defs>
            <linearGradient id={gradId} x1="0" y1="0" x2="1" y2="1">
              <stop offset="0%" stopColor="#F97316" />
              <stop offset="100%" stopColor="#EC4899" />
            </linearGradient>
          </defs>
          <rect x="1.5" y="1.5" width="21" height="21" rx="5.5" fill={`url(#${gradId})`} />
          <path
            d="M7.5 8.5h9M7.5 12h9M7.5 15.5h5.5"
            stroke="#FFFFFF"
            strokeWidth="2.1"
            strokeLinecap="round"
          />
          <circle cx="16.2" cy="15.5" r="1.6" fill="#FEF08A" />
        </svg>
      </span>
    );
  }

  if (meta?.icon) {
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

export type SupplierCapKind = "both" | "image" | "text" | "none";
export type SupplierOriginKind = "official" | "relay" | "local";

const OFFICIAL_HOSTS: Record<string, string[]> = {
  openai: ["api.openai.com"],
  gemini: ["generativelanguage.googleapis.com"],
  dashscope: ["dashscope.aliyuncs.com"],
  ark: ["volces.com"],
  bigmodel: ["bigmodel.cn"],
  siliconflow: ["siliconflow.cn", "siliconflow.com"],
  hunyuan: ["hunyuan.cloud.tencent.com"],
  deepseek: ["deepseek.com"],
  moonshot: ["moonshot.cn", "moonshot.ai"],
  minimax: ["minimaxi.com", "minimax.chat", "minimax.io"],
  longcat: ["longcat.chat"],
  mimo: ["xiaomimimo.com"],
  antdigital: ["maas-api.antdigital.com", "antdigital.com", "antfin.com"]
};

export function supplierCapKind(p: ProviderProfile): SupplierCapKind {
  if (p.supportsImage && p.supportsText) return "both";
  if (p.supportsImage) return "image";
  if (p.supportsText) return "text";
  return "none";
}

/** 本地生图引擎（ComfyUI / SD WebUI）：免 Key，「余额」实际是显存与队列状态 */
export function isLocalEngineProtocol(protocol?: string): boolean {
  return protocol === "comfy-ui" || protocol === "sd-web-ui";
}

export function localEngineLabel(protocol?: string): string {
  return protocol === "comfy-ui" ? "ComfyUI" : "SD WebUI";
}

export function supplierOriginKind(p: ProviderProfile): SupplierOriginKind {
  const url = (p.baseUrl || "").toLowerCase();
  if (
    p.protocol === "sd-web-ui" ||
    p.protocol === "comfy-ui" ||
    p.presetTag === "sdwebui" ||
    p.presetTag === "comfyui" ||
    url.includes("127.0.0.1") ||
    url.includes("localhost") ||
    url.includes(":7860") ||
    url.includes(":8188")
  ) {
    return "local";
  }
  if (p.protocol === "running-hub" || url.includes("runninghub.cn") || url.includes("runninghub.ai")) {
    return "relay";
  }
  if (p.presetTag === "tokeness" || url.includes("tokeness")) {
    return "relay";
  }
  const presetHosts = OFFICIAL_HOSTS[p.presetTag];
  if (presetHosts) {
    if (!url.trim() || presetHosts.some((h) => url.includes(h))) return "official";
    return "relay";
  }
  if (Object.values(OFFICIAL_HOSTS).some((hosts) => hosts.some((h) => url.includes(h)))) {
    return "official";
  }
  return "relay";
}

export function isPrimarySupplierTier(p: ProviderProfile): boolean {
  const tag = resolveBrandTag(p);
  return (
    p.presetTag === "custom" ||
    tag === "runninghub" ||
    tag === "tokeness" ||
    tag === "deepseek" ||
    tag === "mimo" ||
    tag === "longcat"
  );
}

export function isSupplierConfigured(
  p: ProviderProfile,
  activeIds?: { imageId?: string; polishId?: string }
): boolean {
  if (p.protocol === "sd-web-ui" || p.protocol === "comfy-ui") {
    const cleanUrl = (p.baseUrl || "").trim().replace(/\/+$/, "");
    const defaultUrl = p.protocol === "comfy-ui" ? "http://127.0.0.1:8188" : "http://127.0.0.1:7860";
    return Boolean(
      (activeIds?.imageId && p.id === activeIds.imageId) ||
        p.allModels.length > 0 ||
        p.apiKey.trim() !== "" ||
        (cleanUrl !== "" && cleanUrl !== defaultUrl)
    );
  }
  return p.apiKey.trim() !== "";
}

export function supplierPillName(p: ProviderProfile, _narrow = false): string {
  const customTrim = p.name.trim();
  // 若用户对实例自定义了区分名称（例如 Tokeness-amu、DeepSeek-备用、Maas蚂蚁数科），优先展示实例名以便区分同平台多账号
  const isCustomNamed =
    p.presetTag === "custom" ||
    (customTrim !== "" &&
      PRESET_META[p.presetTag] &&
      !["OpenAI 官方", "Google Gemini 官方", "阿里云百炼（通义）", "火山方舟（豆包）", "智谱 BigModel", "硅基流动 SiliconFlow", "腾讯混元", "DeepSeek", "月之暗面 Kimi", "MiniMax", "美团 LongCat", "小米 MiMo", "RunningHub", "SD WebUI / Forge", "ComfyUI", "本地 SD WebUI / Forge", "本地 ComfyUI", "Maas蚂蚁数科"].includes(customTrim));
  if (isCustomNamed && customTrim) {
    const cleaned = customTrim
      .replace(/^(新)?自定义(中转|供应商)?\s*/u, "")
      .replace(/\s*[（(][^）)]*[）)]\s*$/u, "")
      .trim();
    if (cleaned) return cleaned;
  }
  return profileShortName(p);
}

export function supplierSortScore(
  p: ProviderProfile,
  activeIds?: { imageId?: string; polishId?: string }
): number {
  let score = 0;
  if (activeIds && (p.id === activeIds.imageId || p.id === activeIds.polishId)) {
    score -= 100;
  }
  if (isSupplierConfigured(p, activeIds)) {
    score -= 40;
  }
  const tag = resolveBrandTag(p);
  if (tag === "tokeness" || tag === "runninghub" || tag === "antdigital") score -= 15;
  else if (tag === "deepseek" || tag === "mimo" || tag === "longcat") score -= 10;
  return score;
}

export function supplierAdaptationNote(p: ProviderProfile): {
  text: string;
  tone: "neutral" | "warn";
} {
  const tag = resolveBrandTag(p);
  const origin = supplierOriginKind(p);
  if (tag === "tokeness") {
    return {
      text: "第三方中转：支持多厂商模型、Banana 透传、1K/2K/4K 与人民币余额查询",
      tone: "neutral"
    };
  }
  if (tag === "runninghub") {
    return {
      text: "第三方聚合 / 中转：已适配 OpenAPI v2 生图端点、中文模型名映射与 RH币 / 钱包余额查询",
      tone: "neutral"
    };
  }
  if (tag === "antdigital") {
    return {
      text: "官方直连：蚂蚁数科 MaaS 平台 OpenAI 兼容接口",
      tone: "neutral"
    };
  }
  if (tag === "deepseek") {
    return {
      text: "官方直连：已实测提示词润饰与账户余额查询",
      tone: "neutral"
    };
  }
  if (tag === "mimo") {
    return {
      text: "官方直连：已实测小米 MiMo 提示词润饰与账户余额查询",
      tone: "neutral"
    };
  }
  if (tag === "longcat") {
    return {
      text: "官方直连：已适配美团 LongCat 提示词润饰",
      tone: "neutral"
    };
  }
  if (p.protocol === "comfy-ui" || tag === "comfyui") {
    return {
      text: "本地部署：零侵入直连本机 ComfyUI（HTTP + WebSocket），免 Key，用内置或导入的 API 工作流出图",
      tone: "neutral"
    };
  }
  if (origin === "local") {
    return {
      text: "本地部署（实验性）：直连本机 SD WebUI / Forge（--api），免 Key，支持多 LoRA 与高级参数",
      tone: "warn"
    };
  }
  if (p.presetTag === "custom" || origin === "relay") {
    return {
      text: "中转 / 自定义接口：可自由填写任意 OpenAI 或 Gemini 兼容中转站地址，并支持自定义名称",
      tone: "neutral"
    };
  }
  return {
    text: "官方直连预设：已按标准协议内置，暂未全量真机实测，欢迎实际使用反馈",
    tone: "warn"
  };
}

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
  const activeIds = { imageId: active?.id, polishId: active?.id };
  const groups = [
    { label: "已配置", items: profiles.filter((p) => isSupplierConfigured(p, activeIds)) },
    { label: "未配置", items: profiles.filter((p) => !isSupplierConfigured(p, activeIds)) }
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
            <div className="menu-empty">尚未添加供应商，请先从模板添加。</div>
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
            <span className="manage-glyph">＋</span>
            <span className="item-main">
              <span className="item-title">添加 / 管理供应商…</span>
            </span>
          </button>
        </div>
      )}
    </div>
  );
};

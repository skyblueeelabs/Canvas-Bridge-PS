export interface RunningHubModelMeta {
  id: string;
  label: string;
  endpoint: string;
  keywords: string;
}

export const RUNNINGHUB_MODEL_CATALOG: RunningHubModelMeta[] = [
  {
    id: "rhart-image-n-pro-official/edit",
    label: "全能图片 Pro · Nano Banana Pro（修图）",
    endpoint: "rhart-image-n-pro-official/edit",
    keywords: "nano banana pro rhart 全能图片 修图 编辑 gemini"
  },
  {
    id: "rhart-image-n-pro-official/text-to-image",
    label: "全能图片 Pro · Nano Banana Pro（文生图）",
    endpoint: "rhart-image-n-pro-official/text-to-image",
    keywords: "nano banana pro rhart 全能图片 文生图 gemini"
  },
  {
    id: "rhart-image-n-g31-flash-official/image-to-image",
    label: "Nano Banana 2 官方稳定版（修图）",
    endpoint: "rhart-image-n-g31-flash-official/image-to-image",
    keywords: "nano banana 2 flash g31 官方稳定 图生图 修图 gemini"
  },
  {
    id: "rhart-image-n-g31-flash-official/text-to-image",
    label: "Nano Banana 2 官方稳定版（文生图）",
    endpoint: "rhart-image-n-g31-flash-official/text-to-image",
    keywords: "nano banana 2 flash g31 官方稳定 文生图 gemini"
  },
  {
    id: "rhart-image-n-g31-flash/image-to-image",
    label: "Nano Banana 2 经济版（修图）",
    endpoint: "rhart-image-n-g31-flash/image-to-image",
    keywords: "nano banana 2 flash g31 经济 快速 图生图 修图"
  },
  {
    id: "rhart-image-n-g31-flash/text-to-image",
    label: "Nano Banana 2 经济版（文生图）",
    endpoint: "rhart-image-n-g31-flash/text-to-image",
    keywords: "nano banana 2 flash g31 经济 快速 文生图"
  },
  {
    id: "rhart-image-v1-official/text-to-image",
    label: "Nano Banana V1 官方版（文生图）",
    endpoint: "rhart-image-v1-official/text-to-image",
    keywords: "nano banana v1 官方 文生图"
  },
  {
    id: "rhart-image/f-2-dev/edit",
    label: "FLUX.2 Dev（局部编辑）",
    endpoint: "rhart-image/f-2-dev/edit",
    keywords: "flux 2 dev f-2-dev 编辑 局部修图"
  },
  {
    id: "rhart-image-g-2-official/image-to-image",
    label: "全能图片 G2 官方版（修图）",
    endpoint: "rhart-image-g-2-official/image-to-image",
    keywords: "rhart g2 全能图片 图生图 修图"
  },
  {
    id: "rhart-image-g-2-official/text-to-image",
    label: "全能图片 G2 官方版（文生图）",
    endpoint: "rhart-image-g-2-official/text-to-image",
    keywords: "rhart g2 全能图片 文生图"
  },
  {
    id: "qwen-image-edit",
    label: "通义千问 Qwen-Image-Edit（修图）",
    endpoint: "qwen-image-edit",
    keywords: "qwen 千问 通义 修图 edit"
  },
  {
    id: "seedream-v4",
    label: "即梦 Seedream v4（生图/修图）",
    endpoint: "seedream-v4",
    keywords: "seedream 即梦 豆包 v4 生图 修图"
  }
];

const CATALOG_MAP = new Map<string, RunningHubModelMeta>(
  RUNNINGHUB_MODEL_CATALOG.map((item) => [item.id.toLowerCase(), item])
);

// 兼容旧版别名展示
const LEGACY_ALIAS_MAP: Record<string, string> = {
  "nano-banana-pro": "rhart-image-n-pro-official/edit",
  "nano-banana-2": "rhart-image-n-g31-flash-official/image-to-image",
  "nano-banana-2-fast": "rhart-image-n-g31-flash/image-to-image",
  "nano-banana-v1": "rhart-image-v1-official/text-to-image",
  "flux-2-dev": "rhart-image/f-2-dev/edit",
  "rhart-image-n-pro-official": "rhart-image-n-pro-official/edit",
  "rhart-image-n-g31-flash-official": "rhart-image-n-g31-flash-official/image-to-image",
  "rhart-image-n-g31-flash": "rhart-image-n-g31-flash/image-to-image",
  "rhart-image-g-2-official": "rhart-image-g-2-official/image-to-image"
};

export interface ModelDisplayInfo {
  title: string;
  subtitle?: string;
  searchText: string;
}

export function getModelDisplayInfo(modelId: string): ModelDisplayInfo {
  const clean = (modelId || "").trim();
  const lower = clean.toLowerCase();
  const direct = CATALOG_MAP.get(lower);
  if (direct) {
    return {
      title: direct.label,
      subtitle: direct.endpoint,
      searchText: `${direct.id} ${direct.label} ${direct.endpoint} ${direct.keywords}`.toLowerCase()
    };
  }
  const aliasTarget = LEGACY_ALIAS_MAP[lower];
  if (aliasTarget) {
    const mapped = CATALOG_MAP.get(aliasTarget);
    if (mapped) {
      return {
        title: mapped.label,
        subtitle: clean,
        searchText: `${clean} ${mapped.id} ${mapped.label} ${mapped.endpoint} ${mapped.keywords}`.toLowerCase()
      };
    }
  }
  // 支持用户自定义「中文名 | 接口路径或URL」格式
  if (clean.includes("|")) {
    const [namePart, ...rest] = clean.split("|");
    const routePart = rest.join("|").trim();
    if (namePart.trim() && routePart) {
      return {
        title: namePart.trim(),
        subtitle: routePart,
        searchText: clean.toLowerCase()
      };
    }
  }
  return {
    title: clean,
    searchText: lower
  };
}

/** 清理用户直接从 RunningHub 官网文档复制的完整 URL（如 https://www.runninghub.cn/openapi/v2/xxx -> xxx） */
export function normalizeManualModelId(raw: string, isRunningHub: boolean): string {
  const trimmed = raw.trim();
  if (!isRunningHub) return trimmed;
  // 若带中文备注 "名称 | URL"，只规范化右侧 URL
  if (trimmed.includes("|")) {
    const [namePart, ...rest] = trimmed.split("|");
    const route = normalizeManualModelId(rest.join("|"), true);
    return namePart.trim() && route ? `${namePart.trim()} | ${route}` : trimmed;
  }
  const m = trimmed.match(/^https?:\/\/[^/]+\/openapi\/v2\/(.+)$/i);
  if (m && m[1]) {
    return m[1].replace(/^\/+/, "");
  }
  if (trimmed.toLowerCase().startsWith("/openapi/v2/")) {
    return trimmed.slice("/openapi/v2/".length).replace(/^\/+/, "");
  }
  return trimmed;
}

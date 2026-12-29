import type { ProviderProfile, ProviderProtocol } from "../types";

export interface ProviderTemplate {
  templateId: string;
  name: string;
  presetTag: string;
  protocol: ProviderProtocol;
  baseUrl: string;
  websiteUrl: string;
  supportsImage: boolean;
  supportsText: boolean;
  defaultModel: string;
  imageModels: string[];
  allModels: string[];
  polishModel: string;
  group: "recommended" | "more";
  origin: "official" | "relay" | "local";
  note: string;
  keywords: string[];
}

export const RUNNINGHUB_TEMPLATE_MODELS: string[] = [
  "rhart-image-n-pro-official/edit",
  "rhart-image-n-pro-official/text-to-image",
  "rhart-image-n-g31-flash-official/image-to-image",
  "rhart-image-n-g31-flash-official/text-to-image",
  "rhart-image-n-g31-flash/image-to-image",
  "rhart-image-n-g31-flash/text-to-image",
  "rhart-image-n-pro/edit",
  "rhart-image-n-pro/text-to-image",
  "rhart-image-n-pro-cl/edit",
  "qwen-image-edit",
  "seedream-v4"
];

export const PROVIDER_TEMPLATES: ProviderTemplate[] = [
  {
    templateId: "tpl-custom",
    name: "自定义中转 / 接口",
    presetTag: "custom",
    protocol: "open-ai-compat",
    baseUrl: "https://",
    websiteUrl: "",
    supportsImage: true,
    supportsText: true,
    defaultModel: "",
    imageModels: [],
    allModels: [],
    polishModel: "",
    group: "recommended",
    origin: "relay",
    note: "自由接入任意 OpenAI / Gemini 兼容中转站或私有服务，可自定义名称",
    keywords: ["custom", "自定义", "中转", "newapi", "oneapi", "relay", "聚合"]
  },
  {
    templateId: "tpl-tokeness",
    name: "Tokeness",
    presetTag: "tokeness",
    protocol: "open-ai-compat",
    baseUrl: "https://tokeness.ai/v1",
    websiteUrl: "https://tokeness.ai",
    supportsImage: true,
    supportsText: true,
    defaultModel: "gemini-nano-banana-pro",
    imageModels: ["gemini-nano-banana-pro"],
    allModels: ["gemini-nano-banana-pro"],
    polishModel: "",
    group: "recommended",
    origin: "relay",
    note: "第三方中转：已适配 Banana 透传、1K/2K/4K 档位与人民币余额查询",
    keywords: ["tokeness", "banana", "中转", "gemini", "gpt"]
  },
  {
    templateId: "tpl-runninghub",
    name: "RunningHub",
    presetTag: "runninghub",
    protocol: "running-hub",
    baseUrl: "https://www.runninghub.cn",
    websiteUrl: "https://www.runninghub.cn/console",
    supportsImage: true,
    supportsText: false,
    defaultModel: "rhart-image-n-pro-official/edit",
    imageModels: [...RUNNINGHUB_TEMPLATE_MODELS],
    allModels: [...RUNNINGHUB_TEMPLATE_MODELS],
    polishModel: "",
    group: "recommended",
    origin: "relay",
    note: "第三方聚合 / 中转：已适配 OpenAPI v2 生图端点、中文模型名与 RH币/钱包余额",
    keywords: ["runninghub", "rh", "banana", "comfy", "生图"]
  },
  {
    templateId: "tpl-antdigital",
    name: "Maas蚂蚁数科",
    presetTag: "antdigital",
    protocol: "open-ai-compat",
    baseUrl: "https://maas-api.antdigital.com/v1",
    websiteUrl: "https://maas.antdigital.com/",
    supportsImage: true,
    supportsText: true,
    defaultModel: "",
    imageModels: [],
    allModels: [],
    polishModel: "",
    group: "recommended",
    origin: "official",
    note: "官方直连：蚂蚁数科 MaaS 平台 OpenAI 兼容接口",
    keywords: ["蚂蚁", "蚂蚁数科", "maas", "antdigital", "antfin", "ling"]
  },
  {
    templateId: "tpl-deepseek",
    name: "DeepSeek",
    presetTag: "deepseek",
    protocol: "open-ai-compat",
    baseUrl: "https://api.deepseek.com/v1",
    websiteUrl: "https://platform.deepseek.com/api_keys",
    supportsImage: false,
    supportsText: true,
    defaultModel: "",
    imageModels: [],
    allModels: ["deepseek-chat", "deepseek-reasoner"],
    polishModel: "deepseek-chat",
    group: "recommended",
    origin: "official",
    note: "官方直连：已实测提示词润饰与账户余额查询",
    keywords: ["deepseek", "ds", "深度求索", "润饰"]
  },
  {
    templateId: "tpl-mimo",
    name: "小米 MiMo",
    presetTag: "mimo",
    protocol: "open-ai-compat",
    baseUrl: "https://api.xiaomimimo.com/v1",
    websiteUrl: "https://platform.xiaomimimo.com/",
    supportsImage: false,
    supportsText: true,
    defaultModel: "",
    imageModels: [],
    allModels: ["mimo-v2-flash"],
    polishModel: "mimo-v2-flash",
    group: "recommended",
    origin: "official",
    note: "官方直连：已实测提示词润饰与余额查询",
    keywords: ["xiaomi", "小米", "mimo", "润饰"]
  },
  {
    templateId: "tpl-longcat",
    name: "美团 LongCat",
    presetTag: "longcat",
    protocol: "open-ai-compat",
    baseUrl: "https://api.longcat.chat/openai/v1",
    websiteUrl: "https://longcat.chat/platform/api_keys",
    supportsImage: false,
    supportsText: true,
    defaultModel: "",
    imageModels: [],
    allModels: ["LongCat-Flash-Chat"],
    polishModel: "LongCat-Flash-Chat",
    group: "recommended",
    origin: "official",
    note: "官方直连：支持提示词润饰",
    keywords: ["meituan", "美团", "longcat", "龙猫", "润饰"]
  },
  {
    templateId: "tpl-sdwebui",
    name: "本地 SD WebUI / Forge",
    presetTag: "sdwebui",
    protocol: "sd-web-ui",
    baseUrl: "http://127.0.0.1:7860",
    websiteUrl: "http://127.0.0.1:7860",
    supportsImage: true,
    supportsText: false,
    defaultModel: "",
    imageModels: [],
    allModels: [],
    polishModel: "",
    group: "recommended",
    origin: "local",
    note: "本地部署（实验性）：直连本机 SD WebUI / Forge（--api），免 Key，支持多 LoRA",
    keywords: ["sd", "stable diffusion", "webui", "forge", "lora", "本地", "local"]
  },
  {
    templateId: "tpl-openai",
    name: "OpenAI 官方",
    presetTag: "openai",
    protocol: "open-ai-compat",
    baseUrl: "https://api.openai.com/v1",
    websiteUrl: "https://platform.openai.com/settings/organization/billing/overview",
    supportsImage: true,
    supportsText: true,
    defaultModel: "gpt-image-1",
    imageModels: ["gpt-image-1", "gpt-image-1-mini", "dall-e-3"],
    allModels: ["gpt-image-1", "gpt-image-1-mini", "dall-e-3", "gpt-4o-mini"],
    polishModel: "gpt-4o-mini",
    group: "more",
    origin: "official",
    note: "官方直连预设：按标准协议内置，暂未全量真机实测",
    keywords: ["openai", "gpt", "dalle", "chatgpt"]
  },
  {
    templateId: "tpl-gemini",
    name: "Google Gemini 官方",
    presetTag: "gemini",
    protocol: "gemini",
    baseUrl: "https://generativelanguage.googleapis.com",
    websiteUrl: "https://aistudio.google.com/apikey",
    supportsImage: true,
    supportsText: true,
    defaultModel: "gemini-2.5-flash-image-preview",
    imageModels: [
      "gemini-2.5-flash-image-preview",
      "gemini-2.0-flash-exp-image-generation",
      "imagen-3.0-generate-002"
    ],
    allModels: [
      "gemini-2.5-flash-image-preview",
      "gemini-2.0-flash-exp-image-generation",
      "imagen-3.0-generate-002",
      "gemini-2.0-flash"
    ],
    polishModel: "gemini-2.0-flash",
    group: "more",
    origin: "official",
    note: "官方直连预设：Gemini 原生协议，暂未全量真机实测",
    keywords: ["google", "gemini", "imagen", "aistudio", "banana"]
  },
  {
    templateId: "tpl-dashscope",
    name: "阿里云百炼（通义）",
    presetTag: "dashscope",
    protocol: "open-ai-compat",
    baseUrl: "https://dashscope.aliyuncs.com/compatible-mode/v1",
    websiteUrl: "https://bailian.console.aliyun.com/",
    supportsImage: true,
    supportsText: true,
    defaultModel: "qwen-image-3.0-pro",
    imageModels: ["qwen-image-3.0-pro", "wan2.7-image"],
    allModels: ["qwen-image-3.0-pro", "wan2.7-image", "qwen-plus"],
    polishModel: "qwen-plus",
    group: "more",
    origin: "official",
    note: "官方直连预设：兼容模式接入，暂未全量真机实测",
    keywords: ["aliyun", "阿里", "百炼", "通义", "qwen", "wan", "dashscope"]
  },
  {
    templateId: "tpl-ark",
    name: "火山方舟（豆包）",
    presetTag: "ark",
    protocol: "open-ai-compat",
    baseUrl: "https://ark.cn-beijing.volces.com/api/v3",
    websiteUrl: "https://console.volcengine.com/ark",
    supportsImage: true,
    supportsText: true,
    defaultModel: "doubao-seedream-5-0-pro-260628",
    imageModels: ["doubao-seedream-5-0-pro-260628"],
    allModels: ["doubao-seedream-5-0-pro-260628"],
    polishModel: "",
    group: "more",
    origin: "official",
    note: "官方直连预设：兼容协议接入，暂未全量真机实测",
    keywords: ["volc", "火山", "方舟", "豆包", "seedream", "ark", "字节"]
  },
  {
    templateId: "tpl-bigmodel",
    name: "智谱 BigModel",
    presetTag: "bigmodel",
    protocol: "open-ai-compat",
    baseUrl: "https://open.bigmodel.cn/api/paas/v4",
    websiteUrl: "https://open.bigmodel.cn/usercenter/apikeys",
    supportsImage: true,
    supportsText: true,
    defaultModel: "GLM-Image",
    imageModels: ["GLM-Image", "cogview-4-250304", "cogview-3-flash"],
    allModels: ["GLM-Image", "cogview-4-250304", "cogview-3-flash", "glm-4-flash"],
    polishModel: "glm-4-flash",
    group: "more",
    origin: "official",
    note: "官方直连预设：兼容协议接入，暂未全量真机实测",
    keywords: ["zhipu", "智谱", "glm", "bigmodel", "cogview"]
  },
  {
    templateId: "tpl-siliconflow",
    name: "硅基流动 SiliconFlow",
    presetTag: "siliconflow",
    protocol: "open-ai-compat",
    baseUrl: "https://api.siliconflow.cn/v1",
    websiteUrl: "https://cloud.siliconflow.cn/account/ak",
    supportsImage: true,
    supportsText: true,
    defaultModel: "Qwen/Qwen-Image",
    imageModels: ["Qwen/Qwen-Image"],
    allModels: ["Qwen/Qwen-Image", "Qwen/Qwen3-8B"],
    polishModel: "Qwen/Qwen3-8B",
    group: "more",
    origin: "official",
    note: "官方直连预设：支持查余额，暂未全量真机实测",
    keywords: ["siliconflow", "硅基", "硅基流动"]
  },
  {
    templateId: "tpl-hunyuan",
    name: "腾讯混元",
    presetTag: "hunyuan",
    protocol: "open-ai-compat",
    baseUrl: "https://api.hunyuan.cloud.tencent.com/v1",
    websiteUrl: "https://console.cloud.tencent.com/hunyuan",
    supportsImage: true,
    supportsText: true,
    defaultModel: "hunyuan-image",
    imageModels: ["hunyuan-image"],
    allModels: ["hunyuan-image", "hunyuan-turbos-latest"],
    polishModel: "hunyuan-turbos-latest",
    group: "more",
    origin: "official",
    note: "官方直连预设：兼容协议接入，暂未全量真机实测",
    keywords: ["tencent", "腾讯", "混元", "hunyuan"]
  },
  {
    templateId: "tpl-moonshot",
    name: "月之暗面 Kimi",
    presetTag: "moonshot",
    protocol: "open-ai-compat",
    baseUrl: "https://api.moonshot.cn/v1",
    websiteUrl: "https://platform.moonshot.cn/console/api-keys",
    supportsImage: false,
    supportsText: true,
    defaultModel: "",
    imageModels: [],
    allModels: ["moonshot-v1-8k"],
    polishModel: "moonshot-v1-8k",
    group: "more",
    origin: "official",
    note: "官方直连预设：支持查余额，暂未全量真机实测",
    keywords: ["kimi", "moonshot", "月之暗面", "润饰"]
  },
  {
    templateId: "tpl-minimax",
    name: "MiniMax",
    presetTag: "minimax",
    protocol: "open-ai-compat",
    baseUrl: "https://api.minimaxi.com/v1",
    websiteUrl: "https://platform.minimaxi.com/user-center/basic-information/interface-key",
    supportsImage: false,
    supportsText: true,
    defaultModel: "",
    imageModels: [],
    allModels: ["MiniMax-M2.5"],
    polishModel: "MiniMax-M2.5",
    group: "more",
    origin: "official",
    note: "官方直连预设：兼容协议接入，暂未全量真机实测",
    keywords: ["minimax", "海螺", "润饰"]
  }
];

export function templateAsPreviewProfile(tpl: ProviderTemplate): ProviderProfile {
  return {
    id: tpl.templateId,
    name: tpl.name,
    protocol: tpl.protocol,
    presetTag: tpl.presetTag,
    baseUrl: tpl.baseUrl,
    websiteUrl: tpl.websiteUrl,
    apiKey: "",
    defaultModel: tpl.defaultModel,
    imageModels: tpl.imageModels,
    allModels: tpl.allModels,
    polishModel: tpl.polishModel,
    supportsImage: tpl.supportsImage,
    supportsText: tpl.supportsText
  };
}

export function suggestInstanceName(baseName: string, existingProfiles: ProviderProfile[]): string {
  const existing = new Set(existingProfiles.map((p) => p.name.trim().toLowerCase()));
  if (!existing.has(baseName.trim().toLowerCase())) return baseName;
  for (let i = 2; i <= 99; i++) {
    const cand = `${baseName}-${i}`;
    if (!existing.has(cand.toLowerCase())) return cand;
  }
  return `${baseName}-${Date.now().toString().slice(-3)}`;
}

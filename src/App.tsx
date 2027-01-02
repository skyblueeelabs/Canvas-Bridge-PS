import React, { useEffect, useMemo, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { open, save } from "@tauri-apps/plugin-dialog";
import { api } from "./api";
import { ModelPicker } from "./components/ModelPicker";
import { SuppliersTab } from "./components/SuppliersTab";
import { SupportTab } from "./components/SupportTab";
import { CompareModal } from "./components/CompareModal";
import { MultiCompareModal } from "./components/MultiCompareModal";
import {
  ProviderSelect,
  ProviderIcon,
  hostOf,
  isLocalEngineProtocol,
  localEngineLabel
} from "./components/ProviderSelect";
import { LogPanel } from "./components/LogPanel";
import { OutputWorkbench } from "./components/OutputWorkbench";
import { UpdateModal } from "./components/UpdateModal";
import { ComfyWorkflowModal } from "./components/ComfyWorkflowModal";
import {
  loadCachedBalances,
  logsStore,
  protocolFullUrlFrom,
  recordModelDuration,
  removeCachedBalances,
  saveCachedBalance,
  useLogCount
} from "./stores/runtimeStores";
import type {
  AppDataInfo,
  AppSettings,
  BridgePluginStatus,
  BridgeStatus,
  CapturedImage,
  ComfyModelCatalog,
  ComfyWorkflowItem,
  DockMode,
  GeneratedImage,
  GenerationTask,
  LogEntry,
  LogLevel,
  PhotoshopInstallation,
  PromptHistoryItem,
  PromptPreset,
  ProviderBalance,
  ProviderProfile,
  ProxyMode,
  ProxyStatus,
  ReferenceImageItem,
  SdLoraSelection,
  SdWebUiResources,
  UpdateMetadata,
  UpdateSource
} from "./types";

type TabId = "workspace" | "history" | "suppliers" | "settings" | "logs" | "support";

const ASPECT_OPTIONS = ["auto", "1:1", "16:9", "9:16", "4:3", "3:4", "3:2", "2:3"];
const TIER_OPTIONS = ["1K", "2K", "4K"];
const SITE_URL_CN = "https://1j8rgqux2ygtj.space.mcode.cn";
const SITE_URL_GLOBAL = "https://skyblueeelabs.github.io/Canvas-Bridge-PS/";
const GITHUB_REPO_URL = "https://github.com/skyblueeelabs/Canvas-Bridge-PS";

function comfyMappedString(workflow: ComfyWorkflowItem | null, ref?: { nodeId: string; field: string } | null): string {
  if (!workflow || !ref) return "";
  const node = workflow.workflowJson[ref.nodeId] as { inputs?: Record<string, unknown> } | undefined;
  const value = node?.inputs?.[ref.field];
  return typeof value === "string" ? value : "";
}

function comfyMappedNumber(workflow: ComfyWorkflowItem | null, ref?: { nodeId: string; field: string } | null): number | null {
  if (!workflow || !ref) return null;
  const node = workflow.workflowJson[ref.nodeId] as { inputs?: Record<string, unknown> } | undefined;
  const value = node?.inputs?.[ref.field];
  return typeof value === "number" && Number.isFinite(value) ? value : null;
}

function comfyPrimaryModelType(workflow: ComfyWorkflowItem | null): "checkpoint" | "unet" | null {
  if (!workflow) return null;
  return workflow.mapping.primaryModelType || (workflow.mapping.checkpoint ? "checkpoint" : workflow.mapping.unet ? "unet" : null);
}

function comfyPrimaryModelRef(workflow: ComfyWorkflowItem | null) {
  if (!workflow) return null;
  const type = comfyPrimaryModelType(workflow);
  return workflow.mapping.primaryModel || (type === "unet" ? workflow.mapping.unet : workflow.mapping.checkpoint || workflow.mapping.unet) || null;
}

/** 从本地引擎余额 summary（形如「显存 9.1/12GB」）解析已用比例，解析失败返回 null */
function localVramRatio(summary: string): number | null {
  const match = /(\d+(?:\.\d+)?)\s*\/\s*(\d+(?:\.\d+)?)\s*GB/i.exec(summary);
  if (!match) return null;
  const total = Number(match[2]);
  if (!(total > 0)) return null;
  return Math.min(1, Math.max(0, Number(match[1]) / total));
}

function dockLabel(mode: DockMode): string {
  if (mode === "smart-ps-top") return "智能置顶PS";
  if (mode === "always-on-top") return "全局置顶";
  return "普通窗口";
}

function nextDockMode(mode: DockMode): DockMode {
  if (mode === "smart-ps-top") return "always-on-top";
  if (mode === "always-on-top") return "normal";
  return "smart-ps-top";
}

function maySupportBalance(p?: ProviderProfile | null): boolean {
  if (!p) return false;
  if (p.protocol === "sd-web-ui" || p.protocol === "comfy-ui" || p.protocol === "running-hub") return true;
  if (p.protocol === "gemini") return false;
  const tag = (p.presetTag || "").trim().toLowerCase();
  const url = (p.baseUrl || "").trim().toLowerCase();
  if (
    tag === "runninghub" ||
    tag === "deepseek" ||
    tag === "siliconflow" ||
    tag === "moonshot" ||
    tag === "mimo" ||
    url.includes("runninghub.cn") ||
    url.includes("runninghub.ai") ||
    url.includes("deepseek.com") ||
    url.includes("siliconflow.") ||
    url.includes("moonshot.") ||
    url.includes("xiaomimimo.com")
  ) {
    return true;
  }
  const knownUnsupported =
    [
      "openai",
      "gemini",
      "dashscope",
      "ark",
      "bigmodel",
      "hunyuan",
      "minimax",
      "longcat"
    ].includes(tag) ||
    url.includes("api.openai.com") ||
    url.includes("googleapis.com") ||
    url.includes("dashscope.aliyuncs.com") ||
    url.includes("volces.com") ||
    url.includes("bigmodel.cn") ||
    url.includes("hunyuan.cloud.tencent.com") ||
    url.includes("minimaxi.com") ||
    url.includes("minimax.chat") ||
    url.includes("longcat.chat");
  return !knownUnsupported;
}

function formatPromptHistoryTime(iso: string): string {
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return "";
  return d.toLocaleString("zh-CN", {
    month: "2-digit",
    day: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
    hour12: false
  });
}

function uniqueStrings(items: string[]): string[] {
  const out: string[] = [];
  const seen = new Set<string>();
  for (const raw of items) {
    const clean = raw.trim();
    if (clean && !seen.has(clean)) {
      seen.add(clean);
      out.push(clean);
    }
  }
  return out;
}

function pickDefaultImageModel(p?: ProviderProfile | null): string {
  if (!p) return "";
  return (
    p.defaultModel ||
    p.enabledImageModels?.[0] ||
    p.imageModels[0] ||
    p.allModels[0] ||
    ""
  );
}

const LogTabLabel: React.FC = React.memo(() => {
  const count = useLogCount();
  return <>日志{count > 0 ? ` (${count})` : ""}</>;
});

export const App: React.FC = () => {
  const [tab, setTab] = useState<TabId>("workspace");
  const [settings, setSettings] = useState<AppSettings | null>(null);
  const [presets, setPresets] = useState<PromptPreset[]>([]);
  const [promptHistory, setPromptHistory] = useState<PromptHistoryItem[]>([]);
  const [showPromptHistory, setShowPromptHistory] = useState(false);
  const [tasks, setTasks] = useState<GenerationTask[]>([]);
  const [bridge, setBridge] = useState<BridgeStatus>({
    connected: false,
    port: 27182,
    doc: { hasDocument: false },
    psWindowFound: false
  });
  const [pluginStatus, setPluginStatus] = useState<BridgePluginStatus | null>(null);
  const [installingPlugin, setInstallingPlugin] = useState(false);
  const [resettingBridge, setResettingBridge] = useState(false);
  const [appDataInfo, setAppDataInfo] = useState<AppDataInfo | null>(null);
  const [appVersion, setAppVersion] = useState("0.1.0");
  const [checkingUpdate, setCheckingUpdate] = useState(false);
  const [availableUpdate, setAvailableUpdate] = useState<UpdateMetadata | null>(null);
  const [updateModalOpen, setUpdateModalOpen] = useState(false);
  const [updateStatusHint, setUpdateStatusHint] = useState("");
  const [settingsNavSection, setSettingsNavSection] = useState<
    "all" | "dock" | "ps" | "storage" | "bridge" | "network"
  >("all");

  // Workspace states
  const [selectedModel, setSelectedModel] = useState("");
  const [capture, setCapture] = useState<CapturedImage | null>(null);
  const [refs, setRefs] = useState<ReferenceImageItem[]>([]);
  const [prompt, setPrompt] = useState("");
  const [aspectRatio, setAspectRatio] = useState("auto");
  const [resolutionTier, setResolutionTier] = useState("1K");
  const [count, setCount] = useState(1);
  const [slotSelections, setSlotSelections] = useState<Array<{ profileId: string; model: string } | null>>([]);
  const [multiModelOpen, setMultiModelOpen] = useState(false);
  const [fitMode, setFitMode] = useState<"selection" | "canvas" | "center">("selection");
  const [autoPlace, setAutoPlace] = useState(true);
  const [lockShapeOnEdit, setLockShapeOnEdit] = useState(false);
  const [contextPaddingPct, setContextPaddingPct] = useState(0);
  const [applySelectionMask, setApplySelectionMask] = useState(true);
  const [maskFeatherPx, setMaskFeatherPx] = useState(8);
  const [sdDenoising, setSdDenoising] = useState(0.45);
  const [sdSteps, setSdSteps] = useState(24);
  const [sdCfgScale, setSdCfgScale] = useState(7.0);
  const [sdNegativePrompt, setSdNegativePrompt] = useState("");
  const [sdLoras, setSdLoras] = useState<SdLoraSelection[]>([]);
  const [sdLoraDraft, setSdLoraDraft] = useState("");
  const [sdSampler, setSdSampler] = useState("DPM++ 2M");
  const [sdScheduler, setSdScheduler] = useState("Automatic");
  const [sdSeed, setSdSeed] = useState(-1);
  const [sdClipSkip, setSdClipSkip] = useState<number | null>(null);
  const [sdVae, setSdVae] = useState("Automatic");
  const [sdResizeMode, setSdResizeMode] = useState(0);
  const [sdHiresFix, setSdHiresFix] = useState(false);
  const [sdHiresScale, setSdHiresScale] = useState(1.5);
  const [sdHiresUpscaler, setSdHiresUpscaler] = useState("Latent");
  const [sdHiresDenoising, setSdHiresDenoising] = useState(0.45);
  const [sdAdvancedOpen, setSdAdvancedOpen] = useState(false);
  const [sdResources, setSdResources] = useState<SdWebUiResources | null>(null);
  const [sdResourcesLoading, setSdResourcesLoading] = useState(false);
  const [comfyWorkflows, setComfyWorkflows] = useState<ComfyWorkflowItem[]>([]);
  const [comfyModalOpen, setComfyModalOpen] = useState(false);
  const [comfyCatalog, setComfyCatalog] = useState<ComfyModelCatalog | null>(null);
  const [comfyCatalogLoading, setComfyCatalogLoading] = useState(false);
  const [comfyModelOverride, setComfyModelOverride] = useState("");
  const [comfyStepsTouched, setComfyStepsTouched] = useState(false);
  const [comfyCfgTouched, setComfyCfgTouched] = useState(false);

  useEffect(() => {
    if (!settings) return;
    setContextPaddingPct(settings.contextPaddingPct ?? 0);
    setApplySelectionMask(settings.autoApplySelectionMask ?? true);
    setMaskFeatherPx(settings.maskFeatherPx ?? 8);
  }, [
    settings?.contextPaddingPct,
    settings?.autoApplySelectionMask,
    settings?.maskFeatherPx
  ]);

  // UI feedback states
  const [busyCapture, setBusyCapture] = useState(false);
  const [autoCaptureRetryTick, setAutoCaptureRetryTick] = useState(0);
  const [busyModelIds, setBusyModelIds] = useState<string[]>([]);
  const [balances, setBalances] = useState<Record<string, ProviderBalance>>(() =>
    loadCachedBalances()
  );
  const [balanceErrors, setBalanceErrors] = useState<Record<string, string>>({});
  const [busyBalanceIds, setBusyBalanceIds] = useState<string[]>([]);
  const [polishing, setPolishing] = useState(false);
  const [lastPlacedLayer, setLastPlacedLayer] = useState<{
    docId: number | null;
    layerId: number;
  } | null>(null);
  const [theme, setTheme] = useState<"dark" | "light">(() => {
    try {
      return localStorage.getItem("cb_theme") === "light" ? "light" : "dark";
    } catch {
      return "dark";
    }
  });
  const [toast, setToast] = useState<{ text: string; tone: "info" | "ok" | "err" } | null>(null);
  const [editingProfileId, setEditingProfileId] = useState<string>("");
  const suppliersLeaveGuardRef = useRef<((proceed: () => void) => boolean) | null>(null);
  const navigateTab = (next: typeof tab) => {
    if (next === tab) return;
    if (tab === "suppliers" && suppliersLeaveGuardRef.current) {
      const blocked = suppliersLeaveGuardRef.current(() => setTab(next));
      if (blocked) return;
    }
    setTab(next);
  };
  const [presetTitleInput, setPresetTitleInput] = useState("");
  const [savingPreset, setSavingPreset] = useState(false);
  const [presetsCollapsed, setPresetsCollapsed] = useState<boolean>(() => {
    try {
      return localStorage.getItem("cb_presets_collapsed") === "1";
    } catch {
      return false;
    }
  });
  const [compareState, setCompareState] = useState<{
    open: boolean;
    image: GeneratedImage | null;
    task: GenerationTask | null;
  }>({ open: false, image: null, task: null });
  const [overviewTask, setOverviewTask] = useState<GenerationTask | null>(null);
  const [selectedOutputTaskId, setSelectedOutputTaskId] = useState<string | null>(null);
  const [isWideWorkbench, setIsWideWorkbench] = useState<boolean>(() =>
    typeof window !== "undefined" ? window.matchMedia("(min-width: 780px)").matches : false
  );
  const [capturePreviews, setCapturePreviews] = useState<Record<string, string>>({});
  const [fullImagePreviews, setFullImagePreviews] = useState<Record<string, string>>({});
  const [backupDirDraft, setBackupDirDraft] = useState("");
  const [cleaningBackup, setCleaningBackup] = useState(false);
  const [proxyStatus, setProxyStatus] = useState<ProxyStatus | null>(null);
  const [proxyUrlDraft, setProxyUrlDraft] = useState("");
  const [psInstalls, setPsInstalls] = useState<PhotoshopInstallation[]>([]);
  const [scanningPs, setScanningPs] = useState(false);
  const [launchingPs, setLaunchingPs] = useState(false);
  const [psMenuOpen, setPsMenuOpen] = useState(false);
  const [customPsDraft, setCustomPsDraft] = useState("");
  const [psWarmingUp, setPsWarmingUp] = useState(false);
  const [showPluginRepair, setShowPluginRepair] = useState(false);
  const psMenuRef = useRef<HTMLDivElement | null>(null);
  const autoLaunchTriedRef = useRef(false);
  const psWarmupTimerRef = useRef<number | null>(null);
  const prevPsFoundRef = useRef(false);

  const startPsWarmup = (durationMs: number) => {
    if (psWarmupTimerRef.current) {
      window.clearTimeout(psWarmupTimerRef.current);
    }
    setPsWarmingUp(true);
    setShowPluginRepair(false);
    psWarmupTimerRef.current = window.setTimeout(() => {
      psWarmupTimerRef.current = null;
      setPsWarmingUp(false);
    }, durationMs);
  };

  const clearPsWarmup = () => {
    if (psWarmupTimerRef.current) {
      window.clearTimeout(psWarmupTimerRef.current);
      psWarmupTimerRef.current = null;
    }
    setPsWarmingUp(false);
  };
  const [confirmClearHistory, setConfirmClearHistory] = useState(false);
  const [confirmClearPromptOpen, setConfirmClearPromptOpen] = useState(false);
  const [confirmClearPromptHistoryOpen, setConfirmClearPromptHistoryOpen] = useState(false);

  // Favorite & History grouping states
  const DEFAULT_FAV_GROUP = "默认收藏";
  const [historyGroupFilter, setHistoryGroupFilter] = useState<string>("__all__");
  const [historySearch, setHistorySearch] = useState("");
  const [lastFavGroup, setLastFavGroup] = useState<string>(DEFAULT_FAV_GROUP);
  const [creatingGroup, setCreatingGroup] = useState(false);
  const [newGroupDraft, setNewGroupDraft] = useState("");
  const [renamingGroup, setRenamingGroup] = useState<string | null>(null);
  const [renameGroupDraft, setRenameGroupDraft] = useState("");
  const [collapsedGroups, setCollapsedGroups] = useState<Record<string, boolean>>({});

  const fileInputRef = useRef<HTMLInputElement | null>(null);
  const toastTimer = useRef<number | null>(null);
  const clearConfirmTimer = useRef<number | null>(null);
  const bridgeConnectedRef = useRef(false);
  const previewInFlightRef = useRef<Set<string>>(new Set());
  const fullImageInFlightRef = useRef<Set<string>>(new Set());
  const activeProfileRef = useRef<ProviderProfile | null>(null);
  const comfyCatalogRequestIdRef = useRef(0);
  const queriedBalanceKeyRef = useRef<Record<string, string>>({});
  const fetchedSdResKeyRef = useRef<string>("");
  const taskStatusRef = useRef<Record<string, string>>({});
  const lastAutoCapSigRef = useRef<string>("");
  const captureSeqRef = useRef(0);
  const captureInFlightRef = useRef(false);
  const captureInFlightSeqRef = useRef(0);
  const pendingAutoCaptureRef = useRef<{ sig: string; docId?: number } | null>(null);

  const pushLog = (level: LogLevel, text: string, detail?: string) => {
    logsStore.push(level, text, detail);
  };

  const showToast = (
    text: string,
    tone: "info" | "ok" | "err" = "info",
    detail?: string,
    writeLog = true
  ) => {
    setToast({ text, tone });
    if (writeLog) {
      pushLog(tone === "ok" ? "ok" : tone === "err" ? "error" : "info", text, detail);
    }
    if (toastTimer.current) window.clearTimeout(toastTimer.current);
    toastTimer.current = window.setTimeout(() => setToast(null), 3200);
  };

  useEffect(() => {
    (async () => {
      try {
        const [s, p, ph, t, st, pluginSt, dataInfo, ver, proxySt, installs, comfyWfs] = await Promise.all([
          api.getSettings(),
          api.getPresets(),
          api.getPromptHistory(),
          api.getTasks(),
          api.getBridgeStatus(),
          api.getBridgePluginStatus().catch(() => null),
          api.getAppDataInfo().catch(() => null),
          api.getAppVersion().catch(() => "0.1.0"),
          api.getProxyStatus().catch(() => null),
          api.listPhotoshopInstallations().catch(() => [] as PhotoshopInstallation[]),
          api.listComfyWorkflows().catch(() => [] as ComfyWorkflowItem[])
        ]);
        setSettings(s);
        setComfyWorkflows(comfyWfs);
        setPsInstalls(installs);
        setBackupDirDraft(s.backupDir || "");
        setProxyUrlDraft(s.proxyUrl || "");
        setProxyStatus(proxySt);
        setPresets(p);
        setPromptHistory(ph);
        setTasks(t);
        setBridge(st);
        setPluginStatus(pluginSt);
        setAppDataInfo(dataInfo);
        setAppVersion(ver);
        // 本地引擎的显存 / 队列是实时指标，不跨会话沿用缓存（同步清掉 localStorage 旧版「本地免费」），交给随后的静默探测刷新
        const localEngineIds = s.profiles
          .filter((x) => isLocalEngineProtocol(x.protocol))
          .map((x) => x.id);
        removeCachedBalances(localEngineIds);
        setBalances((prev) => {
          const localIds = new Set(localEngineIds);
          const kept = Object.entries(prev).filter(([id]) => !localIds.has(id));
          return kept.length === Object.keys(prev).length ? prev : Object.fromEntries(kept);
        });
        bridgeConnectedRef.current = st.connected;
        prevPsFoundRef.current = st.psWindowFound;
        if (s.autoLaunchPs && !st.psWindowFound && !autoLaunchTriedRef.current) {
          autoLaunchTriedRef.current = true;
          api
            .launchPhotoshop(s.preferredPsPath || undefined, false)
            .then((res) => {
              if (res.status === "launched") {
                startPsWarmup(25000);
                showToast(`已自动启动 ${res.label}，等待桥接连接…`, "ok");
              }
            })
            .catch((err) => {
              showToast(`自动启动 PS 失败：${String(err)}`, "err");
            });
        }
        setAutoPlace(s.autoPlaceAfterGen);
        setLockShapeOnEdit(s.lockShapeOnEdit ?? false);
        setContextPaddingPct(s.contextPaddingPct ?? 0);
        setApplySelectionMask(s.autoApplySelectionMask ?? true);
        setMaskFeatherPx(s.maskFeatherPx ?? 8);
        setFitMode(s.defaultFitMode || "selection");
        const active = s.profiles.find((x) => x.id === s.activeProfileId) || s.profiles[0];
        const polish = s.profiles.find((x) => x.id === s.activePolishProfileId) || active;
        if (active) {
          const initialModel = pickDefaultImageModel(active);
          setSelectedModel(initialModel);
          setEditingProfileId(active.id);
          pushLog(
            "info",
            "已加载本地配置",
            `${s.profiles.length} 个供应商 · 生图 ${active.name}${polish && polish.id !== active.id ? ` · 润饰 ${polish.name}` : ""}${initialModel ? ` · ${initialModel}` : ""}`
          );
        }
        pushLog(
          "info",
          "文件备份设置",
          `原图备份：${s.backupOriginal ? "开" : "关"} · AI 生图保存：${s.saveAiImages ? (s.keepPlacedOnly ? "仅已回贴" : s.keepLatestOnly ? "仅最近一轮" : "全部") : "关"} · ${s.backupDir}`
        );
        if (st.connected) {
          pushLog("ok", "Photoshop 桥接已连接", `127.0.0.1:${st.port}`);
        }
      } catch (e) {
        showToast(`初始化失败: ${String(e)}`, "err");
      }
    })();

    let unlistenStatus: (() => void) | null = null;
    let unlistenTask: (() => void) | null = null;
    let unlistenLog: (() => void) | null = null;

    listen<LogEntry>("app:log", (ev) => {
      logsStore.pushEntry(ev.payload);
    }).then((fn) => {
      unlistenLog = fn;
    });

    listen<BridgeStatus>("ps:status", (ev) => {
      const st = ev.payload;
      setBridge(st);
      if (st.connected !== bridgeConnectedRef.current) {
        bridgeConnectedRef.current = st.connected;
        pushLog(
          st.connected ? "ok" : "warn",
          st.connected ? "Photoshop 桥接已连接" : "Photoshop 桥接已断开",
          `127.0.0.1:${st.port}${st.doc.hasDocument ? ` · ${st.doc.title || "未命名文档"}` : ""}`
        );
      }
    }).then((fn) => {
      unlistenStatus = fn;
    });

    listen<GenerationTask>("task:updated", (ev) => {
      const updated = ev.payload;
      const prevStatus = taskStatusRef.current[updated.id];
      taskStatusRef.current[updated.id] = updated.status;
      setTasks((prev) => {
        const idx = prev.findIndex((x) => x.id === updated.id);
        if (idx >= 0) {
          const next = [...prev];
          next[idx] = updated;
          return next;
        }
        return [updated, ...prev].slice(0, 80);
      });
      if (updated.status === "cancelled") {
        pushLog("warn", `已取消 · ${updated.model}`);
      }
      if (updated.placed && typeof updated.placedLayerId === "number") {
        setLastPlacedLayer({
          docId: updated.captureDocId ?? null,
          layerId: updated.placedLayerId
        });
      }
      if (updated.status === "succeeded" && prevStatus !== "succeeded") {
        if (typeof updated.durationMs === "number" && updated.durationMs > 0) {
          recordModelDuration(updated.model, updated.durationMs);
        }
        const cur = activeProfileRef.current;
        if (
          cur &&
          cur.protocol !== "sd-web-ui" &&
          maySupportBalance(cur) &&
          (cur.protocol === "comfy-ui" || cur.apiKey.trim())
        ) {
          handleQueryBalance(cur, true);
        }
      }
    }).then((fn) => {
      unlistenTask = fn;
    });

    return () => {
      if (unlistenStatus) unlistenStatus();
      if (unlistenTask) unlistenTask();
      if (unlistenLog) unlistenLog();
      if (toastTimer.current) window.clearTimeout(toastTimer.current);
      if (clearConfirmTimer.current) window.clearTimeout(clearConfirmTimer.current);
    };
  }, []);

  useEffect(() => {
    if (settings) {
      setBackupDirDraft(settings.backupDir || "");
      setProxyUrlDraft(settings.proxyUrl || "");
    }
  }, [settings?.backupDir, settings?.proxyUrl]);

  const refreshProxyStatus = async () => {
    try {
      setProxyStatus(await api.getProxyStatus());
    } catch {
      // ignore
    }
  };

  useEffect(() => {
    if (tab === "settings") {
      refreshProxyStatus();
    }
  }, [tab]);

  useEffect(() => {
    const mq = window.matchMedia("(min-width: 780px)");
    const onChange = () => setIsWideWorkbench(mq.matches);
    onChange();
    mq.addEventListener("change", onChange);
    return () => mq.removeEventListener("change", onChange);
  }, []);

  const settingsRef = useRef<AppSettings | null>(null);
  settingsRef.current = settings;
  const availableUpdateRef = useRef<UpdateMetadata | null>(null);
  availableUpdateRef.current = availableUpdate;

  // 自动更新检查：启动 45 秒后（距上次 ≥ 1 小时）静默检查，之后常驻每 1 小时复查一次；
  // 1 小时内重启或热重载跳过本次，避免重复请求与日志刷屏（手动点「检查更新」不受冷却限制）
  useEffect(() => {
    if (!settings || settings.autoCheckUpdate === false) return;
    const HOUR_MS = 60 * 60 * 1000;
    const STARTUP_DELAY_MS = 45_000;
    let cancelled = false;
    let timer: number | null = null;

    const runSilentCheck = async () => {
      if (cancelled) return;
      const cur = settingsRef.current;
      if (!cur || cur.autoCheckUpdate === false) return;
      if (!availableUpdateRef.current) {
        try {
          const meta = await api.checkUpdate(
            (cur.updateSource as UpdateSource) || "auto",
            true
          );
          if (cancelled) return;
          const nowIso = new Date().toISOString();
          setSettings((prev) => (prev ? { ...prev, lastUpdateCheckAt: nowIso } : prev));
          if (meta && meta.version !== cur.skippedUpdateVersion) {
            setAvailableUpdate(meta);
            setUpdateStatusHint(`发现新版本 v${meta.version}`);
            setUpdateModalOpen(true);
          }
        } catch {
          // 静默检查失败不弹报错
        }
      }
      if (!cancelled) {
        timer = window.setTimeout(runSilentCheck, HOUR_MS);
      }
    };

    const lastTs = settings.lastUpdateCheckAt ? Date.parse(settings.lastUpdateCheckAt) : NaN;
    const elapsed = Number.isFinite(lastTs) ? Math.max(0, Date.now() - lastTs) : Infinity;
    const initialDelay =
      elapsed >= HOUR_MS ? STARTUP_DELAY_MS : Math.max(STARTUP_DELAY_MS, HOUR_MS - elapsed);

    timer = window.setTimeout(runSilentCheck, initialDelay);
    return () => {
      cancelled = true;
      if (timer !== null) window.clearTimeout(timer);
    };
  }, [settings?.autoCheckUpdate]);

  useEffect(() => {
    if (!multiModelOpen) return;
    const onKey = (ev: KeyboardEvent) => {
      if (ev.key === "Escape") setMultiModelOpen(false);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [multiModelOpen]);

  useEffect(() => {
    document.documentElement.setAttribute("data-theme", theme);
    try {
      localStorage.setItem("cb_theme", theme);
    } catch {
      // ignore storage errors
    }
  }, [theme]);

  const ensureOriginalForTask = (task: GenerationTask | null) => {
    const cid = task?.captureId;
    if (!cid || capture?.id === cid || capturePreviews[cid] || previewInFlightRef.current.has(cid)) {
      return;
    }
    previewInFlightRef.current.add(cid);
    api
      .getCapturePreview(cid)
      .then((url) => {
        setCapturePreviews((prev) => (prev[cid] ? prev : { ...prev, [cid]: url }));
      })
      .catch(() => {
        // 原图已被清理时静默降级为单图预览
      })
      .finally(() => {
        previewInFlightRef.current.delete(cid);
      });
  };

  const ensureFullImage = (img: GeneratedImage | null) => {
    if (!img) return;
    // 零拷贝 cbimg 协议直接去除 ?w=360 即得原尺寸 URL，无需 IPC 往返
    if (protocolFullUrlFrom(img.previewDataUrl)) return;
    const isThumb = img.previewDataUrl.startsWith("data:image/jpeg");
    if (!isThumb || fullImagePreviews[img.id] || fullImageInFlightRef.current.has(img.id)) {
      return;
    }
    fullImageInFlightRef.current.add(img.id);
    api
      .getImagePreview(img.id)
      .then((url) => {
        setFullImagePreviews((prev) => {
          const keys = Object.keys(prev);
          const next = { ...prev, [img.id]: url };
          if (keys.length >= 20) {
            delete next[keys[0]];
          }
          return next;
        });
      })
      .catch(() => {
        // 原图已被用户手动移走或删除时静默回退缩略图
      })
      .finally(() => {
        fullImageInFlightRef.current.delete(img.id);
      });
  };

  // 打开对比/总览时按需从本地缓存读取任务对应的原图，保证“原图 ↔ AI 生成”滑块始终可用
  useEffect(() => {
    if (compareState.open) ensureOriginalForTask(compareState.task);
    ensureOriginalForTask(overviewTask);
  }, [compareState.open, compareState.task, overviewTask, capture?.id, capturePreviews]);

  // 历史记录重启后 previewDataUrl 是 320px JPEG 缩略图；打开单图对比时按需从磁盘读取原尺寸 PNG
  useEffect(() => {
    if (!compareState.open || !compareState.image) return;
    ensureFullImage(compareState.image);
  }, [compareState.open, compareState.image, fullImagePreviews]);

  const originalUrlForTask = (task: GenerationTask | null): string | null => {
    const cid = task?.captureId;
    if (!cid) return null;
    if (capture && capture.id === cid) return capture.previewDataUrl;
    return capturePreviews[cid] || null;
  };

  // Support Ctrl+V pasting reference images anywhere in workspace
  useEffect(() => {
    const onPaste = (ev: ClipboardEvent) => {
      if (tab !== "workspace") return;
      const items = ev.clipboardData?.items;
      if (!items) return;
      for (const item of Array.from(items)) {
        if (item.type.startsWith("image/")) {
          const file = item.getAsFile();
          if (file) addReferenceFile(file);
        }
      }
    };
    window.addEventListener("paste", onPaste);
    return () => window.removeEventListener("paste", onPaste);
  }, [tab]);

  const imageProfiles = useMemo(
    () => (settings?.profiles || []).filter((p) => p.supportsImage),
    [settings]
  );
  const textProfiles = useMemo(
    () => (settings?.profiles || []).filter((p) => p.supportsText),
    [settings]
  );
  const activeProfile = useMemo(() => {
    if (!settings) return null;
    const found = settings.profiles.find((p) => p.id === settings.activeProfileId);
    if (found && found.supportsImage) return found;
    return (
      settings.profiles.find((p) => p.supportsImage) ||
      found ||
      settings.profiles[0] ||
      null
    );
  }, [settings]);

  const activeComfyWorkflow = useMemo(
    () =>
      comfyWorkflows.find((w) => w.name === selectedModel.trim() || w.id === selectedModel.trim()) ||
      comfyWorkflows[0] ||
      null,
    [comfyWorkflows, selectedModel]
  );
  const comfySupportsReferences = Boolean(
    activeComfyWorkflow?.mapping.referenceImage ||
      activeComfyWorkflow?.mapping.supportsMultiReference
  );
  const comfyReferenceUploadDisabled =
    activeProfile?.protocol === "comfy-ui" && !comfySupportsReferences;
  const comfyReferenceUploadDisabledRef = useRef(comfyReferenceUploadDisabled);
  comfyReferenceUploadDisabledRef.current = comfyReferenceUploadDisabled;
  const isComfyReferenceWorkflow =
    activeProfile?.protocol === "comfy-ui" && comfySupportsReferences;
  // 图生图 / 指令修图工作流必须先有 PS 输入图；文生图工作流则可抓可不抓
  const comfyNeedsCapture =
    activeProfile?.protocol === "comfy-ui" && !!activeComfyWorkflow?.mapping.inputImage;

  useEffect(() => {
    activeProfileRef.current = activeProfile;
  }, [activeProfile]);

  const requestComfyCatalog = async (profile: ProviderProfile, showError = true) => {
    const requestId = ++comfyCatalogRequestIdRef.current;
    const isCurrent = () => {
      const current = activeProfileRef.current;
      return requestId === comfyCatalogRequestIdRef.current && current?.id === profile.id && current.baseUrl === profile.baseUrl && current.protocol === profile.protocol;
    };
    setComfyCatalogLoading(true);
    try {
      const catalog = await api.fetchComfyCatalog(profile);
      if (isCurrent()) setComfyCatalog(catalog);
    } catch (error) {
      if (isCurrent()) {
        setComfyCatalog(null);
        if (showError) showToast(`读取 ComfyUI 模型目录失败：${String(error)}`, "err");
      }
    } finally {
      if (isCurrent()) setComfyCatalogLoading(false);
    }
  };

  useEffect(() => {
    if (activeProfile?.protocol !== "comfy-ui") {
      comfyCatalogRequestIdRef.current += 1;
      setComfyCatalog(null);
      setComfyModelOverride("");
      return;
    }
    void requestComfyCatalog(activeProfile);
    return () => {
      comfyCatalogRequestIdRef.current += 1;
    };
  }, [activeProfile?.id, activeProfile?.baseUrl, activeProfile?.protocol]);

  useEffect(() => {
    if (activeProfile?.protocol !== "comfy-ui" || !activeComfyWorkflow || !comfyCatalog) return;
    const primaryType = comfyPrimaryModelType(activeComfyWorkflow);
    const primaryRef = comfyPrimaryModelRef(activeComfyWorkflow);
    const choices = primaryType === "unet" ? comfyCatalog.unets : comfyCatalog.checkpoints;
    const original = comfyMappedString(activeComfyWorkflow, primaryRef);
    const nextModel = choices.includes(original) ? original : choices[0] || "";
    setComfyModelOverride(nextModel);
  }, [activeProfile?.protocol, activeComfyWorkflow, comfyCatalog]);

  useEffect(() => {
    if (activeProfile?.protocol !== "comfy-ui" || !activeComfyWorkflow) return;
    const mapping = activeComfyWorkflow.mapping;
    const defaults = {
      steps: comfyMappedNumber(activeComfyWorkflow, mapping.steps) ?? 24,
      cfg: comfyMappedNumber(activeComfyWorkflow, mapping.cfg) ?? 7,
      denoise: comfyMappedNumber(activeComfyWorkflow, mapping.denoise) ?? 0.45
    };
    setComfyStepsTouched(false);
    setComfyCfgTouched(false);
    setSdSteps(defaults.steps);
    setSdCfgScale(defaults.cfg);
    setSdDenoising(defaults.denoise);
    // API JSON 导出常带非负占位种子（如 0 / 42），切工作流默认保持随机（-1），需要复现时手动固定
    setSdSeed(-1);
  }, [activeProfile?.protocol, activeComfyWorkflow]);

  useEffect(() => {
    if (activeProfile?.protocol !== "comfy-ui" || !activeComfyWorkflow) return;
    const fastModel = /lightning|turbo|lcm|schnell/i.test(comfyModelOverride);
    const defaultSteps = comfyMappedNumber(activeComfyWorkflow, activeComfyWorkflow.mapping.steps) ?? 24;
    const defaultCfg = comfyMappedNumber(activeComfyWorkflow, activeComfyWorkflow.mapping.cfg) ?? 7;
    if (!comfyStepsTouched) setSdSteps(fastModel ? 6 : defaultSteps);
    if (!comfyCfgTouched) setSdCfgScale(fastModel ? 2 : defaultCfg);
  }, [activeProfile?.protocol, activeComfyWorkflow, comfyModelOverride, comfyStepsTouched, comfyCfgTouched]);

  const polishProfile = useMemo(() => {
    if (!settings) return null;
    const found = settings.profiles.find((p) => p.id === settings.activePolishProfileId);
    if (found && found.supportsText) return found;
    return (
      settings.profiles.find((p) => p.supportsText) ||
      found ||
      activeProfile ||
      settings.profiles[0] ||
      null
    );
  }, [settings, activeProfile]);

  const imageBusy = !!activeProfile && busyModelIds.includes(activeProfile.id);
  const polishBusy = !!polishProfile && busyModelIds.includes(polishProfile.id);

  const handleQueryBalance = async (targetProfile?: ProviderProfile | null, silent = false) => {
    const prof = targetProfile || activeProfileRef.current;
    if (!prof) return;
    if (prof.protocol !== "sd-web-ui" && prof.protocol !== "comfy-ui" && !maySupportBalance(prof)) {
      setBalances((prev) => ({
        ...prev,
        [prof.id]: {
          supported: false,
          summary: "该平台暂不支持 API 查余额",
          detail: "可点击右侧「官网」查看账户余额",
          checkedAt: new Date().toISOString()
        }
      }));
      return;
    }
    if (prof.protocol !== "sd-web-ui" && prof.protocol !== "comfy-ui" && !prof.apiKey.trim()) {
      if (!silent) showToast("请先填写 API Key 再查询余额", "err");
      return;
    }
    setBusyBalanceIds((prev) => (prev.includes(prof.id) ? prev : [...prev, prof.id]));
    setBalanceErrors((prev) => {
      if (!prev[prof.id]) return prev;
      const next = { ...prev };
      delete next[prof.id];
      return next;
    });
    try {
      const res = await api.queryProviderBalance(prof);
      if (res.supported) {
        setBalances((prev) => ({ ...prev, [prof.id]: res }));
        if (!isLocalEngineProtocol(prof.protocol)) saveCachedBalance(prof.id, res);
      } else {
        // 静默后台刷新若曾确认该渠道支持余额（例如已有缓存余额），不覆写为不支持，避免偶发抖动导致误报
        setBalances((prev) => {
          const existing = prev[prof.id];
          if (silent && existing?.supported) {
            return prev;
          }
          return { ...prev, [prof.id]: res };
        });
      }
      if (!silent) {
        if (res.supported) {
          showToast(
            isLocalEngineProtocol(prof.protocol)
              ? `${prof.name} · ${res.summary}${res.detail ? `（${res.detail}）` : ""}`
              : `${prof.name} 余额：${res.summary}${res.detail ? `（${res.detail}）` : ""}`,
            "ok",
            undefined,
            false
          );
        } else {
          showToast(res.summary || "该渠道暂不支持 API 查余额", "info", undefined, false);
        }
      }
    } catch (e) {
      const msg = String(e);
      // 失败时清除自动查询去重标记，允许切回该渠道或手动刷新时重新尝试
      delete queriedBalanceKeyRef.current[prof.id];
      setBalanceErrors((prev) => ({ ...prev, [prof.id]: msg }));
      if (!silent) showToast(msg, "err", undefined, false);
    } finally {
      setBusyBalanceIds((prev) => prev.filter((id) => id !== prof.id));
    }
  };

  const handleFetchSdResources = async (targetProfile?: ProviderProfile | null, silent = false) => {
    const prof = targetProfile || activeProfileRef.current;
    if (!prof || prof.protocol !== "sd-web-ui" || !prof.baseUrl.trim()) return;
    setSdResourcesLoading(true);
    try {
      const res = await api.fetchSdWebUiResources(prof);
      setSdResources(res);
      if (!silent) {
        showToast(
          `已同步 SD WebUI 资源：LoRA ${res.loras.length} · 采样器 ${res.samplers.length} · VAE ${res.vaes.length}`,
          "ok",
          undefined,
          false
        );
      }
    } catch (e) {
      if (!silent) showToast(String(e), "err", undefined, false);
    } finally {
      setSdResourcesLoading(false);
    }
  };

  useEffect(() => {
    if (!activeProfile || activeProfile.protocol !== "sd-web-ui" || !activeProfile.baseUrl.trim()) {
      return;
    }
    const key = `${activeProfile.id}|${activeProfile.baseUrl}|${activeProfile.apiKey}`;
    if (fetchedSdResKeyRef.current === key) return;
    fetchedSdResKeyRef.current = key;
    handleFetchSdResources(activeProfile, true);
  }, [activeProfile?.id, activeProfile?.protocol, activeProfile?.baseUrl, activeProfile?.apiKey]);

  const handleAddSdLora = (rawName?: string) => {
    const clean = (rawName ?? sdLoraDraft).trim();
    if (!clean) return;
    setSdLoras((prev) => {
      if (prev.some((x) => x.name === clean)) return prev;
      return [...prev, { name: clean, weight: 0.8 }];
    });
    if (rawName === undefined) setSdLoraDraft("");
  };

  // 工作台切换或加载支持查余额的生图 / 润饰渠道时，自动静默拉取一次余额
  useEffect(() => {
    const targets = [activeProfile, polishProfile].filter(
      (p, idx, arr): p is ProviderProfile => !!p && arr.findIndex((x) => x?.id === p.id) === idx
    );
    for (const prof of targets) {
      const sig = `${prof.protocol}|${prof.baseUrl}|${prof.apiKey}`;
      if (prof.protocol === "sd-web-ui" || prof.protocol === "comfy-ui") {
        if (queriedBalanceKeyRef.current[prof.id] !== sig) {
          queriedBalanceKeyRef.current[prof.id] = sig;
          handleQueryBalance(prof, true);
        }
        continue;
      }
      if (!maySupportBalance(prof) || !prof.apiKey.trim()) continue;
      if (queriedBalanceKeyRef.current[prof.id] === sig) continue;
      queriedBalanceKeyRef.current[prof.id] = sig;
      handleQueryBalance(prof, true);
    }
  }, [
    activeProfile?.id,
    activeProfile?.protocol,
    activeProfile?.baseUrl,
    activeProfile?.apiKey,
    polishProfile?.id,
    polishProfile?.protocol,
    polishProfile?.baseUrl,
    polishProfile?.apiKey
  ]);

  const persistSettings = async (next: AppSettings, quiet = false): Promise<boolean> => {
    setSettings(next);
    try {
      await api.saveSettings(next);
      if (!quiet) showToast("设置已保存", "ok");
      return true;
    } catch (e) {
      showToast(`保存失败: ${String(e)}`, "err");
      return false;
    }
  };

  const applyContextPaddingPct = (pct: number, persist = true) => {
    const clamped = Math.max(0, Math.min(60, Math.round(Number.isFinite(pct) ? pct : 0)));
    setContextPaddingPct(clamped);
    if (persist && settings) {
      void persistSettings({ ...settings, contextPaddingPct: clamped }, true);
    }
  };

  const applySelectionMaskSetting = (enabled: boolean, persist = true) => {
    setApplySelectionMask(enabled);
    if (persist && settings) {
      void persistSettings({ ...settings, autoApplySelectionMask: enabled }, true);
    }
  };

  const applyMaskFeatherPx = (px: number, persist = true) => {
    const clamped = Math.max(0, Math.min(64, Math.round(Number.isFinite(px) ? px : 8)));
    setMaskFeatherPx(clamped);
    if (persist && settings) {
      void persistSettings({ ...settings, maskFeatherPx: clamped }, true);
    }
  };

  const handleSelectProfile = async (profileId: string) => {
    if (!settings) return;
    const p = settings.profiles.find((x) => x.id === profileId);
    if (!p || p.id === activeProfile?.id) return;
    const nextModel = pickDefaultImageModel(p);
    setSelectedModel(nextModel);
    setEditingProfileId(p.id);
    await persistSettings({ ...settings, activeProfileId: profileId }, true);
    pushLog("info", `切换生图供应商：${p.name}`, `${nextModel || "未选模型"} · ${hostOf(p.baseUrl)}`);
  };

  const handleSelectPolishProfile = async (profileId: string) => {
    if (!settings) return;
    const p = settings.profiles.find((x) => x.id === profileId);
    if (!p || p.id === polishProfile?.id) return;
    await persistSettings({ ...settings, activePolishProfileId: profileId }, true);
    pushLog("info", `切换润饰供应商：${p.name}`, `${p.polishModel || "未选润饰模型"} · ${hostOf(p.baseUrl)}`);
  };

  const handleSelectModel = async (model: string, targetProfileId?: string) => {
    if (!settings) return;
    const pid = targetProfileId || activeProfile?.id;
    if (!pid) return;
    const targetProf = settings.profiles.find((p) => p.id === pid);
    if (activeProfile && pid === activeProfile.id) {
      setSelectedModel(model);
    }
    const profiles = settings.profiles.map((p) =>
      p.id === pid ? { ...p, defaultModel: model } : p
    );
    await persistSettings({ ...settings, profiles }, true);
    showToast(
      targetProf?.protocol === "comfy-ui" ? `已切换工作流：${model}` : `已选择模型：${model}`,
      "ok"
    );
  };

  const handleSelectPolishModel = async (model: string, targetProfileId?: string) => {
    if (!settings) return;
    const pid = targetProfileId || polishProfile?.id;
    if (!pid) return;
    const profiles = settings.profiles.map((p) =>
      p.id === pid ? { ...p, polishModel: model } : p
    );
    await persistSettings({ ...settings, profiles }, true);
    showToast(`已选择润饰模型：${model}`, "ok");
  };

  const handleRefreshModels = async (targetProfile?: ProviderProfile) => {
    const prof = targetProfile || activeProfile;
    if (!prof || !settings) return;
    setBusyModelIds((prev) => (prev.includes(prof.id) ? prev : [...prev, prof.id]));
    try {
      const res = await api.fetchProviderModels(prof);
      const customModels = uniqueStrings(prof.customModels || []);
      const enabledImageModels = uniqueStrings(prof.enabledImageModels || []);
      const enabledTextModels = uniqueStrings(prof.enabledTextModels || []);
      const customImageModels = customModels.filter(
        (m) => enabledImageModels.includes(m) || !enabledTextModels.includes(m)
      );

      if (res.total === 0) {
        const preservedAll = uniqueStrings([
          ...prof.allModels,
          ...customModels,
          ...enabledImageModels,
          ...enabledTextModels
        ]);
        const preservedImage = uniqueStrings([
          ...prof.imageModels,
          ...enabledImageModels,
          ...customImageModels
        ]);
        const profiles = settings.profiles.map((p) =>
          p.id === prof.id
            ? {
                ...p,
                ...prof,
                imageModels: preservedImage,
                allModels: preservedAll,
                customModels,
                enabledImageModels,
                enabledTextModels
              }
            : p
        );
        await persistSettings({ ...settings, profiles }, true);
        showToast(
          "远端未返回可用模型（已保留现有缓存与手动模型，可直接手动添加）",
          "info",
          undefined,
          false
        );
        return;
      }

      const mergedAll = uniqueStrings([
        ...res.allModels,
        ...customModels,
        ...enabledImageModels,
        ...enabledTextModels
      ]);
      const mergedImage = uniqueStrings([
        ...res.imageModels,
        ...enabledImageModels,
        ...customImageModels
      ]);
      const nextDefault =
        prof.defaultModel && mergedAll.includes(prof.defaultModel)
          ? prof.defaultModel
          : enabledImageModels[0] || mergedImage[0] || mergedAll[0] || prof.defaultModel;
      const profiles = settings.profiles.map((p) =>
        p.id === prof.id
          ? {
              ...p,
              ...prof,
              imageModels: mergedImage,
              allModels: mergedAll,
              customModels,
              enabledImageModels,
              enabledTextModels,
              defaultModel: nextDefault
            }
          : p
      );
      await persistSettings({ ...settings, profiles }, true);
      if (activeProfile && prof.id === activeProfile.id && nextDefault) {
        setSelectedModel(nextDefault);
      }
      if (res.warning) {
        showToast(res.warning, "err", undefined, false);
      } else {
        const needPickHint = enabledImageModels.length === 0 || tab === "suppliers";
        showToast(
          needPickHint
            ? `已拉取 ${res.total} 个模型（点「挑选模型」勾选要用的模型）`
            : `已拉取 ${res.total} 个模型（识别生图 ${res.imageModels.length} 个，已保留手动与启用模型）`,
          "ok",
          undefined,
          false
        );
      }
    } catch (e) {
      showToast(String(e), "err", undefined, false);
    } finally {
      setBusyModelIds((prev) => prev.filter((id) => id !== prof.id));
    }
  };

  const handleAddManualModel = async (
    profileId: string,
    rawModel: string,
    kind: "image" | "chat",
    selectAfter = false
  ) => {
    if (!settings) return;
    const clean = rawModel.trim();
    if (!clean) return;
    const profiles = settings.profiles.map((p) => {
      if (p.id !== profileId) return p;
      const customModels = uniqueStrings([...(p.customModels || []), clean]);
      const allModels = uniqueStrings([...p.allModels, clean]);
      const imageModels =
        kind === "image" ? uniqueStrings([...p.imageModels, clean]) : p.imageModels;
      const enabledImageModels =
        kind === "image"
          ? uniqueStrings([...(p.enabledImageModels || []), clean])
          : uniqueStrings(p.enabledImageModels || []);
      const enabledTextModels =
        kind === "chat"
          ? uniqueStrings([...(p.enabledTextModels || []), clean])
          : uniqueStrings(p.enabledTextModels || []);
      const defaultModel =
        kind === "image" && (selectAfter || !p.defaultModel) ? clean : p.defaultModel;
      const polishModel =
        kind === "chat" && (selectAfter || !p.polishModel) ? clean : p.polishModel;
      return {
        ...p,
        customModels,
        allModels,
        imageModels,
        enabledImageModels,
        enabledTextModels,
        defaultModel,
        polishModel
      };
    });
    if (kind === "image" && activeProfile && profileId === activeProfile.id) {
      const updated = profiles.find((x) => x.id === profileId);
      if (updated && (selectAfter || !selectedModel)) {
        setSelectedModel(updated.defaultModel || clean);
      }
    }
    await persistSettings({ ...settings, profiles }, true);
    showToast(
      `已添加并启用${kind === "image" ? "生图" : "对话"}模型：${clean}`,
      "ok",
      undefined,
      false
    );
  };

  const handleOpenWebsite = async (rawUrl?: string) => {
    const clean = (rawUrl || "").trim();
    if (!clean) return;
    const target = /^https?:\/\//i.test(clean) ? clean : `https://${clean}`;
    try {
      await api.openExternalUrl(target);
    } catch (e) {
      showToast(`打开网址失败: ${String(e)}`, "err");
    }
  };

  const handleCapture = async (mode: "auto" | "selection" | "document") => {
    const maxEdge = settings?.captureMaxEdge;
    const seq = ++captureSeqRef.current;
    captureInFlightRef.current = true;
    captureInFlightSeqRef.current = seq;
    setBusyCapture(true);
    try {
      const res = await api.captureFromPs(
        mode,
        maxEdge,
        mode === "document" ? 0 : contextPaddingPct
      );
      if (seq === captureSeqRef.current) {
        setCapture(res);
        setFitMode(res.isSelection ? "selection" : "canvas");
        showToast(
          `已捕获${res.isSelection ? "选区" : "整图"} ${res.width}×${res.height}`,
          "ok",
          undefined,
          false
        );
      }
    } catch (e) {
      if (seq === captureSeqRef.current) {
        showToast(String(e), "err", undefined, false);
      }
    } finally {
      if (captureInFlightSeqRef.current === seq) {
        captureInFlightRef.current = false;
        setBusyCapture(false);
      }
      if (pendingAutoCaptureRef.current) {
        setAutoCaptureRetryTick((n) => n + 1);
      }
    }
  };

  const addReferenceFile = (file: File) => {
    if (comfyReferenceUploadDisabledRef.current) return;
    if (!file.type.startsWith("image/")) {
      showToast("参考文件必须是图片", "info");
      return;
    }
    if (file.size > 20 * 1024 * 1024) {
      showToast(`参考图「${file.name || "剪贴板图片"}」超过 20 MB，请压缩后再添加`, "err");
      return;
    }
    const reader = new FileReader();
    reader.onload = () => {
      const dataUrl = String(reader.result || "");
      setRefs((prev) => {
        if (prev.length >= 5) {
          showToast("最多支持 5 张参考图，请先移除已有参考图再添加", "info");
          return prev;
        }
        return [
          ...prev,
          {
            id: `ref_${Date.now()}_${Math.random().toString(36).slice(2, 6)}`,
            name: file.name || "reference.png",
            mime: file.type || "image/png",
            base64: dataUrl,
            previewUrl: dataUrl
          }
        ];
      });
    };
    reader.readAsDataURL(file);
  };

  const handleCountChange = (n: number) => {
    setCount(n);
    setSlotSelections((prev) => {
      if (n <= 1) return [];
      const next = prev.slice(0, n);
      while (next.length < n) next.push(null);
      return next;
    });
    if (n <= 1) setMultiModelOpen(false);
  };

  const getEffectiveSlot = (idx: number): { profileId: string; model: string } => {
    const sel = slotSelections[idx];
    if (sel) return sel;
    return { profileId: activeProfile?.id || "", model: selectedModel.trim() };
  };

  const updateSlotSelection = (
    idx: number,
    value: { profileId: string; model: string } | null
  ) => {
    setSlotSelections((prev) => {
      const next = prev.slice(0, count);
      while (next.length < count) next.push(null);
      next[idx] = value;
      return next;
    });
  };

  const handleGenerate = async () => {
    if (!activeProfile) {
      showToast("请先配置一个 AI 供应商", "err");
      setTab("suppliers");
      return;
    }
    if (!prompt.trim()) {
      showToast("请输入提示词", "err");
      return;
    }
    if (activeProfile.protocol === "comfy-ui" && activeComfyWorkflow?.mapping.inputImage && !capture) {
      showToast("当前是图生图工作流，请先捕获 Photoshop 选区或画布；也可以切换到文生图工作流", "err");
      return;
    }
    if (count <= 1) {
      if (activeProfile.protocol === "sd-web-ui") {
        if (!activeProfile.baseUrl.trim()) {
          showToast("SD WebUI 尚未填写接口地址（如 http://127.0.0.1:7860）", "err");
          setEditingProfileId(activeProfile.id);
          setTab("suppliers");
          return;
        }
      } else if (activeProfile.protocol === "comfy-ui") {
        if (!activeProfile.baseUrl.trim()) {
          showToast("ComfyUI 尚未填写接口地址（如 http://127.0.0.1:8188）", "err");
          setEditingProfileId(activeProfile.id);
          setTab("suppliers");
          return;
        }
        if (comfyWorkflows.length === 0) {
          showToast("没有可用的 ComfyUI 工作流，请从内置模板或文件导入", "err");
          setComfyModalOpen(true);
          return;
        }
      } else {
        if (!activeProfile.apiKey.trim()) {
          showToast("生图供应商尚未填写 API Key，请先在「供应商」中填写并保存", "err");
          setEditingProfileId(activeProfile.id);
          setTab("suppliers");
          return;
        }
        const rhWebapp =
          activeProfile.protocol === "running-hub" && !!(activeProfile.authCode || "").trim();
        if (!selectedModel.trim() && !rhWebapp) {
          showToast("请先选择一个生图模型", "err");
          return;
        }
      }
    }

    const effectiveSlots = Array.from({ length: count }, (_, idx) => getEffectiveSlot(idx));
    for (let i = 0; i < effectiveSlots.length; i++) {
      const sel = effectiveSlots[i];
      const prof = settings?.profiles.find((p) => p.id === sel.profileId) || activeProfile;
      if (prof.protocol === "sd-web-ui") {
        if (!prof.baseUrl.trim()) {
          showToast(`第 ${i + 1} 张：SD WebUI「${prof.name}」未填写接口地址`, "err");
          setEditingProfileId(prof.id);
          setTab("suppliers");
          return;
        }
        continue;
      }
      if (prof.protocol === "comfy-ui") {
        if (!prof.baseUrl.trim()) {
          showToast(`第 ${i + 1} 张：ComfyUI「${prof.name}」未填写接口地址`, "err");
          setEditingProfileId(prof.id);
          setTab("suppliers");
          return;
        }
        if (comfyWorkflows.length === 0) {
          showToast(`第 ${i + 1} 张：没有可用的 ComfyUI 工作流`, "err");
          setComfyModalOpen(true);
          return;
        }
        continue;
      }
      if (!prof.apiKey.trim()) {
        showToast(`第 ${i + 1} 张：供应商「${prof.name}」未填写 API Key`, "err");
        setEditingProfileId(prof.id);
        setTab("suppliers");
        return;
      }
      const rhWebapp = prof.protocol === "running-hub" && !!(prof.authCode || "").trim();
      if (!sel.model.trim() && !rhWebapp) {
        showToast(`第 ${i + 1} 张：请选择模型`, "err");
        return;
      }
    }

    const hasSelectionCapture = Boolean(
      capture?.isSelection &&
        (capture.selectionBounds || capture.maskImageId || capture.bounds)
    );
    try {
      const created = await api.submitGeneration({
        profileId: activeProfile.id,
        model: selectedModel.trim(),
        prompt: prompt.trim(),
        aspectRatio,
        size: "auto",
        resolutionTier,
        count,
        captureId: capture?.id ?? null,
        captureBounds: capture?.bounds ?? null,
        captureDocId: capture?.docId ?? null,
        selectionBounds: capture?.selectionBounds ?? null,
        maskImageId: capture?.maskImageId ?? null,
        applyMask:
          applySelectionMask && fitMode === "selection" && hasSelectionCapture,
        maskFeatherPx,
        referenceImages: (comfyReferenceUploadDisabled ? [] : refs).map((r) => ({ name: r.name, mime: r.mime, base64: r.base64 })),
        sourceName: capture?.docTitle || (!comfyReferenceUploadDisabled && refs.length > 0 ? refs[0].name : null),
        slots: count > 1 ? effectiveSlots : undefined,
        autoPlace,
        fitMode,
        lockShape: lockShapeOnEdit,
        denoisingStrength: sdDenoising,
        negativePrompt: sdNegativePrompt.trim(),
        steps: sdSteps,
        cfgScale: sdCfgScale,
        sdLoras,
        sdSampler,
        sdScheduler,
        sdSeed,
        sdClipSkip,
        sdVae,
        sdResizeMode,
        sdHiresFix,
        sdHiresScale,
        sdHiresUpscaler,
        sdHiresDenoising,
        comfyWorkflowId:
          activeProfile.protocol === "comfy-ui"
            ? comfyWorkflows.find((w) => w.name === selectedModel.trim() || w.id === selectedModel.trim())?.id ||
              comfyWorkflows[0]?.id ||
              null
            : null,
        comfyModelOverride:
          activeProfile.protocol === "comfy-ui" ? comfyModelOverride || null : null
      });
      setSelectedOutputTaskId(created.id);
      const trimmedPrompt = prompt.trim();
      setPromptHistory((prev) => [
        {
          id: `ph_local_${Date.now()}`,
          prompt: trimmedPrompt,
          createdAt: new Date().toISOString(),
          model: created.model
        },
        ...prev.filter((x) => x.prompt.trim() !== trimmedPrompt)
      ].slice(0, 50));
      // 同步后端生成的真实历史提示词 ID，确保立即单条删除也能持久化命中
      api.getPromptHistory().then(setPromptHistory).catch(() => {});
      showToast("已提交生成任务", "info", undefined, false);
    } catch (e) {
      showToast(String(e), "err");
    }
  };

  const handleReuseTask = async (t: GenerationTask) => {
    setPrompt(t.prompt);
    if (t.aspectRatio) setAspectRatio(t.aspectRatio);
    if (t.resolutionTier) setResolutionTier(t.resolutionTier);

    const taskSlots = t.slots && t.slots.length > 0 ? t.slots : [];
    const primaryProfileId =
      t.profileId ||
      taskSlots[0]?.profileId ||
      activeProfile?.id ||
      "";
    const firstModel =
      taskSlots[0]?.model ||
      t.results[0]?.model ||
      (t.model.includes(" / ") ? t.model.split(" / ")[0].trim() : t.model);

    if (settings && primaryProfileId && primaryProfileId !== activeProfile?.id) {
      const prof = settings.profiles.find((p) => p.id === primaryProfileId && p.supportsImage);
      if (prof) {
        setEditingProfileId(prof.id);
        await persistSettings({ ...settings, activeProfileId: prof.id }, true);
      }
    }
    if (firstModel) {
      setSelectedModel(firstModel);
    }
    if (taskSlots.length > 1) {
      const nextCount = taskSlots.length <= 2 ? 2 : 4;
      setCount(nextCount);
      setSlotSelections(
        Array.from({ length: nextCount }, (_, idx) => {
          const s = taskSlots[idx];
          if (!s) return null;
          return s.profileId === primaryProfileId && s.model === firstModel
            ? null
            : { profileId: s.profileId, model: s.model };
        })
      );
    } else {
      handleCountChange(t.count && t.count > 1 ? (t.count <= 2 ? 2 : 4) : 1);
    }
    setTab("workspace");
    showToast("已复用提示词与模型配置", "info");
  };

  const handleRetryTask = async (t: GenerationTask) => {
    const taskSlots = t.slots && t.slots.length > 0 ? t.slots : [];
    const profileId = t.profileId || taskSlots[0]?.profileId || activeProfile?.id || "";
    const model =
      taskSlots[0]?.model ||
      t.results[0]?.model ||
      (t.model.includes(" / ") ? t.model.split(" / ")[0].trim() : t.model) ||
      selectedModel.trim();
    const targetProf = settings?.profiles.find((p) => p.id === profileId);
    const allowEmptyModel =
      targetProf?.protocol === "sd-web-ui" || targetProf?.protocol === "comfy-ui";
    if (!profileId || (!model && !allowEmptyModel)) {
      showToast("无法重试：缺少原任务的供应商或模型信息", "err");
      return;
    }
    const hasTaskSelection = Boolean(t.selectionBounds || t.maskImageId);
    const retryComfyWorkflowId =
      targetProf?.protocol === "comfy-ui"
        ? comfyWorkflows.find((w) => w.name === model || w.id === model)?.id ||
          comfyWorkflows[0]?.id ||
          null
        : null;
    try {
      const retried = await api.submitGeneration({
        profileId,
        model,
        prompt: t.prompt,
        aspectRatio: t.aspectRatio || aspectRatio,
        size: "auto",
        resolutionTier: t.resolutionTier || resolutionTier,
        count: t.count || (taskSlots.length > 0 ? taskSlots.length : 1),
        captureId: t.captureId ?? null,
        captureBounds: t.captureBounds ?? null,
        captureDocId: t.captureDocId ?? null,
        selectionBounds: t.selectionBounds ?? null,
        maskImageId: t.maskImageId ?? null,
        applyMask:
          applySelectionMask &&
          (t.fitMode || fitMode) === "selection" &&
          hasTaskSelection,
        maskFeatherPx,
        referenceImages: [],
        sourceName: t.sourceName ?? null,
        slots: taskSlots.length > 1 ? taskSlots : undefined,
        autoPlace: t.autoPlace ?? autoPlace,
        fitMode: t.fitMode || fitMode,
        lockShape: lockShapeOnEdit,
        denoisingStrength: sdDenoising,
        negativePrompt: sdNegativePrompt.trim(),
        steps: sdSteps,
        cfgScale: sdCfgScale,
        sdLoras,
        sdSampler,
        sdScheduler,
        sdSeed,
        sdClipSkip,
        sdVae,
        sdResizeMode,
        sdHiresFix,
        sdHiresScale,
        sdHiresUpscaler,
        sdHiresDenoising,
        comfyWorkflowId: retryComfyWorkflowId,
        // 仅当重试目标与当前工作台工作流一致时透传模型覆盖，避免 SDXL/UNet 跨工作流串用
        comfyModelOverride:
          targetProf?.protocol === "comfy-ui" &&
          retryComfyWorkflowId &&
          retryComfyWorkflowId === activeComfyWorkflow?.id
            ? comfyModelOverride || null
            : null
      });
      setSelectedOutputTaskId(retried.id);
      showToast("已重新提交生成任务", "info", undefined, false);
    } catch (e) {
      showToast(`重试失败: ${String(e)}`, "err");
    }
  };

  const favoriteGroups = useMemo(() => {
    const out: string[] = [DEFAULT_FAV_GROUP];
    const seen = new Set<string>(out);
    for (const g of settings?.favoriteGroups || []) {
      const clean = g.trim();
      if (clean && !seen.has(clean)) {
        seen.add(clean);
        out.push(clean);
      }
    }
    for (const t of tasks) {
      if (t.favorite) {
        const clean = (t.favoriteGroup || "").trim();
        if (clean && !seen.has(clean)) {
          seen.add(clean);
          out.push(clean);
        }
      }
    }
    return out;
  }, [settings?.favoriteGroups, tasks]);

  const favoriteStats = useMemo(() => {
    let total = 0;
    const byGroup: Record<string, number> = {};
    for (const t of tasks) {
      if (t.favorite) {
        total += 1;
        const g = (t.favoriteGroup || "").trim() || DEFAULT_FAV_GROUP;
        byGroup[g] = (byGroup[g] || 0) + 1;
      }
    }
    return { total, byGroup };
  }, [tasks]);

  const filteredHistoryTasks = useMemo(() => {
    const q = historySearch.trim().toLowerCase();
    return tasks.filter((t) => {
      if (historyGroupFilter === "__favorites__") {
        if (!t.favorite) return false;
      } else if (historyGroupFilter !== "__all__") {
        const g = (t.favoriteGroup || "").trim() || DEFAULT_FAV_GROUP;
        if (!t.favorite || g !== historyGroupFilter) return false;
      }
      if (!q) return true;
      return (
        (t.prompt || "").toLowerCase().includes(q) ||
        (t.model || "").toLowerCase().includes(q) ||
        (t.profileName || "").toLowerCase().includes(q) ||
        (t.sourceName || "").toLowerCase().includes(q) ||
        (t.favoriteGroup || "").toLowerCase().includes(q)
      );
    });
  }, [tasks, historyGroupFilter, historySearch]);

  const groupedFavoriteSections = useMemo(() => {
    if (historyGroupFilter !== "__favorites__") return [];
    const map = new Map<string, GenerationTask[]>();
    for (const g of favoriteGroups) {
      map.set(g, []);
    }
    for (const t of filteredHistoryTasks) {
      const g = (t.favoriteGroup || "").trim() || DEFAULT_FAV_GROUP;
      if (!map.has(g)) map.set(g, []);
      map.get(g)!.push(t);
    }
    return Array.from(map.entries())
      .filter(([, list]) => list.length > 0)
      .map(([group, items]) => ({ group, items }));
  }, [historyGroupFilter, favoriteGroups, filteredHistoryTasks]);

  const handleToggleFavorite = async (t: GenerationTask) => {
    const nextFav = !t.favorite;
    const defaultTarget =
      tab === "history" &&
      historyGroupFilter !== "__all__" &&
      historyGroupFilter !== "__favorites__"
        ? historyGroupFilter
        : lastFavGroup || DEFAULT_FAV_GROUP;
    const targetGroup = nextFav ? defaultTarget : null;
    try {
      const updated = await api.setTaskFavorite(t.id, nextFav, targetGroup);
      setTasks((prev) => prev.map((x) => (x.id === updated.id ? updated : x)));
      if (nextFav && updated.favoriteGroup) {
        setLastFavGroup(updated.favoriteGroup);
        setSettings((prev) => {
          if (!prev) return prev;
          const cur = prev.favoriteGroups || [DEFAULT_FAV_GROUP];
          if (cur.includes(updated.favoriteGroup!)) return prev;
          return { ...prev, favoriteGroups: [...cur, updated.favoriteGroup!] };
        });
      }
      showToast(
        nextFav ? `已收藏到「${updated.favoriteGroup || DEFAULT_FAV_GROUP}」` : "已取消收藏",
        nextFav ? "ok" : "info",
        undefined,
        false
      );
    } catch (e) {
      showToast(`收藏操作失败: ${String(e)}`, "err");
    }
  };

  const handleChangeFavoriteGroup = async (t: GenerationTask, group: string) => {
    const clean = group.trim() || DEFAULT_FAV_GROUP;
    try {
      const updated = await api.setTaskFavorite(t.id, true, clean);
      setTasks((prev) => prev.map((x) => (x.id === updated.id ? updated : x)));
      setLastFavGroup(clean);
      setSettings((prev) => {
        if (!prev) return prev;
        const cur = prev.favoriteGroups || [DEFAULT_FAV_GROUP];
        if (cur.includes(clean)) return prev;
        return { ...prev, favoriteGroups: [...cur, clean] };
      });
      showToast(`已移至分组「${clean}」`, "ok", undefined, false);
    } catch (e) {
      showToast(`切换分组失败: ${String(e)}`, "err");
    }
  };

  const handleCreateFavoriteGroup = async () => {
    const name = newGroupDraft.trim();
    if (!name) return;
    try {
      const groups = await api.createFavoriteGroup(name);
      setSettings((prev) => (prev ? { ...prev, favoriteGroups: groups } : prev));
      setLastFavGroup(name);
      setHistoryGroupFilter(name);
      setNewGroupDraft("");
      setCreatingGroup(false);
      showToast(`已新建分组「${name}」`, "ok", undefined, false);
    } catch (e) {
      showToast(`新建分组失败: ${String(e)}`, "err");
    }
  };

  const handleRenameFavoriteGroup = async (oldName: string) => {
    const nextName = renameGroupDraft.trim();
    if (!nextName || nextName === oldName) {
      setRenamingGroup(null);
      return;
    }
    try {
      const groups = await api.renameFavoriteGroup(oldName, nextName);
      setSettings((prev) => (prev ? { ...prev, favoriteGroups: groups } : prev));
      setTasks((prev) =>
        prev.map((t) =>
          t.favorite && t.favoriteGroup === oldName ? { ...t, favoriteGroup: nextName } : t
        )
      );
      if (historyGroupFilter === oldName) setHistoryGroupFilter(nextName);
      if (lastFavGroup === oldName) setLastFavGroup(nextName);
      setRenamingGroup(null);
      setRenameGroupDraft("");
      showToast(`已重命名为「${nextName}」`, "ok", undefined, false);
    } catch (e) {
      showToast(`重命名失败: ${String(e)}`, "err");
    }
  };

  const handleDeleteFavoriteGroup = async (name: string) => {
    try {
      const groups = await api.deleteFavoriteGroup(name);
      setSettings((prev) => (prev ? { ...prev, favoriteGroups: groups } : prev));
      setTasks((prev) =>
        prev.map((t) =>
          t.favorite && t.favoriteGroup === name
            ? { ...t, favoriteGroup: DEFAULT_FAV_GROUP }
            : t
        )
      );
      if (historyGroupFilter === name) setHistoryGroupFilter("__favorites__");
      if (lastFavGroup === name) setLastFavGroup(DEFAULT_FAV_GROUP);
      showToast(`已删除分组「${name}」，组内收藏已移回「${DEFAULT_FAV_GROUP}」`, "info", undefined, false);
    } catch (e) {
      showToast(`删除分组失败: ${String(e)}`, "err");
    }
  };

  const handleExportApiConfig = async () => {
    try {
      const target = await save({
        title: "导出便携 API 配置文件（含 API Key，便于跨电脑迁移）",
        defaultPath: "canvas-bridge-api-config.json",
        filters: [{ name: "JSON 配置文件", extensions: ["json"] }]
      });
      if (!target) return;
      const count = await api.exportApiConfig(String(target));
      showToast(
        `已导出 ${count} 个供应商配置（文件含明文 Key，请妥善保管）`,
        "ok",
        undefined,
        false
      );
    } catch (e) {
      showToast(`导出 API 配置失败: ${String(e)}`, "err", undefined, false);
    }
  };

  const handleImportApiConfig = async () => {
    try {
      const picked = await open({
        multiple: false,
        title: "选择要导入的 API 配置文件（JSON）",
        filters: [{ name: "JSON 配置文件", extensions: ["json"] }]
      });
      if (!picked || Array.isArray(picked)) return;
      const res = await api.importApiConfig(String(picked));
      setSettings(res.settings);
      const nextActive =
        res.settings.profiles.find((p) => p.id === res.settings.activeProfileId) ||
        res.settings.profiles[0];
      if (nextActive) {
        setSelectedModel(pickDefaultImageModel(nextActive));
        setEditingProfileId(nextActive.id);
      }
      showToast(
        `已导入 API 配置（更新 ${res.updatedCount} · 新增 ${res.addedCount}，本机已加密保存）`,
        "ok",
        undefined,
        false
      );
    } catch (e) {
      showToast(`导入 API 配置失败: ${String(e)}`, "err", undefined, false);
    }
  };

  const handleClearPromptHistory = async () => {
    try {
      await api.clearPromptHistory();
      setPromptHistory([]);
      showToast("已清空历史提示词", "info");
    } catch (e) {
      showToast(String(e), "err");
    }
  };

  const handleOpenBackupFolder = async () => {
    try {
      await api.openBackupDir();
    } catch (e) {
      showToast(String(e), "err");
    }
  };

  const handleOpenTaskFolder = async (task: GenerationTask) => {
    try {
      await api.openTaskFolder(task.id);
    } catch (e) {
      showToast(String(e), "err");
    }
  };

  const refreshPluginStatus = async () => {
    try {
      setPluginStatus(await api.getBridgePluginStatus());
    } catch (e) {
      showToast(String(e), "err");
    }
  };

  const handleResetBridge = async () => {
    setResettingBridge(true);
    try {
      const st = await api.resetBridgeConnection();
      setBridge(st);
      showToast("已重置桥接连接，等待 Photoshop 重新连接", "info", undefined, false);
    } catch (e) {
      showToast(`重置桥接失败: ${String(e)}`, "err");
    } finally {
      setResettingBridge(false);
    }
  };

  const handleInstallPlugin = async () => {
    setInstallingPlugin(true);
    try {
      const res = await api.installBridgePlugin();
      setPluginStatus(res);
      showToast(
        "桥接插件已安装，请重启 Photoshop 后打开「增效工具 → Canvas Bridge 桥接器」",
        "ok",
        undefined,
        false
      );
    } catch (e) {
      showToast(`安装桥接插件失败: ${String(e)}`, "err", undefined, false);
    } finally {
      setInstallingPlugin(false);
    }
  };

  const handlePickUxpDir = async () => {
    try {
      const picked = await open({
        directory: true,
        multiple: false,
        title: "选择 Photoshop 根目录，或 Adobe\\UXP 用户数据目录"
      });
      if (!picked || Array.isArray(picked)) return;
      const resolved = await api.resolveUxpDir(String(picked));
      if (settings) {
        await persistSettings({ ...settings, customUxpDir: resolved }, true);
      }
      setInstallingPlugin(true);
      try {
        const res = await api.installBridgePlugin();
        setPluginStatus(res);
        showToast(
          "桥接插件已安装到指定目录，请重启 Photoshop 后打开「增效工具 → Canvas Bridge 桥接器」",
          "ok",
          undefined,
          false
        );
      } finally {
        setInstallingPlugin(false);
      }
    } catch (e) {
      showToast(`手动指定目录失败: ${String(e)}`, "err", undefined, false);
    }
  };

  const handleClearCustomUxpDir = async () => {
    if (!settings) return;
    await persistSettings({ ...settings, customUxpDir: "" }, true);
    await refreshPluginStatus();
    showToast("已清除手动指定的 UXP 目录", "info");
  };

  const handleCheckUpdate = async (overrideSource?: UpdateSource) => {
    const src = overrideSource || (settings?.updateSource as UpdateSource) || "auto";
    setCheckingUpdate(true);
    setUpdateStatusHint("正在检查更新…");
    try {
      const meta = await api.checkUpdate(src);
      const nowIso = new Date().toISOString();
      setSettings((prev) => (prev ? { ...prev, lastUpdateCheckAt: nowIso } : prev));
      if (meta) {
        setAvailableUpdate(meta);
        setUpdateStatusHint(`发现新版本 v${meta.version}`);
        setUpdateModalOpen(true);
      } else {
        setAvailableUpdate(null);
        setUpdateStatusHint(`当前 v${appVersion} 已是最新版本`);
        showToast(`当前 v${appVersion} 已是最新版本`, "ok", undefined, false);
      }
    } catch (e) {
      const msg = String(e);
      setUpdateStatusHint(`检查失败：${msg}`);
      showToast(`检查更新失败：${msg}`, "err", undefined, false);
    } finally {
      setCheckingUpdate(false);
    }
  };

  const handleSkipUpdateVersion = async (version: string) => {
    if (!settings) return;
    await persistSettings({ ...settings, skippedUpdateVersion: version }, true);
    showToast(`已跳过 v${version} 的自动提醒`, "info");
  };

  const handleOpenDataDir = async () => {
    try {
      await api.openDataDir();
    } catch (e) {
      showToast(String(e), "err");
    }
  };

  const handleOpenLogsDir = async () => {
    try {
      await api.openLogsDir();
    } catch (e) {
      showToast(String(e), "err");
    }
  };

  const handleChangeBackupDir = async () => {
    if (!settings) return;
    try {
      const picked = await open({
        directory: true,
        multiple: false,
        title: "选择图片保存目录（原图、生成图与缓存）"
      });
      if (!picked || Array.isArray(picked)) return;
      const dir = String(picked);
      const ok = await persistSettings({ ...settings, backupDir: dir }, true);
      if (ok) {
        pushLog("info", "图片保存目录已切换", dir);
        showToast(`图片保存目录已切换到：${dir}`, "ok");
      }
    } catch (e) {
      showToast(`更改图片保存目录失败: ${String(e)}`, "err");
    }
  };

  const handleChangeDataDir = async () => {
    try {
      const picked = await open({
        directory: true,
        multiple: false,
        title: "选择软件数据目录（保存设置、API Key、历史记录、提示词等）"
      });
      if (!picked || Array.isArray(picked)) return;
      const info = await api.changeDataDir(String(picked));
      setAppDataInfo(info);
      showToast(`软件数据目录已切换到：${info.dataDir}`, "ok", undefined, false);
    } catch (e) {
      showToast(`切换数据目录失败: ${String(e)}`, "err");
    }
  };

  const handlePolish = async () => {
    if (!polishProfile) {
      showToast("请先添加支持 AI 润饰的供应商", "err");
      setTab("suppliers");
      return;
    }
    if (!polishProfile.apiKey.trim()) {
      showToast("润饰供应商尚未填写 API Key，请先在「供应商」中填写并保存", "err");
      setEditingProfileId(polishProfile.id);
      setTab("suppliers");
      return;
    }
    if (!prompt.trim()) {
      showToast("请先输入提示词再润饰", "err");
      return;
    }
    if (!polishProfile.polishModel.trim()) {
      showToast("请先选择 AI 润饰模型", "err");
      return;
    }
    setPolishing(true);
    try {
      const polished = await api.polishPrompt({
        profileId: polishProfile.id,
        prompt: prompt.trim(),
        model: selectedModel.trim(),
        polishModel: polishProfile.polishModel.trim(),
        isEdit: !!(capture || refs.length > 0),
        lockShape: lockShapeOnEdit
      });
      setPrompt(polished);
      showToast("提示词已 AI 润饰", "ok", undefined, false);
      if (polishProfile && maySupportBalance(polishProfile) && polishProfile.apiKey.trim()) {
        handleQueryBalance(polishProfile, true);
      }
    } catch (e) {
      showToast(String(e), "err", undefined, false);
    } finally {
      setPolishing(false);
    }
  };

  const handlePlace = async (
    task: GenerationTask,
    img: GeneratedImage,
    overrideFit?: string,
    preserveAspect = false,
    replaceLastLayer = false
  ) => {
    const targetFit = overrideFit || task.fitMode || fitMode;
    const hasTaskSelection = Boolean(task.selectionBounds || task.maskImageId);
    const targetReplaceId = replaceLastLayer
      ? task.placedLayerId ??
        (lastPlacedLayer &&
        (lastPlacedLayer.docId == null ||
          task.captureDocId == null ||
          lastPlacedLayer.docId === task.captureDocId)
          ? lastPlacedLayer.layerId
          : null)
      : null;
    try {
      const res = await api.placeImageToPs({
        imageId: img.id,
        layerName: `AI · ${img.model || task.model}`,
        fitMode: targetFit,
        bounds: task.captureBounds ?? null,
        taskId: task.id,
        expectedDocId: task.captureDocId ?? null,
        preserveAspect,
        replaceLayerId: targetReplaceId,
        applyMask:
          applySelectionMask && targetFit === "selection" && hasTaskSelection,
        maskFeatherPx,
        maskImageId: task.maskImageId ?? null,
        selectionBounds: task.selectionBounds ?? null
      });
      const newLayerId = typeof res?.layerId === "number" ? res.layerId : null;
      if (newLayerId != null) {
        setLastPlacedLayer({
          docId: task.captureDocId ?? null,
          layerId: newLayerId
        });
      }
      setTasks((prev) =>
        prev.map((t) =>
          t.id === task.id
            ? { ...t, placed: true, placedLayerId: newLayerId ?? t.placedLayerId }
            : t
        )
      );
      showToast(
        targetReplaceId != null ? "已替换上次图层并精准回贴 PS" : "已回贴到 Photoshop 新图层",
        "ok",
        undefined,
        false
      );
    } catch (e) {
      showToast(String(e), "err", undefined, false);
    }
  };

  // Phase 4: 可选「选区变化后自动静默预捕获」（依托 UXP 实时事件推送，停顿 400ms 后零点击捕获）
  useEffect(() => {
    if (
      !settings?.autoCaptureOnSelection ||
      !bridge.connected ||
      !bridge.doc.hasDocument ||
      !bridge.doc.hasSelection ||
      !bridge.doc.selectionBounds ||
      busyCapture
    ) {
      return;
    }
    const b = bridge.doc.selectionBounds;
    const docId = bridge.doc.documentId;
    const sig = `${docId ?? ""}|${b.left},${b.top},${b.right},${b.bottom}|${contextPaddingPct}`;
    if (sig === lastAutoCapSigRef.current) {
      if (captureInFlightRef.current) {
        captureSeqRef.current = captureInFlightSeqRef.current;
      }
      pendingAutoCaptureRef.current = null;
      return;
    }
    if (captureInFlightRef.current) {
      // 捕获进行中选区再次变化：立即作废旧响应，并记录最新选区等待重试
      captureSeqRef.current += 1;
      pendingAutoCaptureRef.current = { sig, docId };
      return;
    }
    const timer = window.setTimeout(async () => {
      if (captureInFlightRef.current || busyCapture) return;
      lastAutoCapSigRef.current = sig;
      pendingAutoCaptureRef.current = null;
      const seq = ++captureSeqRef.current;
      captureInFlightRef.current = true;
      captureInFlightSeqRef.current = seq;
      try {
        const res = await api.captureFromPs(
          "selection",
          settings.captureMaxEdge,
          contextPaddingPct
        );
        if (seq === captureSeqRef.current) {
          setCapture(res);
          setFitMode("selection");
        }
      } catch {
        // 静默预捕获失败不打扰用户
      } finally {
        if (captureInFlightSeqRef.current === seq) {
          captureInFlightRef.current = false;
        }
        if (pendingAutoCaptureRef.current) {
          setAutoCaptureRetryTick((n) => n + 1);
        }
      }
    }, 400);
    return () => window.clearTimeout(timer);
  }, [
    settings?.autoCaptureOnSelection,
    settings?.captureMaxEdge,
    contextPaddingPct,
    busyCapture,
    autoCaptureRetryTick,
    bridge.connected,
    bridge.doc.hasDocument,
    bridge.doc.hasSelection,
    bridge.doc.documentId,
    bridge.doc.selectionBounds?.left,
    bridge.doc.selectionBounds?.top,
    bridge.doc.selectionBounds?.right,
    bridge.doc.selectionBounds?.bottom
  ]);

  // Phase 4: 工作台快捷回贴（Alt+1..4 一键回贴当前任务第 1~4 张生成图）
  useEffect(() => {
    if (tab !== "workspace") return;
    const onKeyDown = (ev: KeyboardEvent) => {
      if (!ev.altKey || ev.ctrlKey || ev.metaKey || ev.shiftKey) return;
      const num = Number(ev.key);
      if (num < 1 || num > 4) return;
      const activeTask = tasks.find((t) => t.id === selectedOutputTaskId) || tasks[0];
      const targetImg = activeTask?.results?.[num - 1];
      if (!activeTask || !targetImg) return;
      ev.preventDefault();
      handlePlace(activeTask, targetImg);
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [tab, tasks, selectedOutputTaskId, fitMode, lastPlacedLayer, applySelectionMask, maskFeatherPx]);

  const handleDeleteTask = async (task: GenerationTask) => {
    try {
      await api.deleteTask(task.id);
      setTasks((prev) => prev.filter((x) => x.id !== task.id));
      showToast("已删除生成记录", "info");
    } catch (e) {
      showToast(String(e), "err");
    }
  };

  const handleToggleDockMode = async () => {
    if (!settings) return;
    const nextMode = nextDockMode(settings.dockMode);
    await persistSettings({ ...settings, dockMode: nextMode }, true);
    showToast(`窗口模式：${dockLabel(nextMode)}`, "info");
  };

  const handleSnap = async () => {
    try {
      await api.snapToPhotoshop();
      showToast("已吸附到 Photoshop 右侧", "ok");
    } catch (e) {
      showToast(String(e), "err");
    }
  };

  const handleToggleLockPosition = async () => {
    if (!settings) return;
    try {
      if (settings.followPsAnchor) {
        const next = await api.unlockPsPosition();
        setSettings(next);
        showToast("已解除 PS 相对位置锁定", "info", undefined, false);
      } else {
        const next = await api.lockPsPosition();
        setSettings(next);
        showToast(
          "已锁定当前位置并按比例跟随 PS（手动拖动可微调位置）",
          "ok",
          undefined,
          false
        );
      }
    } catch (e) {
      showToast(String(e), "err");
    }
  };

  const handleRelockPosition = async () => {
    try {
      const next = await api.lockPsPosition();
      setSettings(next);
      showToast("已更新并锁定当前相对 PS 位置", "ok", undefined, false);
    } catch (e) {
      showToast(String(e), "err");
    }
  };

  const handleSaveProfile = async (savedProfile: ProviderProfile) => {
    if (!settings) return;
    const exists = settings.profiles.some((p) => p.id === savedProfile.id);
    const profiles = exists
      ? settings.profiles.map((p) => (p.id === savedProfile.id ? savedProfile : p))
      : [...settings.profiles, savedProfile];

    let activeProfileId = settings.activeProfileId;
    let activePolishProfileId = settings.activePolishProfileId;

    if (!exists) {
      if (!activeProfileId && savedProfile.supportsImage) {
        activeProfileId = savedProfile.id;
      }
      if (!activePolishProfileId && savedProfile.supportsText) {
        activePolishProfileId = savedProfile.id;
      }
    } else {
      if (activeProfileId === savedProfile.id && !savedProfile.supportsImage) {
        const nextImg = profiles.find((p) => p.supportsImage);
        if (nextImg) activeProfileId = nextImg.id;
      }
      if (activePolishProfileId === savedProfile.id && !savedProfile.supportsText) {
        const nextTxt = profiles.find((p) => p.supportsText);
        if (nextTxt) activePolishProfileId = nextTxt.id;
      }
    }

    setEditingProfileId(savedProfile.id);
    if (activeProfileId === savedProfile.id) {
      setSelectedModel(pickDefaultImageModel(savedProfile));
    }
    await persistSettings(
      { ...settings, profiles, activeProfileId, activePolishProfileId },
      true
    );
    showToast(exists ? `已保存供应商：${savedProfile.name}` : `已添加供应商：${savedProfile.name}`, "ok");
    pushLog(
      "info",
      exists ? `已更新供应商：${savedProfile.name}` : `已添加供应商：${savedProfile.name}`,
      hostOf(savedProfile.baseUrl)
    );
  };

  const handleReorderProfiles = async (nextProfiles: ProviderProfile[]) => {
    if (!settings) return;
    await persistSettings({ ...settings, profiles: nextProfiles }, true);
  };

  const handleDeleteProfile = async (target: ProviderProfile) => {
    if (!settings) return;
    const remaining = settings.profiles.filter((p) => p.id !== target.id);
    const wasActive = settings.activeProfileId === target.id;
    const wasPolish = settings.activePolishProfileId === target.id;
    const nextImage = remaining.find((p) => p.supportsImage) || remaining[0] || null;
    const nextText = remaining.find((p) => p.supportsText) || nextImage;
    const activeProfileId = wasActive ? nextImage?.id || "" : settings.activeProfileId;
    const activePolishProfileId = wasPolish
      ? nextText?.id || ""
      : settings.activePolishProfileId;
    if (editingProfileId === target.id) {
      setEditingProfileId(remaining[0]?.id || "");
    }
    if (wasActive) {
      setSelectedModel(nextImage ? pickDefaultImageModel(nextImage) : "");
    }
    await persistSettings(
      { ...settings, profiles: remaining, activeProfileId, activePolishProfileId },
      true
    );
    showToast(`已删除供应商：${target.name}`, "info");
    pushLog("warn", `删除供应商：${target.name}`);
  };

  const handleSavePreset = async () => {
    if (!prompt.trim() || !presetTitleInput.trim()) return;
    const next: PromptPreset[] = [
      { id: `preset_${Date.now()}`, title: presetTitleInput.trim(), prompt: prompt.trim() },
      ...presets
    ];
    setPresets(next);
    setPresetTitleInput("");
    setSavingPreset(false);
    setPresetsCollapsed(false);
    try {
      localStorage.setItem("cb_presets_collapsed", "0");
    } catch {
      // ignore
    }
    await api.savePresets(next);
    showToast("已保存提示词预设", "ok");
  };

  useEffect(() => {
    if (bridge.connected) {
      clearPsWarmup();
      setShowPluginRepair(false);
    } else if (!prevPsFoundRef.current && bridge.psWindowFound) {
      // 用户在外部刚打开 Photoshop，给 UXP 插件留 15 秒加载窗口期，避免误弹重装提示
      startPsWarmup(15000);
    }
    prevPsFoundRef.current = bridge.psWindowFound;
  }, [bridge.connected, bridge.psWindowFound]);

  useEffect(() => {
    return () => {
      if (psWarmupTimerRef.current) {
        window.clearTimeout(psWarmupTimerRef.current);
      }
    };
  }, []);

  useEffect(() => {
    if (!psMenuOpen) return;
    const onDown = (ev: MouseEvent) => {
      if (!psMenuRef.current?.contains(ev.target as Node)) setPsMenuOpen(false);
    };
    const onKey = (ev: KeyboardEvent) => {
      if (ev.key === "Escape") setPsMenuOpen(false);
    };
    document.addEventListener("mousedown", onDown);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDown);
      document.removeEventListener("keydown", onKey);
    };
  }, [psMenuOpen]);

  const refreshPsInstallations = async (notify = false) => {
    setScanningPs(true);
    try {
      const list = await api.listPhotoshopInstallations();
      setPsInstalls(list);
      api
        .getSettings()
        .then((latest) => {
          setSettings((prev) =>
            prev && prev.preferredPsPath !== latest.preferredPsPath
              ? { ...prev, preferredPsPath: latest.preferredPsPath }
              : prev
          );
        })
        .catch(() => {});
      if (notify) {
        showToast(
          list.length > 0 ? `已检测到 ${list.length} 个 Photoshop 启动项` : "未自动检测到 Photoshop，可手动指定启动路径",
          list.length > 0 ? "ok" : "info"
        );
      }
      return list;
    } catch (e) {
      if (notify) showToast(`扫描 Photoshop 失败：${String(e)}`, "err");
      return psInstalls;
    } finally {
      setScanningPs(false);
    }
  };

  const savePsLauncherPath = async (rawPath: string, addToCustom = false) => {
    if (!settings) return;
    const clean = rawPath.trim().replace(/^["']+|["']+$/g, "").trim();
    const prevCustom = settings.customPsPaths || [];
    const norm = (s: string) => s.replace(/\//g, "\\").toLowerCase();
    const nextCustom =
      addToCustom && clean && !prevCustom.some((x) => norm(x) === norm(clean))
        ? [clean, ...prevCustom]
        : prevCustom;
    await persistSettings(
      {
        ...settings,
        preferredPsPath: clean,
        customPsPaths: nextCustom
      },
      true
    );
    await refreshPsInstallations(false);
  };

  const removeCustomPsPath = async (targetPath: string) => {
    if (!settings) return;
    const norm = (s: string) => s.replace(/\//g, "\\").toLowerCase();
    const nextCustom = (settings.customPsPaths || []).filter(
      (x) => norm(x) !== norm(targetPath)
    );
    const nextPreferred =
      norm(settings.preferredPsPath || "") === norm(targetPath)
        ? ""
        : settings.preferredPsPath || "";
    await persistSettings(
      {
        ...settings,
        preferredPsPath: nextPreferred,
        customPsPaths: nextCustom
      },
      true
    );
    await refreshPsInstallations(false);
    showToast("已移除自定义启动路径", "info");
  };

  const handleLaunchPs = async (
    explicitPath?: string,
    rememberAsDefault = false,
    forceNew = false
  ) => {
    if (launchingPs) return;
    setLaunchingPs(true);
    setPsMenuOpen(false);
    try {
      const res = await api.launchPhotoshop(explicitPath, forceNew);
      if (rememberAsDefault && res.path) {
        await savePsLauncherPath(res.path, false);
      }
      if (res.status === "focused") {
        showToast(`${res.label} 已在运行，已唤起到前台`, "info");
      } else {
        startPsWarmup(25000);
        showToast(`正在启动 ${res.label}，桥接就绪后会自动连接`, "ok");
      }
    } catch (e) {
      showToast(`启动 Photoshop 失败：${String(e)}`, "err");
    } finally {
      setLaunchingPs(false);
    }
  };

  const handlePickCustomPsFile = async (launchAfter = false) => {
    setPsMenuOpen(false);
    try {
      const selected = await open({
        multiple: false,
        directory: false,
        title: "选择 Photoshop 启动程序、快捷方式或脚本",
        filters: [
          {
            name: "Photoshop 启动程序 / 脚本",
            extensions: ["exe", "lnk", "bat", "cmd"]
          }
        ]
      });
      if (!selected || typeof selected !== "string") return;
      await savePsLauncherPath(selected, true);
      setCustomPsDraft("");
      if (launchAfter) {
        await handleLaunchPs(selected, false, false);
      } else {
        showToast("已设为默认 Photoshop 启动路径", "ok");
      }
    } catch (e) {
      showToast(`选择启动文件失败：${String(e)}`, "err");
    }
  };

  const handleQuickLaunchPs = async () => {
    if (launchingPs) return;
    const preferred = (settings?.preferredPsPath || "").trim();
    if (preferred) {
      await handleLaunchPs(preferred, false, false);
      return;
    }
    const list = psInstalls.length > 0 ? psInstalls : await refreshPsInstallations(false);
    if (list.length === 1) {
      await handleLaunchPs(list[0].path, true, false);
    } else if (list.length > 1) {
      setPsMenuOpen((v) => !v);
    } else {
      showToast("未自动检测到 Photoshop，请手动选择启动程序或脚本", "info");
      await handlePickCustomPsFile(true);
    }
  };

  const handleDeletePreset = async (id: string) => {
    const next = presets.filter((p) => p.id !== id);
    setPresets(next);
    await api.savePresets(next);
  };

  const workspaceTasks = useMemo(() => {
    const running = tasks.filter((t) => t.status === "running" || t.status === "pending");
    const others = tasks
      .filter((t) => t.status !== "running" && t.status !== "pending")
      .slice(0, 6);
    return [...running, ...others];
  }, [tasks]);
  const hasSlotOverride = slotSelections.slice(0, count).some((s) => s !== null);

  return (
    <div className="shell">
      {/* Top Status & Smart Dock Bar */}
      <header className="topbar">
        <div className="ps-pill-wrap" ref={psMenuRef}>
          {isWideWorkbench && (
            <div className="topbar-brand" title="CanvasBridge · PS AI 修图工具">
              <span className="topbar-brand-dot" aria-hidden="true" />
              <span className="topbar-brand-name">CanvasBridge</span>
              <span className="topbar-brand-sub">PS AI 修图工具</span>
            </div>
          )}
          {bridge.psWindowFound || bridge.connected ? (
            <button
              type="button"
              className="ps-pill is-clickable"
              title={
                bridge.connected && bridge.doc.hasDocument
                  ? `${bridge.doc.title || "未命名文档"} · ${bridge.doc.width}×${bridge.doc.height}${bridge.doc.hasSelection ? " · 有选区" : ""}（点击切到 Photoshop）`
                  : "Photoshop 正在运行（点击切到 Photoshop 前台）"
              }
              onClick={() => {
                void api.focusPhotoshop();
              }}
            >
              <span className={`dot ${bridge.connected ? "ok" : ""}`} />
              <span className="ps-pill-text">
                {bridge.connected
                  ? bridge.doc.hasDocument
                    ? `PS ${bridge.doc.width}×${bridge.doc.height}${bridge.doc.hasSelection ? " · 选区" : ""}`
                    : "PS 已连接"
                  : "等待桥接"}
              </span>
            </button>
          ) : (
            <div className="ps-launch-pill">
              <button
                type="button"
                className="ps-launch-main"
                disabled={launchingPs}
                title={
                  settings?.preferredPsPath
                    ? `一键启动默认版本：${settings.preferredPsPath}`
                    : psInstalls.length > 1
                      ? `检测到 ${psInstalls.length} 个 Photoshop 版本，点击选择启动`
                      : "一键启动 Photoshop"
                }
                onClick={() => {
                  void handleQuickLaunchPs();
                }}
              >
                <span className="ps-launch-icon" aria-hidden="true">
                  ▶
                </span>
                <span>{launchingPs ? "启动中…" : "启动 PS"}</span>
              </button>
              <button
                type="button"
                className="ps-launch-caret"
                disabled={launchingPs}
                title="选择其他 Photoshop 版本或自定义启动程序"
                aria-label="选择 Photoshop 版本"
                aria-expanded={psMenuOpen}
                onClick={() => setPsMenuOpen((v) => !v)}
              >
                ▾
              </button>
            </div>
          )}

          {psMenuOpen && (
            <div className="ps-launch-menu" role="menu">
              <div className="ps-launch-menu-head">
                <span>选择默认启动版本</span>
                <button
                  type="button"
                  className="ps-launch-refresh"
                  disabled={scanningPs}
                  onClick={() => {
                    void refreshPsInstallations(true);
                  }}
                >
                  {scanningPs ? "扫描中…" : "↻ 重扫"}
                </button>
              </div>
              {psInstalls.length === 0 ? (
                <div className="ps-launch-empty">未自动检测到本机 Photoshop</div>
              ) : (
                <div className="ps-launch-list">
                  {psInstalls.map((item) => {
                    const isDefault =
                      (settings?.preferredPsPath || "").replace(/\//g, "\\").toLowerCase() ===
                      item.path.replace(/\//g, "\\").toLowerCase();
                    return (
                      <button
                        key={item.path}
                        type="button"
                        className={`ps-launch-item ${isDefault ? "is-default" : ""}`}
                        title={`点击选中为默认启动版本：${item.path}`}
                        onClick={() => {
                          setPsMenuOpen(false);
                          void savePsLauncherPath(item.path, false).then(() => {
                            showToast(`已选中 ${item.label}，点「▶ 启动 PS」启动`, "info");
                          });
                        }}
                      >
                        <div className="ps-launch-item-top">
                          <strong>{item.label}</strong>
                          <span className="ps-launch-tags">
                            {isDefault && <span className="ps-ltag is-def">✓ 当前</span>}
                            {item.source === "custom" && <span className="ps-ltag">自定义</span>}
                            {item.isPortable && <span className="ps-ltag">便携</span>}
                          </span>
                        </div>
                        <span className="ps-launch-item-path">{item.path}</span>
                      </button>
                    );
                  })}
                </div>
              )}
              <button
                type="button"
                className="ps-launch-pick"
                onClick={() => {
                  void handlePickCustomPsFile(false);
                }}
              >
                ＋ 自定义启动程序 / 脚本（.exe / .lnk / .bat）…
              </button>
            </div>
          )}
        </div>
        <div className="row gap-4">
          {availableUpdate && (
            <button
              type="button"
              className="btn btn-xs btn-primary"
              title={`发现新版本 v${availableUpdate.version}，点击查看更新内容`}
              onClick={() => setUpdateModalOpen(true)}
            >
              新版本 v{availableUpdate.version}
            </button>
          )}
          <button
            type="button"
            className="btn btn-xs btn-icon-xs"
            title={theme === "dark" ? "切换到浅色主题" : "切换到深色主题"}
            onClick={() => setTheme(theme === "dark" ? "light" : "dark")}
          >
            {theme === "dark" ? "☀" : "☾"}
          </button>
          {settings && (
            <button
              type="button"
              className={`btn btn-xs ${settings.dockMode !== "normal" ? "btn-tint" : ""}`}
              onClick={handleToggleDockMode}
              title="切换置顶模式：仅在 PS 前台置顶 / 全局置顶 / 普通窗口"
            >
              {dockLabel(settings.dockMode)}
            </button>
          )}
          {settings && (
            <button
              type="button"
              className={`btn btn-xs ${settings.followPsAnchor ? "btn-tint" : ""}`}
              onClick={handleToggleLockPosition}
              title={
                settings.followPsAnchor
                  ? "已按当前相对比例锁定跟随 PS 移动/缩放（不挡图层，手动拖动可微调；点击解锁）"
                  : "把窗口放到不遮挡 PS 图层的理想位置后点击，按比例锁定跟随 PS 移动与缩放"
              }
            >
              {settings.followPsAnchor ? "已锁位置" : "锁位置"}
            </button>
          )}
          <button
            type="button"
            className="btn btn-xs"
            onClick={handleSnap}
            title="立即吸附到 Photoshop 窗口右侧"
          >
            贴边PS
          </button>
          <button
            type="button"
            className="btn btn-xs"
            disabled={resettingBridge}
            onClick={handleResetBridge}
            title="清空挂起/排队中的桥接命令，重置文档状态并重新连接 Photoshop"
          >
            {resettingBridge ? "重置中…" : "重置"}
          </button>
        </div>
      </header>

      {/* Main 4-Tab Nav */}
      <nav className="tabs">
        <button
          type="button"
          className={`tab ${tab === "workspace" ? "active" : ""}`}
          onClick={() => navigateTab("workspace")}
        >
          工作台
        </button>
        <button
          type="button"
          className={`tab ${tab === "history" ? "active" : ""}`}
          onClick={() => navigateTab("history")}
        >
          历史{tasks.length > 0 ? ` (${tasks.length})` : ""}
        </button>
        <button
          type="button"
          className={`tab ${tab === "suppliers" ? "active" : ""}`}
          onClick={() => navigateTab("suppliers")}
        >
          供应商
        </button>
        <button
          type="button"
          className={`tab ${tab === "settings" ? "active" : ""}`}
          onClick={() => navigateTab("settings")}
        >
          设置
        </button>
        <button
          type="button"
          className={`tab ${tab === "logs" ? "active" : ""}`}
          onClick={() => navigateTab("logs")}
        >
          <LogTabLabel />
        </button>
        <button
          type="button"
          className={`tab ${tab === "support" ? "active" : ""}`}
          onClick={() => navigateTab("support")}
        >
          支持
        </button>
      </nav>

      {/* Main Scrollable Area */}
      <main
        className={[
          "main",
          tab === "workspace" && isWideWorkbench ? "main-workbench" : "",
          tab === "history" && isWideWorkbench ? "main-history-wb" : "",
          tab === "suppliers" ? "main-suppliers" : "",
          tab === "settings" && isWideWorkbench ? "main-settings-wb" : "",
          tab === "logs" ? "main-logs-wb" : "",
          tab === "support" ? "main-support-wb" : ""
        ]
          .filter(Boolean)
          .join(" ")}
      >
        {tab === "workspace" && (
          <div className={isWideWorkbench ? "wb-split" : "workspace-layout"}>
            <div className={isWideWorkbench ? "wb-input-pane" : "workspace-controls stack gap-8"}>
              {isWideWorkbench && (
                <div className="wb-pane-head">
                  <span className="wb-stage-eyebrow">输入控制</span>
                  <span className="muted-xs">Ctrl + Enter 快速生成</span>
                </div>
              )}
              <div className={isWideWorkbench ? "wb-input-scroll stack gap-8" : "stack gap-8"}>
            {bridge.bindError && (
              <section className="bridge-error-banner">
                <strong>本机桥接端口异常</strong>
                <div>{bridge.bindError}</div>
              </section>
            )}
            {!bridge.connected &&
              pluginStatus?.installed &&
              !pluginStatus?.needsUpdate &&
              psWarmingUp && (
                <section className="ps-warming-banner">
                  <div className="ps-warming-left">
                    <span className="ps-warming-spinner" aria-hidden="true" />
                    <div className="ps-launch-banner-text">
                      <strong>Photoshop 正在启动，等待桥接插件自动连接…</strong>
                      <span>插件已安装（v{pluginStatus.installedVersion}），加载完成后会自动连上</span>
                    </div>
                  </div>
                  <button
                    type="button"
                    className="sup-link-btn"
                    onClick={() => clearPsWarmup()}
                  >
                    手动排查
                  </button>
                </section>
              )}
            {!bridge.connected &&
              !bridge.psWindowFound &&
              !psWarmingUp &&
              pluginStatus?.installed &&
              !pluginStatus?.needsUpdate && (
                <section className="ps-launch-banner">
                  <div className="ps-launch-banner-text">
                    <strong>Photoshop 尚未启动</strong>
                    <span>
                      {settings?.preferredPsPath
                        ? psInstalls.find(
                            (x) =>
                              x.path.replace(/\//g, "\\").toLowerCase() ===
                              (settings.preferredPsPath || "").replace(/\//g, "\\").toLowerCase()
                          )?.label || settings.preferredPsPath
                        : psInstalls.length > 1
                          ? `已检测到 ${psInstalls.length} 个版本，点右侧按钮快速启动`
                          : psInstalls[0]?.label || "点击一键选择并启动 Photoshop"}
                    </span>
                  </div>
                  <button
                    type="button"
                    className="btn btn-xs btn-primary"
                    disabled={launchingPs}
                    onClick={() => {
                      void handleQuickLaunchPs();
                    }}
                  >
                    {launchingPs ? "启动中…" : "▶ 启动 PS"}
                  </button>
                </section>
              )}
            {!bridge.connected &&
              pluginStatus &&
              (!pluginStatus.installed || pluginStatus.needsUpdate) && (
                <section className="bridge-onboard">
                  <div className="bridge-onboard-title">
                    {!pluginStatus.installed
                      ? "首次使用：先安装 Photoshop 桥接插件"
                      : "桥接插件版本需要更新"}
                  </div>
                  <div className="bridge-onboard-desc">
                    {!pluginStatus.installed
                      ? `将内置插件 v${pluginStatus.version} 安装到当前用户目录，不需要管理员权限。`
                      : `当前已安装 v${pluginStatus.installedVersion}，建议更新至 v${pluginStatus.version} 后重启 Photoshop。`}
                  </div>
                  <div className="bridge-onboard-desc">
                    支持边界：Photoshop 2025 (26.0) 及以上且保留 UXP 运行时的版本；自动找不到时可手动选择 PS 根目录或 Adobe\UXP 目录。
                  </div>
                  <div className="row between wrap gap-6">
                    <div className="row gap-4">
                      <button
                        type="button"
                        className="btn btn-xs btn-primary"
                        disabled={installingPlugin}
                        onClick={handleInstallPlugin}
                      >
                        {installingPlugin
                          ? "安装中…"
                          : !pluginStatus.installed
                            ? "一键安装桥接插件"
                            : "立即更新插件"}
                      </button>
                      <button
                        type="button"
                        className="btn btn-xs"
                        disabled={installingPlugin}
                        title="自动探测找不到 Photoshop 时，手动选择 Photoshop 根目录或 Adobe\\UXP 目录"
                        onClick={handlePickUxpDir}
                      >
                        手动选择目录
                      </button>
                    </div>
                  </div>
                </section>
              )}
            {!bridge.connected &&
              !psWarmingUp &&
              bridge.psWindowFound &&
              pluginStatus?.installed &&
              !pluginStatus?.needsUpdate && (
                <section className="ps-wait-card">
                  <div className="row between gap-6">
                    <strong className="ps-wait-title">
                      桥接插件已安装（v{pluginStatus.installedVersion}），等待连接
                    </strong>
                    <button
                      type="button"
                      className="sup-link-btn"
                      onClick={() => setShowPluginRepair((v) => !v)}
                    >
                      {showPluginRepair ? "收起修复 ▴" : "异常排查 ▾"}
                    </button>
                  </div>
                  <div className="ps-wait-desc">
                    如果 Photoshop 已启动完毕仍未自动连上，请在 PS 菜单打开「<strong>增效工具 → Canvas Bridge 桥接器</strong>」面板即可连接。
                  </div>
                  <div className="row gap-4 wrap">
                    <button
                      type="button"
                      className="btn btn-xs btn-tint"
                      disabled={resettingBridge}
                      onClick={handleResetBridge}
                    >
                      {resettingBridge ? "重连中…" : "↻ 重试连接"}
                    </button>
                    <button
                      type="button"
                      className="btn btn-xs"
                      onClick={() => {
                        void api.focusPhotoshop();
                      }}
                    >
                      切到 PS
                    </button>
                  </div>
                  {showPluginRepair && (
                    <div className="ps-repair-box">
                      <span className="muted-xs">
                        仅在更换/重装了 PS 目录或插件面板丢失时才需要重新写入：
                      </span>
                      <div className="row gap-4 wrap">
                        <button
                          type="button"
                          className="btn btn-xs"
                          disabled={installingPlugin}
                          onClick={handleInstallPlugin}
                        >
                          {installingPlugin ? "写入中…" : "重新写入插件"}
                        </button>
                        <button
                          type="button"
                          className="btn btn-xs"
                          disabled={installingPlugin}
                          onClick={handlePickUxpDir}
                        >
                          手动选择目录
                        </button>
                      </div>
                    </div>
                  )}
                </section>
              )}
            {/* 1. 生图与润饰（顶部单行极简双胶囊余额 + 生图 / 润饰选择器） */}
            <section className="card ai-bar-card stack gap-6">
              {(activeProfile || polishProfile) && (() => {
                const sameChannel =
                  !!activeProfile && !!polishProfile && activeProfile.id === polishProfile.id;
                const capsules: Array<{
                  key: string;
                  roleName: string;
                  tone: "img" | "txt";
                  profile: ProviderProfile;
                }> = sameChannel
                  ? [{ key: activeProfile.id, roleName: "生图 / 润饰", tone: "img", profile: activeProfile }]
                  : [
                      ...(activeProfile
                        ? [{ key: `img-${activeProfile.id}`, roleName: "生图", tone: "img" as const, profile: activeProfile }]
                        : []),
                      ...(polishProfile
                        ? [{ key: `txt-${polishProfile.id}`, roleName: "润饰", tone: "txt" as const, profile: polishProfile }]
                        : [])
                    ];

                return (
                  <div className={`balance-capsules ${capsules.length > 1 ? "dual" : "single"}`}>
                    {capsules.map(({ key, roleName, tone, profile: prof }) => {
                      const canQuery = maySupportBalance(prof);
                      const hasKeyOrLocal =
                        prof.protocol === "sd-web-ui" ||
                        prof.protocol === "comfy-ui" ||
                        prof.apiKey.trim() !== "";
                      const busy = busyBalanceIds.includes(prof.id);
                      const bal = balances[prof.id];
                      const err = balanceErrors[prof.id];
                      const webUrl = (prof.websiteUrl || "").trim();
                      const isSupportedResult = canQuery && (!bal || bal.supported);
                      // 本地引擎（ComfyUI / SD WebUI）的「余额」实际是显存 / 队列状态，文案与配色单独处理
                      const isLocal = isLocalEngineProtocol(prof.protocol);
                      const vramRatio = isLocal && bal?.supported ? localVramRatio(bal.summary) : null;
                      const vramLevel = vramRatio == null ? "" : vramRatio >= 0.9 ? "is-hot" : vramRatio >= 0.75 ? "is-warn" : "";
                      const tooltipLines = [`${roleName} · ${prof.name}`];
                      if (busy) tooltipLines.push(isLocal ? "正在读取显存与队列状态…" : "正在查询余额…");
                      else if (!canQuery || (bal && !bal.supported))
                        tooltipLines.push(
                          !canQuery
                            ? "该平台暂不支持 API 自动查余额"
                            : "上次探测未返回余额接口，可点右侧 ↻ 重试"
                        );
                      else if (!hasKeyOrLocal) tooltipLines.push("填写 API Key 后可查询余额");
                      else if (err) {
                        // 本地引擎的显存是实时值，探测失败时不沿用旧值，直接提示未连接
                        if (bal?.supported && !isLocal) tooltipLines.push(`上次余额：${bal.summary}`);
                        tooltipLines.push(`本次读取失败：${err}`);
                        tooltipLines.push("点击右侧 ↻ 重试");
                      } else if (bal) {
                        tooltipLines.push(isLocal ? bal.summary : `余额：${bal.summary}`);
                        if (bal.detail) tooltipLines.push(bal.detail);
                      } else tooltipLines.push(isLocal ? "点击右侧 ↻ 读取显存与队列状态" : "点击右侧 ↻ 查询余额");

                      return (
                        <div
                          key={key}
                          className={`balance-pill tone-${tone}${isLocal ? " is-local" : ""}`}
                          title={tooltipLines.join("\n")}
                        >
                          <ProviderIcon profile={prof} size={14} />
                          <span className="balance-pill-text">
                            {busy ? (
                              <span className="balance-muted">查询中…</span>
                            ) : !canQuery ? (
                              <span className="balance-muted">—</span>
                            ) : !hasKeyOrLocal ? (
                              <span className="balance-muted">未填 Key</span>
                            ) : err && bal?.supported && !isLocal ? (
                              <span className="balance-value">{bal.summary}</span>
                            ) : err ? (
                              <span className="balance-err">{isLocal ? "未连接" : "查询失败"}</span>
                            ) : bal && !bal.supported ? (
                              <span className="balance-muted">—</span>
                            ) : bal ? (
                              <span className={`balance-value ${vramLevel}`}>{bal.summary}</span>
                            ) : (
                              <span className="balance-muted">—</span>
                            )}
                          </span>
                          {vramRatio != null && (
                            <span
                              className={`balance-vram-fill ${vramLevel}`}
                              style={{ width: `${Math.round(vramRatio * 100)}%` }}
                              aria-hidden="true"
                            />
                          )}
                          <span className="balance-pill-ops">
                            {webUrl && (
                              <button
                                type="button"
                                className="balance-mini-btn is-link"
                                title={
                                  isLocal
                                    ? `打开 ${localEngineLabel(prof.protocol)} 网页界面：${webUrl}`
                                    : `前往 ${prof.name} 官网 / 充值：${webUrl}`
                                }
                                onClick={() => handleOpenWebsite(webUrl)}
                              >
                                {isSupportedResult ? "↗" : "官网↗"}
                              </button>
                            )}
                            {canQuery && (
                              <button
                                type="button"
                                className="balance-mini-btn"
                                disabled={busy || !hasKeyOrLocal}
                                title={
                                  !hasKeyOrLocal
                                    ? `请先填写 ${prof.name} 的 API Key`
                                    : isLocal
                                      ? `刷新 ${prof.name} 显存与队列状态`
                                      : `刷新 ${prof.name} 余额`
                                }
                                onClick={() => handleQueryBalance(prof, false)}
                              >
                                {busy ? "…" : "↻"}
                              </button>
                            )}
                          </span>
                        </div>
                      );
                    })}
                  </div>
                );
              })()}
              <div className="ai-bar-row">
                <span className="bar-label">生图</span>
                <ProviderSelect
                  profiles={imageProfiles}
                  activeId={activeProfile?.id || ""}
                  onSelect={handleSelectProfile}
                  onManage={() => setTab("suppliers")}
                />
                {activeProfile?.protocol === "comfy-ui" ? (
                  <>
                    <select
                      className="comfy-select ai-bar-workflow"
                      value={activeComfyWorkflow?.id || ""}
                      disabled={!comfyWorkflows.length}
                      title={
                        activeComfyWorkflow
                          ? `当前工作流：${activeComfyWorkflow.name}${activeComfyWorkflow.description ? `\n${activeComfyWorkflow.description}` : ""}`
                          : "暂无工作流，请在下方「管理工作流」中导入"
                      }
                      onChange={(event) => {
                        const next = comfyWorkflows.find((item) => item.id === event.target.value);
                        if (next) handleSelectModel(next.name, activeProfile.id);
                      }}
                    >
                      {!comfyWorkflows.length && <option value="">暂无工作流</option>}
                      {comfyWorkflows.map((item) => (
                        <option key={item.id} value={item.id} title={item.name}>
                          {item.name}
                        </option>
                      ))}
                    </select>
                    <button
                      type="button"
                      className="btn btn-sm btn-icon"
                      title="重新读取本机 ComfyUI 已安装的模型"
                      disabled={comfyCatalogLoading}
                      onClick={() => void requestComfyCatalog(activeProfile)}
                    >
                      {comfyCatalogLoading ? "…" : "↻"}
                    </button>
                  </>
                ) : (
                  <>
                    <ModelPicker
                      selectedModel={selectedModel}
                      enabledModels={activeProfile?.enabledImageModels}
                      customModels={activeProfile?.customModels}
                      imageModels={activeProfile?.imageModels || []}
                      allModels={activeProfile?.allModels || []}
                      loading={imageBusy}
                      placeholder={activeProfile?.protocol === "sd-web-ui" ? "WebUI 当前模型" : undefined}
                      onSelect={(m) => handleSelectModel(m, activeProfile?.id)}
                      onManualAdd={(m) =>
                        activeProfile && handleAddManualModel(activeProfile.id, m, "image", true)
                      }
                      onRefresh={() => handleRefreshModels()}
                    />
                    <button
                      type="button"
                      className="btn btn-sm btn-icon"
                      title="刷新生图供应商模型列表"
                      disabled={imageBusy || !activeProfile}
                      onClick={() => handleRefreshModels()}
                    >
                      {imageBusy ? "…" : "↻"}
                    </button>
                  </>
                )}
              </div>
              <div className="ai-bar-row polish-bar">
                <span className="bar-label">润饰</span>
                <ProviderSelect
                  profiles={textProfiles}
                  activeId={polishProfile?.id || ""}
                  onSelect={handleSelectPolishProfile}
                  onManage={() => setTab("suppliers")}
                />
                <ModelPicker
                  kind="chat"
                  selectedModel={polishProfile?.polishModel || ""}
                  enabledModels={polishProfile?.enabledTextModels}
                  customModels={polishProfile?.customModels}
                  imageModels={[]}
                  allModels={polishProfile?.allModels || []}
                  loading={polishBusy}
                  placeholder="选择润饰模型"
                  onSelect={(m) => handleSelectPolishModel(m, polishProfile?.id)}
                  onManualAdd={(m) =>
                    polishProfile && handleAddManualModel(polishProfile.id, m, "chat", true)
                  }
                  onRefresh={() => handleRefreshModels(polishProfile || undefined)}
                />
                <button
                  type="button"
                  className="btn btn-sm btn-icon"
                  title="刷新润饰供应商的模型列表"
                  disabled={polishBusy || !polishProfile}
                  onClick={() => handleRefreshModels(polishProfile || undefined)}
                >
                  {polishBusy ? "…" : "↻"}
                </button>
              </div>
            </section>

            {/* 2. PS Capture & Reference Images */}
            <section
              className="card"
              onDragOver={(event) => {
                if (!comfyReferenceUploadDisabled && Array.from(event.dataTransfer.types).includes("Files")) {
                  event.preventDefault();
                }
              }}
              onDrop={(event) => {
                if (comfyReferenceUploadDisabled || !event.dataTransfer.files.length) return;
                event.preventDefault();
                for (const file of Array.from(event.dataTransfer.files)) addReferenceFile(file);
              }}
            >
              <div className="row between mb-6">
                <span
                  className="label"
                  title={
                    isComfyReferenceWorkflow
                      ? "图1 = Photoshop 选区 / 画布，作为主图输入；参考图为图2、图3…，可在提示词中直接用「图1」「图2」指代"
                      : comfyNeedsCapture
                        ? "当前是图生图 / 指令修图工作流，需要先捕获 Photoshop 选区或画布作为输入图"
                        : capture
                          ? undefined
                          : "可选：不捕获则按文生图生成；捕获选区后按选区坐标精准回贴"
                  }
                >
                  {isComfyReferenceWorkflow ? "图1 · PS 主图" : "画布输入"}
                  {capture
                    ? ` (${capture.isSelection ? "选区" : "整图"} ${capture.width}×${capture.height})`
                    : isComfyReferenceWorkflow || comfyNeedsCapture
                      ? ""
                      : "（可选）"}
                </span>
                <div className="row gap-4">
                  <input
                    ref={fileInputRef}
                    type="file"
                    accept="image/*"
                    multiple
                    hidden
                    disabled={comfyReferenceUploadDisabled}
                    onChange={(e) => {
                      for (const f of Array.from(e.target.files || [])) addReferenceFile(f);
                      e.target.value = "";
                    }}
                  />
                  <button
                    type="button"
                    className="btn btn-xs"
                    disabled={comfyReferenceUploadDisabled}
                    onClick={() => fileInputRef.current?.click()}
                    title={
                      comfyReferenceUploadDisabled
                        ? "当前 ComfyUI 工作流未绑定参考图节点，不支持参考图"
                        : isComfyReferenceWorkflow
                          ? "添加参考图（最多 5 张），依次为图2、图3…；提示词里可直接写「图2」。也支持 Ctrl+V 粘贴或拖入"
                          : "添加本地参考图（最多 5 张），或直接按 Ctrl+V 粘贴剪贴板图片"
                    }
                  >
                    ＋ {isComfyReferenceWorkflow ? "图2+ 参考图" : "参考图"}
                  </button>
                  <button
                    type="button"
                    className="btn btn-xs btn-sky"
                    disabled={busyCapture}
                    onClick={() => handleCapture("selection")}
                  >
                    捕获选区
                  </button>
                  <button
                    type="button"
                    className="btn btn-xs"
                    disabled={busyCapture}
                    onClick={() => handleCapture("document")}
                  >
                    捕获整图
                  </button>
                  {capture && (
                    <button
                      type="button"
                      className="btn btn-xs btn-ghost"
                      onClick={() => setCapture(null)}
                    >
                      清除
                    </button>
                  )}
                </div>
              </div>

              {capture ? (
                <div className="capture-preview-box">
                  <img src={capture.previewDataUrl} alt="Captured from PS" />
                  <span className="capture-badge">
                    {capture.isSelection
                      ? `选区${(capture.contextPaddingPct ?? 0) > 0 ? ` +${capture.contextPaddingPct}% 扩边` : ""}`
                      : "整图"}{" "}
                    · {capture.bounds.width}×{capture.bounds.height}
                    {capture.isSelection && capture.maskImageId ? " · 含蒙版" : ""}
                  </span>
                </div>
              ) : (
                <button
                  type="button"
                  className="capture-empty"
                  disabled={busyCapture}
                  onClick={() => handleCapture("auto")}
                >
                  <strong>{busyCapture ? "正在从 Photoshop 捕获..." : "点击一键捕获 PS 当前选区 / 整图"}</strong>
                  <span>
                    {isComfyReferenceWorkflow
                      ? "图1 = PS 选区；参考图为图2、图3…，提示词里可直接写「让图1人物穿上图2的外套」"
                      : comfyNeedsCapture
                        ? "当前图生图工作流需要先捕获选区或画布作为输入图"
                        : "有选区时自动按选区坐标抓取并支持精准回贴"}
                  </span>
                </button>
              )}

              {/* Reference thumbnails */}
              {!comfyReferenceUploadDisabled && refs.length > 0 && (
                <div className="ref-strip">
                  {refs.map((r, index) => (
                    <div key={r.id} className="ref-thumb">
                      <img src={r.previewUrl} alt={r.name} />
                      {isComfyReferenceWorkflow && (
                        <span className="ref-role-badge">图{index + 2}</span>
                      )}
                      <button
                        type="button"
                        className="ref-del"
                        onClick={() => setRefs((prev) => prev.filter((x) => x.id !== r.id))}
                      >
                        ×
                      </button>
                    </div>
                  ))}
                </div>
              )}
            </section>

            {/* 3. Prompt + Parameters + Generate */}
            <section className="card">
              <div className="row between mb-6">
                <span className="label">提示词</span>
                <div className="row gap-4">
                  {presets.length > 0 && (
                    <button
                      type="button"
                      className="link-btn"
                      title={presetsCollapsed ? "展开提示词预设" : "收起提示词预设"}
                      onClick={() => {
                        setPresetsCollapsed((prev) => {
                          const next = !prev;
                          try {
                            localStorage.setItem("cb_presets_collapsed", next ? "1" : "0");
                          } catch {
                            // ignore
                          }
                          return next;
                        });
                      }}
                    >
                      预设 ({presets.length}) {presetsCollapsed ? "▸" : "▾"}
                    </button>
                  )}
                  <button
                    type="button"
                    className="link-btn"
                    onClick={() => setSavingPreset((v) => !v)}
                  >
                    + 存预设
                  </button>
                  {presets.length < 8 && (
                    <button
                      type="button"
                      className="link-btn"
                      title="补回内置的 8 个常用局部修图预设（不会覆盖你自定义保存的预设）"
                      onClick={async () => {
                        try {
                          const merged = await api.resetDefaultPresets();
                          setPresets(merged);
                          showToast("已补全内置修图预设", "ok", undefined, false);
                        } catch (e) {
                          showToast(`恢复预设失败: ${String(e)}`, "err");
                        }
                      }}
                    >
                      恢复内置
                    </button>
                  )}
                  <button
                    type="button"
                    className="link-btn"
                    title="查看并使用历史提示词"
                    onClick={() => setShowPromptHistory((v) => !v)}
                  >
                    历史提示词{promptHistory.length > 0 ? ` (${promptHistory.length})` : ""}
                  </button>
                  {prompt && (
                    <button
                      type="button"
                      className="link-btn"
                      onClick={() => setConfirmClearPromptOpen(true)}
                    >
                      清空
                    </button>
                  )}
                </div>
              </div>

              {savingPreset && (
                <div className="row gap-6 mb-6">
                  <input
                    className="input"
                    type="text"
                    value={presetTitleInput}
                    onChange={(e) => setPresetTitleInput(e.target.value)}
                    placeholder="输入预设名称..."
                  />
                  <button type="button" className="btn btn-sm btn-primary" onClick={handleSavePreset}>
                    保存
                  </button>
                </div>
              )}

              {showPromptHistory && (
                <div className="prompt-history-box">
                  <div className="prompt-history-head">
                    <span>历史提示词 · {promptHistory.length}</span>
                    {promptHistory.length > 0 && (
                      <button
                        type="button"
                        className="link-btn"
                        onClick={() => setConfirmClearPromptHistoryOpen(true)}
                      >
                        清空历史
                      </button>
                    )}
                  </div>
                  {promptHistory.length === 0 ? (
                    <div className="prompt-history-empty">
                      开始生成后，用过的提示词会自动记录到这里。
                    </div>
                  ) : (
                    <div className="prompt-history-list">
                      {promptHistory.map((h) => (
                        <div key={h.id} className="prompt-history-row">
                          <button
                            type="button"
                            className="prompt-history-item"
                            title={h.prompt}
                            onClick={() => {
                              setPrompt(h.prompt);
                              setShowPromptHistory(false);
                            }}
                          >
                            <span className="prompt-history-text">{h.prompt}</span>
                            <span className="prompt-history-meta">
                              <span>{formatPromptHistoryTime(h.createdAt)}</span>
                              {h.model && <span>· {h.model}</span>}
                            </span>
                          </button>
                          <button
                            type="button"
                            className="prompt-history-del"
                            title="删除这条历史提示词"
                            onClick={async (e) => {
                              e.stopPropagation();
                              try {
                                await api.deletePromptHistoryItem(h.id);
                                setPromptHistory((prev) => prev.filter((x) => x.id !== h.id));
                                showToast("已删除该条历史提示词", "info", undefined, false);
                              } catch (err) {
                                showToast(`删除失败: ${String(err)}`, "err");
                              }
                            }}
                          >
                            ×
                          </button>
                        </div>
                      ))}
                    </div>
                  )}
                </div>
              )}

              {presets.length > 0 && !presetsCollapsed && (
                <div className="preset-bar">
                  {presets.map((p) => (
                    <span key={p.id} className="preset-pill">
                      <button
                        type="button"
                        className="preset-apply"
                        onClick={() => setPrompt(p.prompt)}
                        title={p.prompt}
                      >
                        {p.title}
                      </button>
                      <button
                        type="button"
                        className="preset-x"
                        onClick={() => handleDeletePreset(p.id)}
                      >
                        ×
                      </button>
                    </span>
                  ))}
                </div>
              )}

              <div className="prompt-wrap">
                <textarea
                  className="textarea prompt-textarea"
                  rows={4}
                  value={prompt}
                  onChange={(e) => setPrompt(e.target.value)}
                  placeholder="描述你想生成或修改的画面（Ctrl + Enter 立即开始生成）..."
                  onKeyDown={(e) => {
                    if ((e.ctrlKey || e.metaKey) && e.key === "Enter") {
                      e.preventDefault();
                      handleGenerate();
                    }
                  }}
                />
                <button
                  type="button"
                  className="polish-btn"
                  disabled={polishing || !prompt.trim()}
                  title="用指定的润饰模型把提示词润饰得更完整（不改原意）"
                  onClick={handlePolish}
                >
                  {polishing ? "润饰中…" : "✦ AI 润饰"}
                </button>
              </div>

              {/* Compact Parameter Grid */}
              <div className="param-grid">
                <label className="param-cell">
                  <span>画面比例</span>
                  <div className="mini-pills">
                    {ASPECT_OPTIONS.map((a) => (
                      <button
                        key={a}
                        type="button"
                        className={`mini-pill ${aspectRatio === a ? "active" : ""}`}
                        onClick={() => setAspectRatio(a)}
                      >
                        {a}
                      </button>
                    ))}
                  </div>
                </label>

                <div className="row gap-8">
                  <div className="param-cell flex-1">
                    <span>清晰度</span>
                    <div className="segmented compact">
                      {TIER_OPTIONS.map((t) => (
                        <button
                          key={t}
                          type="button"
                          className={`seg-btn ${resolutionTier === t ? "active" : ""}`}
                          onClick={() => setResolutionTier(t)}
                        >
                          {t}
                        </button>
                      ))}
                    </div>
                  </div>
                  <div className="param-cell">
                    <span>张数</span>
                    <div className="row gap-4">
                      <div className="segmented compact" style={{ width: 96 }}>
                        {[1, 2, 4].map((n) => (
                          <button
                            key={n}
                            type="button"
                            className={`seg-btn ${count === n ? "active" : ""}`}
                            onClick={() => handleCountChange(n)}
                          >
                            {n}
                          </button>
                        ))}
                      </div>
                      {count > 1 && (
                        <button
                          type="button"
                          className={`btn btn-xs multi-model-btn ${hasSlotOverride ? "btn-tint" : ""}`}
                          title="为每一张单独指定供应商与模型"
                          onClick={() => setMultiModelOpen(true)}
                        >
                          多模型{hasSlotOverride ? " ✓" : ""}
                        </button>
                      )}
                    </div>
                  </div>
                </div>

                {activeProfile?.protocol === "comfy-ui" && (() => {
                  const wf = activeComfyWorkflow;
                  const mapping = wf?.mapping;
                  const isImg2Img = !!mapping?.inputImage;
                  const isContextEdit = isImg2Img && !mapping?.denoise;
                  const primaryType = comfyPrimaryModelType(wf);
                  const primaryRef = comfyPrimaryModelRef(wf);
                  const modelChoices = primaryType === "unet" ? comfyCatalog?.unets || [] : comfyCatalog?.checkpoints || [];
                  const missing: string[] = [];
                  const loaders = mapping?.modelLoaders?.length ? mapping.modelLoaders : [
                    ...(mapping?.checkpoint ? [{ nodeId: mapping.checkpoint.nodeId, field: mapping.checkpoint.field, modelType: "checkpoint" as const, modelName: comfyMappedString(wf, mapping.checkpoint) }] : []),
                    ...(mapping?.unet ? [{ nodeId: mapping.unet.nodeId, field: mapping.unet.field, modelType: "unet" as const, modelName: comfyMappedString(wf, mapping.unet) }] : []),
                    ...(mapping?.vae ? [{ nodeId: mapping.vae.nodeId, field: mapping.vae.field, modelType: "vae" as const, modelName: comfyMappedString(wf, mapping.vae) }] : []),
                    ...(mapping?.clip1 ? [{ nodeId: mapping.clip1.nodeId, field: mapping.clip1.field, modelType: "clip" as const, modelName: comfyMappedString(wf, mapping.clip1) }] : []),
                    ...(mapping?.clip2 ? [{ nodeId: mapping.clip2.nodeId, field: mapping.clip2.field, modelType: "clip" as const, modelName: comfyMappedString(wf, mapping.clip2) }] : [])
                  ];
                  // 仅在模型目录已读取时才判断缺失，避免加载中误报
                  if (comfyCatalog) for (const loader of loaders) {
                    const isPrimary = loader.nodeId === primaryRef?.nodeId && loader.field === primaryRef?.field;
                    const name = isPrimary ? comfyModelOverride : loader.modelName;
                    const choices = loader.modelType === "checkpoint" ? comfyCatalog.checkpoints : loader.modelType === "unet" ? comfyCatalog.unets : loader.modelType === "vae" ? comfyCatalog.vaes : comfyCatalog.clips;
                    if ((name && !choices.includes(name)) || (isPrimary && !name)) {
                      const label = loader.modelType === "unet" ? "UNet" : loader.modelType === "vae" ? "VAE" : loader.modelType === "clip" ? "CLIP" : "Checkpoint";
                      missing.push(`${label}${name ? ` · ${name}` : " 未选择"}`);
                    }
                  }
                  const lightning = /lightning|turbo|lcm|schnell/i.test(comfyModelOverride);
                  const canApplyFast = lightning && (sdSteps !== 6 || sdCfgScale !== 2);
                  const txt2imgTarget = isImg2Img
                    ? null
                    : comfyWorkflows.find((item) => !!item.mapping.inputImage);
                  const modelKindLabel = primaryType === "unet" ? "UNet" : "Checkpoint";
                  // 只保留一条最需要用户注意的状态，避免提示堆叠
                  let status: { tone: "warn" | "muted"; text: string; title?: string } | null = null;
                  if (!wf) {
                    status = { tone: "muted", text: "正在初始化内置模板…" };
                  } else if (comfyCatalogLoading && !comfyCatalog) {
                    status = { tone: "muted", text: "正在读取 ComfyUI 模型目录…" };
                  } else if (comfyCatalog && !modelChoices.length) {
                    status = { tone: "warn", text: `本机没有可用的 ${modelKindLabel}，请确认 ComfyUI 已启动并安装模型` };
                  } else if (!comfyCatalog) {
                    status = { tone: "warn", text: "未能读取 ComfyUI 模型目录，请确认服务已启动后点上方 ↻ 重试" };
                  } else if (missing.length > 0) {
                    status = { tone: "warn", text: `缺少：${missing.join("、")}`, title: "请安装这些模型文件，或在「管理工作流」里改绑本机已有的模型" };
                  } else if (isImg2Img && !capture) {
                    status = { tone: "warn", text: `先捕获 PS 选区或画布，再运行这套${isContextEdit ? "指令修图" : "图生图"}工作流` };
                  }
                  const showParams = !!wf && !!(mapping?.denoise || mapping?.steps || mapping?.cfg || mapping?.seed || mapping?.negativePrompt);
                  return (
                    <div className="comfy-params-box">
                      <div className="comfy-params-head">
                        <span className="comfy-params-title">
                          {wf && (
                            <span
                              className={`comfy-type-pill ${isImg2Img ? "is-edit" : "is-create"}`}
                              title={
                                isContextEdit
                                  ? "指令修图：直接用中文描述要改的内容，主体与构图会自动保留"
                                  : isImg2Img
                                    ? "图生图：以 PS 选区 / 画布为底图，按重绘幅度重新绘制"
                                    : "文生图：仅凭提示词生成新图"
                              }
                            >
                              {isContextEdit ? "指令修图" : isImg2Img ? "图生图" : "文生图"}
                            </span>
                          )}
                          {primaryType && <span className="comfy-model-label">{modelKindLabel}</span>}
                        </span>
                        <button type="button" className="btn btn-xs btn-ghost" onClick={() => setComfyModalOpen(true)}>
                          管理工作流
                        </button>
                      </div>
                      {!wf ? (
                        <div className={`comfy-status-line is-${status?.tone || "muted"}`}>{status?.text}</div>
                      ) : (
                        <>
                          {primaryType && (
                            <select
                              className="comfy-select"
                              value={comfyModelOverride}
                              title={comfyModelOverride ? `${modelKindLabel}：${comfyModelOverride}` : "未选择模型"}
                              disabled={!modelChoices.length || comfyCatalogLoading}
                              onChange={(event) => setComfyModelOverride(event.target.value)}
                            >
                              {!modelChoices.length && <option value="">{comfyCatalogLoading ? "读取模型中…" : "本机没有可用模型"}</option>}
                              {modelChoices.map((name) => <option key={name} value={name} title={name}>{name}</option>)}
                            </select>
                          )}
                          {canApplyFast && (
                            <button type="button" className="comfy-fast-pill" onClick={() => { setSdSteps(6); setSdCfgScale(2); setComfyStepsTouched(true); setComfyCfgTouched(true); }}>
                              ⚡ 极速模型：一键应用 6 步 / CFG 2.0
                            </button>
                          )}
                          {showParams && (
                            <div className="comfy-parameter-grid">
                              {mapping?.denoise && isImg2Img && capture && (
                                <label className="comfy-denoise-control">
                                  <span><b>重绘幅度</b><strong>{sdDenoising.toFixed(2)}</strong></span>
                                  <input type="range" min={0.05} max={1} step={0.01} value={sdDenoising} onChange={(event) => setSdDenoising(Number(event.target.value))} />
                                </label>
                              )}
                              {mapping?.steps && (
                                <label className="comfy-small-control"><span>步数</span><input className="input input-xs" type="number" min={1} max={150} value={sdSteps} onChange={(event) => { setComfyStepsTouched(true); setSdSteps(Math.max(1, Math.min(150, Number(event.target.value) || 1))); }} /></label>
                              )}
                              {mapping?.cfg && (
                                <label className="comfy-small-control"><span>引导 CFG</span><input className="input input-xs" type="number" min={0} max={30} step={0.1} value={sdCfgScale} onChange={(event) => { setComfyCfgTouched(true); setSdCfgScale(Math.max(0, Math.min(30, Number(event.target.value) || 0))); }} /></label>
                              )}
                              {mapping?.seed && (
                                <label className="comfy-seed-control">
                                  <span>种子</span>
                                  <div>
                                    <input className="input input-xs" type="number" value={sdSeed} title={sdSeed < 0 ? "每次随机（-1）" : `固定种子 ${sdSeed}，可复现画面`} onChange={(event) => setSdSeed(Number(event.target.value))} />
                                    <button type="button" className={`btn btn-xs ${sdSeed < 0 ? "btn-tint" : "btn-ghost"}`} title={sdSeed < 0 ? "当前每次随机，点击改为固定种子" : "当前固定种子，点击改回每次随机"} onClick={() => setSdSeed(sdSeed < 0 ? Math.floor(Math.random() * 2 ** 32) : -1)}>{sdSeed < 0 ? "随机" : "固定"}</button>
                                    <button type="button" className="btn btn-xs btn-ghost" title="掷一个新的固定种子" onClick={() => setSdSeed(Math.floor(Math.random() * 2 ** 32))}>🎲</button>
                                  </div>
                                </label>
                              )}
                              {mapping?.negativePrompt && (
                                <input className="input input-xs comfy-negative-input" value={sdNegativePrompt} placeholder="负向提示词（留空则用工作流默认）" onChange={(event) => setSdNegativePrompt(event.target.value)} />
                              )}
                            </div>
                          )}
                          {txt2imgTarget && capture && (
                            <div className="comfy-switch-hint">
                              已捕获选区，但当前是文生图工作流
                              <button type="button" onClick={() => handleSelectModel(txt2imgTarget.name, activeProfile.id)}>切到「{txt2imgTarget.name}」</button>
                            </div>
                          )}
                          {status && (
                            <div className={`comfy-status-line is-${status.tone}`} title={status.title}>{status.text}</div>
                          )}
                        </>
                      )}
                    </div>
                  );
                })()}

                {activeProfile?.protocol === "sd-web-ui" && (() => {
                  const defaultSamplers = [
                    "DPM++ 2M",
                    "Euler a",
                    "DPM++ SDE",
                    "DPM++ 2M SDE",
                    "UniPC",
                    "DDIM"
                  ];
                  const samplerList =
                    sdResources && sdResources.samplers.length > 0
                      ? sdResources.samplers
                      : defaultSamplers;
                  const schedulerList =
                    sdResources && sdResources.schedulers.length > 0
                      ? sdResources.schedulers
                      : ["Automatic", "Karras", "Exponential", "SGM Uniform", "Simple", "Beta"];
                  const vaeList = [
                    "Automatic",
                    "None",
                    ...(sdResources?.vaes || []).filter((v) => v !== "Automatic" && v !== "None")
                  ];
                  const upscalerList =
                    sdResources && sdResources.upscalers.length > 0
                      ? sdResources.upscalers
                      : ["Latent", "R-ESRGAN 4x+", "R-ESRGAN 4x+ Anime6B", "ESRGAN_4x"];
                  const availableLoras = sdResources?.loras || [];
                  // 与后端 sd_webui.rs 对齐：只要有 PS 捕获图或参考图即走图生图（重绘幅度 / 缩放模式生效）；均为空时走文生图（Hires.fix 生效）
                  const isImg2Img = !!capture || refs.length > 0;
                  // 只保留一条最需要用户注意的状态：资源读取失败时给出可操作提示
                  let status: { tone: "warn" | "muted"; text: string } | null = null;
                  if (!sdResources) {
                    status = sdResourcesLoading
                      ? { tone: "muted", text: "正在读取 WebUI 资源…" }
                      : { tone: "warn", text: "未能读取 WebUI 资源：请确认已以 --api 启动，然后点右上角 ↻ 同步" };
                  }

                  return (
                    <div className="sd-params-box">
                      <div className="sd-params-head">
                        <span className="sd-params-title">
                          <span
                            className={`sd-mode-pill ${isImg2Img ? "is-edit" : "is-create"}`}
                            title={
                              isImg2Img
                                ? "已捕获 PS 选区 / 画布或已添加参考图：以此为底图按重绘幅度重绘"
                                : "未捕获画布且无参考图：仅凭提示词生成新图，可开启高清修复"
                            }
                          >
                            {isImg2Img ? "图生图" : "文生图"}
                          </span>
                          <span className="sd-title-name" title={activeProfile.name}>
                            SD WebUI
                          </span>
                          {sdLoras.length > 0 && (
                            <span className="sd-lora-count-badge">LoRA ×{sdLoras.length}</span>
                          )}
                        </span>
                        <div className="row gap-4">
                          <button
                            type="button"
                            className="btn btn-xs btn-ghost"
                            disabled={sdResourcesLoading}
                            title={`从 ${hostOf(activeProfile.baseUrl)} 拉取本机已安装的 LoRA / 采样器 / 调度器 / VAE / 放大算法`}
                            onClick={() => handleFetchSdResources(activeProfile, false)}
                          >
                            {sdResourcesLoading ? (
                              "同步中…"
                            ) : (
                              <>
                                ↻ <span className="sd-sync-label">同步资源</span>
                              </>
                            )}
                          </button>
                          <button
                            type="button"
                            className="btn btn-xs btn-ghost"
                            onClick={() => setSdAdvancedOpen((v) => !v)}
                          >
                            高级 {sdAdvancedOpen ? "▴" : "▾"}
                          </button>
                        </div>
                      </div>

                      {status && <div className={`sd-status-line is-${status.tone}`}>{status.text}</div>}

                      {/* LoRA 挂载区：支持下拉选本机 LoRA 或手填名称，支持多 LoRA 叠加 + 独立权重滑块 */}
                      <div className="sd-lora-section">
                        <div className="sd-lora-picker-row">
                          <span className="sd-param-label">LoRA</span>
                          {availableLoras.length > 0 ? (
                            <select
                              className="input input-sm flex-1"
                              value=""
                              title={`本机共 ${availableLoras.length} 个 LoRA，选择后挂载`}
                              onChange={(e) => {
                                if (e.target.value) handleAddSdLora(e.target.value);
                              }}
                            >
                              <option value="">＋ 添加本机 LoRA（{availableLoras.length} 个）</option>
                              {availableLoras.map((l) => (
                                <option
                                  key={l.name}
                                  value={l.name}
                                  disabled={sdLoras.some((x) => x.name === l.name)}
                                >
                                  {l.alias !== l.name ? `${l.alias} (${l.name})` : l.name}
                                </option>
                              ))}
                            </select>
                          ) : (
                            <input
                              className="input input-sm flex-1"
                              type="text"
                              value={sdLoraDraft}
                              onChange={(e) => setSdLoraDraft(e.target.value)}
                              placeholder="手动输入 LoRA 文件名，或点右上角 ↻ 同步本机列表"
                              onKeyDown={(e) => {
                                if (e.key === "Enter") {
                                  e.preventDefault();
                                  handleAddSdLora();
                                }
                              }}
                            />
                          )}
                          {availableLoras.length === 0 && (
                            <button
                              type="button"
                              className="btn btn-xs"
                              disabled={!sdLoraDraft.trim()}
                              onClick={() => handleAddSdLora()}
                            >
                              ＋ 添加
                            </button>
                          )}
                        </div>

                        {sdLoras.length > 0 && (
                          <div className="sd-lora-list">
                            {sdLoras.map((item) => (
                              <div key={item.name} className="sd-lora-chip-row">
                                <span className="sd-lora-name" title={item.name}>
                                  {item.name}
                                </span>
                                <input
                                  className="sd-slider sd-lora-slider"
                                  type="range"
                                  min={-1}
                                  max={2}
                                  step={0.05}
                                  value={item.weight}
                                  onChange={(e) => {
                                    const w = parseFloat(e.target.value);
                                    setSdLoras((prev) =>
                                      prev.map((x) =>
                                        x.name === item.name ? { ...x, weight: w } : x
                                      )
                                    );
                                  }}
                                />
                                <span className="sd-slider-val">{item.weight.toFixed(2)}</span>
                                <button
                                  type="button"
                                  className="sd-lora-del"
                                  title="移除该 LoRA"
                                  onClick={() =>
                                    setSdLoras((prev) => prev.filter((x) => x.name !== item.name))
                                  }
                                >
                                  ×
                                </button>
                              </div>
                            ))}
                          </div>
                        )}
                      </div>

                      {/* 重绘幅度（带 0.30 / 0.50 / 0.75 快捷档）：仅图生图生效 */}
                      {isImg2Img && (
                        <div className="sd-slider-row">
                          <span
                            className="sd-param-label"
                            title="图生图 / 局部重绘改动幅度：越小越贴近 PS 原图，越大变化越明显"
                          >
                            重绘幅度
                          </span>
                          <input
                            className="sd-slider"
                            type="range"
                            min={0.05}
                            max={1}
                            step={0.05}
                            value={sdDenoising}
                            onChange={(e) => setSdDenoising(parseFloat(e.target.value))}
                          />
                          <span className="sd-slider-val">{sdDenoising.toFixed(2)}</span>
                          <div className="sd-quick-denoise">
                            {[0.3, 0.5, 0.75].map((v) => (
                              <button
                                key={v}
                                type="button"
                                className={`sd-quick-pill ${Math.abs(sdDenoising - v) < 0.01 ? "active" : ""}`}
                                onClick={() => setSdDenoising(v)}
                              >
                                {v}
                              </button>
                            ))}
                          </div>
                        </div>
                      )}

                      {/* 步数 / CFG / 采样器 */}
                      <div className="sd-triple-row">
                        <label className="sd-num-field">
                          <span>步数</span>
                          <input
                            className="input input-sm"
                            type="number"
                            min={1}
                            max={100}
                            value={sdSteps}
                            onChange={(e) =>
                              setSdSteps(
                                Math.max(1, Math.min(100, parseInt(e.target.value, 10) || 24))
                              )
                            }
                          />
                        </label>
                        <label className="sd-num-field">
                          <span>CFG</span>
                          <input
                            className="input input-sm"
                            type="number"
                            min={1}
                            max={20}
                            step={0.5}
                            value={sdCfgScale}
                            onChange={(e) =>
                              setSdCfgScale(
                                Math.max(1, Math.min(20, parseFloat(e.target.value) || 7))
                              )
                            }
                          />
                        </label>
                        <label className="sd-num-field sd-sampler-field">
                          <span>采样</span>
                          <select
                            className="input input-sm"
                            value={sdSampler}
                            onChange={(e) => setSdSampler(e.target.value)}
                          >
                            {!samplerList.includes(sdSampler) && sdSampler && (
                              <option value={sdSampler}>{sdSampler}</option>
                            )}
                            {samplerList.map((s) => (
                              <option key={s} value={s}>
                                {s}
                              </option>
                            ))}
                          </select>
                        </label>
                      </div>

                      {/* 反向提示词 + 一键常用负向 */}
                      <div className="row gap-4">
                        <input
                          className="input input-sm flex-1"
                          type="text"
                          value={sdNegativePrompt}
                          onChange={(e) => setSdNegativePrompt(e.target.value)}
                          placeholder="反向提示词（可选，如 lowres, blurry, bad hands...）"
                        />
                        <button
                          type="button"
                          className="btn btn-xs"
                          title="一键填入通用质量反向提示词"
                          onClick={() =>
                            setSdNegativePrompt(
                              "lowres, bad anatomy, bad hands, extra fingers, blurry, worst quality, low quality, deformed, watermark"
                            )
                          }
                        >
                          常用负向
                        </button>
                      </div>

                      {/* 高级参数折叠区：调度器 / CLIP 跳过 / 随机种子 / VAE / 图生图缩放 / Hires.fix */}
                      {sdAdvancedOpen && (
                        <div className="sd-advanced-box">
                          <div className="sd-num-row">
                            <label className="sd-num-field">
                              <span>调度器</span>
                              <select
                                className="input input-sm"
                                value={sdScheduler}
                                onChange={(e) => setSdScheduler(e.target.value)}
                              >
                                {!schedulerList.includes(sdScheduler) && (
                                  <option value={sdScheduler}>{sdScheduler}</option>
                                )}
                                {schedulerList.map((sc) => (
                                  <option key={sc} value={sc}>
                                    {sc}
                                  </option>
                                ))}
                              </select>
                            </label>
                            <label className="sd-num-field" title="二次元 / Illustrious 模型常设为 2">
                              <span>CLIP跳过</span>
                              <select
                                className="input input-sm"
                                value={sdClipSkip === null ? "" : String(sdClipSkip)}
                                onChange={(e) =>
                                  setSdClipSkip(e.target.value ? parseInt(e.target.value, 10) : null)
                                }
                              >
                                <option value="">跟随 WebUI</option>
                                <option value="1">1 层</option>
                                <option value="2">2 层（推荐）</option>
                                <option value="3">3 层</option>
                              </select>
                            </label>
                          </div>

                          <div className="sd-num-row">
                            <label className="sd-num-field">
                              <span>种子</span>
                              <div className="row gap-4 flex-1">
                                <input
                                  className="input input-sm flex-1"
                                  type="number"
                                  value={sdSeed}
                                  onChange={(e) => {
                                    const n = parseInt(e.target.value, 10);
                                    setSdSeed(Number.isFinite(n) ? n : -1);
                                  }}
                                  title="-1 表示每次随机种子；填入正整数可固定画面复现"
                                />
                                <button
                                  type="button"
                                  className="btn btn-xs"
                                  title="重置为随机种子 (-1)"
                                  onClick={() => setSdSeed(-1)}
                                >
                                  🎲
                                </button>
                              </div>
                            </label>
                            <label className="sd-num-field">
                              <span>VAE</span>
                              <select
                                className="input input-sm"
                                value={sdVae}
                                onChange={(e) => setSdVae(e.target.value)}
                              >
                                {vaeList.map((v) => (
                                  <option key={v} value={v}>
                                    {v}
                                  </option>
                                ))}
                              </select>
                            </label>
                          </div>

                          {isImg2Img && (
                            <div className="row between wrap gap-6">
                              <span className="sd-param-label">图生图缩放</span>
                              <div className="segmented compact">
                                {[
                                  { id: 0, label: "拉伸对齐" },
                                  { id: 1, label: "裁剪缩放" },
                                  { id: 2, label: "缩放填充" }
                                ].map((rm) => (
                                  <button
                                    key={rm.id}
                                    type="button"
                                    className={`seg-btn ${sdResizeMode === rm.id ? "active" : ""}`}
                                    onClick={() => setSdResizeMode(rm.id)}
                                  >
                                    {rm.label}
                                  </button>
                                ))}
                              </div>
                            </div>
                          )}

                          {!isImg2Img && (
                            <div className="sd-hires-block">
                              <label className="check-label">
                                <input
                                  type="checkbox"
                                  checked={sdHiresFix}
                                  onChange={(e) => setSdHiresFix(e.target.checked)}
                                />
                                <span>高清修复 Hires.fix</span>
                              </label>
                              {sdHiresFix && (
                                <div className="sd-triple-row">
                                  <label className="sd-num-field">
                                    <span>倍率</span>
                                    <select
                                      className="input input-sm"
                                      value={String(sdHiresScale)}
                                      onChange={(e) => setSdHiresScale(parseFloat(e.target.value))}
                                    >
                                      <option value="1.25">1.25x</option>
                                      <option value="1.5">1.5x</option>
                                      <option value="2">2.0x</option>
                                    </select>
                                  </label>
                                  <label className="sd-num-field">
                                    <span>重绘</span>
                                    <input
                                      className="input input-sm"
                                      type="number"
                                      min={0.05}
                                      max={1}
                                      step={0.05}
                                      value={sdHiresDenoising}
                                      onChange={(e) =>
                                        setSdHiresDenoising(
                                          Math.max(0.05, Math.min(1, parseFloat(e.target.value) || 0.45))
                                        )
                                      }
                                    />
                                  </label>
                                  <label className="sd-num-field sd-sampler-field">
                                    <span>算法</span>
                                    <select
                                      className="input input-sm"
                                      value={sdHiresUpscaler}
                                      onChange={(e) => setSdHiresUpscaler(e.target.value)}
                                    >
                                      {!upscalerList.includes(sdHiresUpscaler) && (
                                        <option value={sdHiresUpscaler}>{sdHiresUpscaler}</option>
                                      )}
                                      {upscalerList.map((up) => (
                                        <option key={up} value={up}>
                                          {up}
                                        </option>
                                      ))}
                                    </select>
                                  </label>
                                </div>
                              )}
                            </div>
                          )}
                        </div>
                      )}
                    </div>
                  );
                })()}

                <div className="route-options-row">
                  <div
                    className="route-options-group"
                    title="扩大选区捕获范围，让 AI 同时看到周边光影与结构；回贴时用蒙版隐藏多余扩边"
                  >
                    <span className="route-options-label">扩边</span>
                    <div className="mini-pills">
                      {[0, 15, 25, 40].map((pct) => (
                        <button
                          key={pct}
                          type="button"
                          className={`mini-pill ${contextPaddingPct === pct ? "active" : ""}`}
                          onClick={() => applyContextPaddingPct(pct)}
                        >
                          {pct}%
                        </button>
                      ))}
                    </div>
                  </div>
                  <div className="route-options-group">
                    <label
                      className="check-label route-mask-toggle"
                      title="回贴选区生成图时，自动添加非破坏性图层蒙版并按选区羽化边缘"
                    >
                      <input
                        type="checkbox"
                        checked={applySelectionMask}
                        onChange={(e) => applySelectionMaskSetting(e.target.checked)}
                      />
                      <span>选区蒙版</span>
                    </label>
                    {applySelectionMask && (
                      <div className="route-feather-group">
                        <span className="route-options-label">羽化</span>
                        <div className="mini-pills">
                          {[0, 4, 8, 16, 24].map((px) => (
                            <button
                              key={px}
                              type="button"
                              className={`mini-pill ${maskFeatherPx === px ? "active" : ""}`}
                              onClick={() => applyMaskFeatherPx(px)}
                            >
                              {px}px
                            </button>
                          ))}
                        </div>
                        <div className="route-feather-input" title="自定义羽化像素（0–64 px）">
                          <input
                            className="input"
                            type="number"
                            min={0}
                            max={64}
                            step={1}
                            value={maskFeatherPx}
                            onChange={(e) => {
                              const v = Number(e.target.value);
                              if (Number.isFinite(v)) {
                                setMaskFeatherPx(Math.max(0, Math.min(64, Math.round(v))));
                              }
                            }}
                            onBlur={(e) => {
                              const raw = Number(e.target.value);
                              const clamped = Number.isFinite(raw)
                                ? Math.max(0, Math.min(64, Math.round(raw)))
                                : 8;
                              applyMaskFeatherPx(clamped);
                            }}
                          />
                          <span>px</span>
                        </div>
                      </div>
                    )}
                  </div>
                </div>

                <div className="row between wrap gap-6">
                  <div className="row wrap gap-8">
                    <label className="check-label">
                      <input
                        type="checkbox"
                        checked={autoPlace}
                        onChange={(e) => {
                          setAutoPlace(e.target.checked);
                          if (settings) {
                            persistSettings({ ...settings, autoPlaceAfterGen: e.target.checked }, true);
                          }
                        }}
                      />
                      <span>出图后自动回贴 PS</span>
                    </label>
                    <label
                      className="check-label"
                      title="局部修图 / 图生图时，自动向模型附加防变形、锁轮廓、保原画风与保边缘对齐约束（不改写提示词框原文）"
                    >
                      <input
                        type="checkbox"
                        checked={lockShapeOnEdit}
                        onChange={(e) => {
                          setLockShapeOnEdit(e.target.checked);
                          if (settings) {
                            persistSettings({ ...settings, lockShapeOnEdit: e.target.checked }, true);
                          }
                        }}
                      />
                      <span>锁形保边</span>
                    </label>
                  </div>
                  <div className="segmented compact">
                    <button
                      type="button"
                      className={`seg-btn ${fitMode === "selection" ? "active" : ""}`}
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
                      居中
                    </button>
                  </div>
                </div>
              </div>

              {!isWideWorkbench && (
                <button type="button" className="btn btn-primary btn-run" onClick={handleGenerate}>
                  开始生成
                </button>
              )}
            </section>
              </div>
              {isWideWorkbench && (
                <div className="wb-input-footer">
                  <button
                    type="button"
                    className="btn btn-primary btn-run wb-run-btn"
                    onClick={handleGenerate}
                  >
                    开始生成（{count} 张）
                  </button>
                </div>
              )}
            </div>

            {/* 4. Output Area: Wide Studio Workbench vs Narrow Companion Feed */}
            {isWideWorkbench ? (
              <OutputWorkbench
                tasks={tasks}
                selectedTaskId={selectedOutputTaskId}
                onSelectTask={setSelectedOutputTaskId}
                capture={capture}
                originalUrlForTask={originalUrlForTask}
                fullImagePreviews={fullImagePreviews}
                onEnsureFullImage={ensureFullImage}
                onEnsureOriginal={ensureOriginalForTask}
                fitMode={fitMode}
                onCompare={(task, img) => setCompareState({ open: true, image: img, task })}
                onOverview={(task) => setOverviewTask(task)}
                onPlace={handlePlace}
                onRetry={handleRetryTask}
                onCancel={(id) => api.cancelTask(id)}
                onDelete={handleDeleteTask}
                onOpenTaskFolder={handleOpenTaskFolder}
                onReuse={handleReuseTask}
                onGoHistory={() => setTab("history")}
                favoriteGroups={favoriteGroups}
                onToggleFavorite={handleToggleFavorite}
                onChangeFavoriteGroup={handleChangeFavoriteGroup}
                hasLastPlacedLayer={!!lastPlacedLayer}
              />
            ) : (
              workspaceTasks.length > 0 && (
                <section className="workspace-feed stack gap-8">
                {workspaceTasks.map((t) => (
                  <div key={t.id} className={`task-card status-${t.status} ${t.favorite ? "is-favorite" : ""}`}>
                    <div className="row between gap-6">
                      <div className="task-title-wrap">
                        <strong className="task-model">{t.model}</strong>
                        <span className={`tag tag-${t.status}`}>{t.statusText}</span>
                      </div>
                      <div className="row gap-4">
                        {t.favorite && (
                          <select
                            className="fav-group-select"
                            title="切换收藏分组"
                            value={t.favoriteGroup || DEFAULT_FAV_GROUP}
                            onChange={(e) => handleChangeFavoriteGroup(t, e.target.value)}
                          >
                            {favoriteGroups.map((g) => (
                              <option key={g} value={g}>
                                {g}
                              </option>
                            ))}
                          </select>
                        )}
                        {t.results.length > 0 && (
                          <button
                            type="button"
                            className="btn btn-xs btn-tint"
                            title="同时查看全部生成图"
                            onClick={() => setOverviewTask(t)}
                          >
                            总览
                          </button>
                        )}
                        {(t.status === "failed" || t.status === "cancelled" || !!t.error) && (
                          <button
                            type="button"
                            className="btn btn-xs btn-sky"
                            title="按原提示词、捕获图与模型重新提交"
                            onClick={() => handleRetryTask(t)}
                          >
                            重试
                          </button>
                        )}
                        {t.status === "running" && (
                          <button
                            type="button"
                            className="btn btn-xs btn-danger"
                            onClick={() => api.cancelTask(t.id)}
                          >
                            取消
                          </button>
                        )}
                        <button
                          type="button"
                          className="btn btn-xs btn-ghost"
                          title="删除这条生成记录（同时清理本地缓存图片）"
                          onClick={() => handleDeleteTask(t)}
                        >
                          删除
                        </button>
                      </div>
                    </div>
                    <div className="task-prompt">{t.prompt}</div>
                    {t.error && <div className="task-error">{t.error}</div>}
                    {t.results.length > 0 && (
                      <div className="result-grid">
                        {t.results.map((img) => (
                          <div key={img.id} className="result-tile">
                            <div className="result-thumb-wrap">
                              <img
                                src={img.previewDataUrl}
                                alt="result"
                                onClick={() => setCompareState({ open: true, image: img, task: t })}
                              />
                              {img.width > 0 && img.height > 0 && (
                                <span className="result-size-badge">
                                  {img.width}×{img.height}
                                </span>
                              )}
                              <button
                                type="button"
                                className={`tile-fav-btn ${t.favorite ? "active" : ""}`}
                                title={
                                  t.favorite
                                    ? `已收藏到「${t.favoriteGroup || DEFAULT_FAV_GROUP}」，点击取消收藏`
                                    : "收藏当前提示词与模型组合"
                                }
                                onClick={(e) => {
                                  e.stopPropagation();
                                  handleToggleFavorite(t);
                                }}
                              >
                                {t.favorite ? "★" : "☆"}
                              </button>
                            </div>
                            {img.model && img.model !== t.model && (
                              <span className="result-model" title={`${img.providerName || ""} · ${img.model}`}>
                                {img.model}
                              </span>
                            )}
                            <div className="result-actions">
                              <button
                                type="button"
                                className="btn btn-xs"
                                onClick={() => setCompareState({ open: true, image: img, task: t })}
                              >
                                对比
                              </button>
                              <button
                                type="button"
                                className="btn btn-xs btn-primary"
                                onClick={() => handlePlace(t, img)}
                              >
                                {t.placed ? "再次回贴" : "回贴 PS"}
                              </button>
                            </div>
                          </div>
                        ))}
                      </div>
                    )}
                  </div>
                ))}
                {tasks.length > workspaceTasks.length && (
                  <button
                    type="button"
                    className="btn btn-sm"
                    onClick={() => setTab("history")}
                  >
                    查看全部 {tasks.length} 条历史记录 →
                  </button>
                )}
                </section>
              )
            )}
          </div>
        )}

        {tab === "history" && (
          <div className={isWideWorkbench ? "hist-wb" : "stack gap-8 history-tab-wrap"}>
            {isWideWorkbench ? (
              <aside className="hist-sidebar">
                <div className="hist-sidebar-head">
                  <span className="wb-stage-eyebrow">历史与收藏</span>
                  <span className="muted-xs">{tasks.length} 条记录</span>
                </div>
                <div className="hist-sidebar-scroll">
                  <div className="hist-nav-list">
                    <button
                      type="button"
                      className={`hist-nav-item ${historyGroupFilter === "__all__" ? "active" : ""}`}
                      onClick={() => setHistoryGroupFilter("__all__")}
                    >
                      <span className="hist-nav-label">全部生成记录</span>
                      <span className="group-pill-count">{tasks.length}</span>
                    </button>
                    <button
                      type="button"
                      className={`hist-nav-item is-fav ${historyGroupFilter === "__favorites__" ? "active" : ""}`}
                      onClick={() => setHistoryGroupFilter("__favorites__")}
                    >
                      <span className="hist-nav-label">★ 全部收藏</span>
                      <span className="group-pill-count">{favoriteStats.total}</span>
                    </button>
                  </div>

                  <div className="hist-nav-section-head">
                    <span>收藏分组</span>
                    {!creatingGroup && (
                      <button
                        type="button"
                        className="sup-link-btn"
                        onClick={() => setCreatingGroup(true)}
                      >
                        ＋ 新建
                      </button>
                    )}
                  </div>

                  {creatingGroup && (
                    <div className="hist-sidebar-inline-form">
                      <input
                        className="input input-sm"
                        placeholder="输入分组名（如 人像 / 美甲）"
                        value={newGroupDraft}
                        maxLength={24}
                        autoFocus
                        onChange={(e) => setNewGroupDraft(e.target.value)}
                        onKeyDown={(e) => {
                          if (e.key === "Enter") handleCreateFavoriteGroup();
                          if (e.key === "Escape") {
                            setCreatingGroup(false);
                            setNewGroupDraft("");
                          }
                        }}
                      />
                      <div className="row gap-4">
                        <button
                          type="button"
                          className="btn btn-xs btn-primary flex-1"
                          onClick={handleCreateFavoriteGroup}
                        >
                          确定
                        </button>
                        <button
                          type="button"
                          className="btn btn-xs btn-ghost"
                          onClick={() => {
                            setCreatingGroup(false);
                            setNewGroupDraft("");
                          }}
                        >
                          取消
                        </button>
                      </div>
                    </div>
                  )}

                  <div className="hist-nav-list">
                    {favoriteGroups.map((g) => {
                      const active = historyGroupFilter === g;
                      const cnt = favoriteStats.byGroup[g] || 0;
                      return (
                        <button
                          key={g}
                          type="button"
                          className={`hist-nav-item ${active ? "active" : ""}`}
                          onClick={() => {
                            setHistoryGroupFilter(g);
                            setLastFavGroup(g);
                          }}
                        >
                          <span className="hist-nav-label">{g}</span>
                          <span className="group-pill-count">{cnt}</span>
                        </button>
                      );
                    })}
                  </div>
                </div>

                <div className="hist-sidebar-foot">
                  <button
                    type="button"
                    className="btn btn-xs btn-tint"
                    title="打开原图与生图备份根目录（按 日期 / 原图名 存放）"
                    onClick={handleOpenBackupFolder}
                  >
                    打开备份目录
                  </button>
                  <button
                    type="button"
                    className={`btn btn-xs ${confirmClearHistory ? "btn-danger" : "btn-ghost"}`}
                    title="清空未收藏的已完成历史（已收藏与运行中记录会自动保留）"
                    onClick={async () => {
                      if (!confirmClearHistory) {
                        setConfirmClearHistory(true);
                        if (clearConfirmTimer.current) {
                          window.clearTimeout(clearConfirmTimer.current);
                        }
                        clearConfirmTimer.current = window.setTimeout(
                          () => setConfirmClearHistory(false),
                          3000
                        );
                        return;
                      }
                      setConfirmClearHistory(false);
                      await api.clearHistory();
                      setTasks((prev) =>
                        prev.filter(
                          (t) => t.favorite || t.status === "running" || t.status === "pending"
                        )
                      );
                      showToast("已清空未收藏历史（收藏记录与备份图已保留）", "info");
                    }}
                  >
                    {confirmClearHistory ? "确认清空？" : "清空未收藏"}
                  </button>
                </div>
              </aside>
            ) : (
              <>
                <div className="row between wrap gap-6">
                  <span className="label">
                    生成记录（保留最近 80 条未收藏 · 收藏永久保留）
                  </span>
                  <div className="row gap-4">
                    <button
                      type="button"
                      className="btn btn-xs btn-tint"
                      title="打开原图与生图备份根目录（按 日期 / 原图名 存放）"
                      onClick={handleOpenBackupFolder}
                    >
                      打开文件夹
                    </button>
                    <button
                      type="button"
                      className={`btn btn-xs ${confirmClearHistory ? "btn-danger" : "btn-ghost"}`}
                      title="清空未收藏的已完成历史（已收藏与运行中记录会自动保留）"
                      onClick={async () => {
                        if (!confirmClearHistory) {
                          setConfirmClearHistory(true);
                          if (clearConfirmTimer.current) {
                            window.clearTimeout(clearConfirmTimer.current);
                          }
                          clearConfirmTimer.current = window.setTimeout(
                            () => setConfirmClearHistory(false),
                            3000
                          );
                          return;
                        }
                        setConfirmClearHistory(false);
                        await api.clearHistory();
                        setTasks((prev) =>
                          prev.filter(
                            (t) => t.favorite || t.status === "running" || t.status === "pending"
                          )
                        );
                        showToast("已清空未收藏历史（收藏记录与备份图已保留）", "info");
                      }}
                    >
                      {confirmClearHistory ? "确认清空？" : "清空历史"}
                    </button>
                  </div>
                </div>

                {/* 历史分组筛选与搜索条（窄窗模式） */}
                <div className="history-toolbar card">
                  <div className="history-group-bar">
                    <button
                      type="button"
                      className={`group-pill ${historyGroupFilter === "__all__" ? "active" : ""}`}
                      onClick={() => setHistoryGroupFilter("__all__")}
                    >
                      <span>全部</span>
                      <span className="group-pill-count">{tasks.length}</span>
                    </button>
                    <button
                      type="button"
                      className={`group-pill is-fav-pill ${historyGroupFilter === "__favorites__" ? "active" : ""}`}
                      onClick={() => setHistoryGroupFilter("__favorites__")}
                    >
                      <span>★ 全部收藏</span>
                      <span className="group-pill-count">{favoriteStats.total}</span>
                    </button>
                    <span className="group-divider" />
                    {favoriteGroups.map((g) => {
                      const active = historyGroupFilter === g;
                      const cnt = favoriteStats.byGroup[g] || 0;
                      return (
                        <button
                          key={g}
                          type="button"
                          className={`group-pill ${active ? "active" : ""}`}
                          onClick={() => {
                            setHistoryGroupFilter(g);
                            setLastFavGroup(g);
                          }}
                        >
                          <span>{g}</span>
                          <span className="group-pill-count">{cnt}</span>
                        </button>
                      );
                    })}
                    {creatingGroup ? (
                      <div className="group-inline-editor">
                        <input
                          className="input group-inline-input"
                          placeholder="输入分组名（如 人像 / 美甲）"
                          value={newGroupDraft}
                          maxLength={24}
                          autoFocus
                          onChange={(e) => setNewGroupDraft(e.target.value)}
                          onKeyDown={(e) => {
                            if (e.key === "Enter") handleCreateFavoriteGroup();
                            if (e.key === "Escape") {
                              setCreatingGroup(false);
                              setNewGroupDraft("");
                            }
                          }}
                        />
                        <button
                          type="button"
                          className="btn btn-xs btn-primary"
                          onClick={handleCreateFavoriteGroup}
                        >
                          确定
                        </button>
                        <button
                          type="button"
                          className="btn btn-xs btn-ghost"
                          onClick={() => {
                            setCreatingGroup(false);
                            setNewGroupDraft("");
                          }}
                        >
                          取消
                        </button>
                      </div>
                    ) : (
                      <button
                        type="button"
                        className="group-pill group-pill-add"
                        onClick={() => setCreatingGroup(true)}
                      >
                        ＋ 新建分组
                      </button>
                    )}
                  </div>

                  <div className="history-subbar">
                    <input
                      className="input history-search-input"
                      placeholder="搜索提示词、模型名或来源文件名..."
                      value={historySearch}
                      onChange={(e) => setHistorySearch(e.target.value)}
                    />
                    {historyGroupFilter !== "__all__" &&
                      historyGroupFilter !== "__favorites__" &&
                      historyGroupFilter !== DEFAULT_FAV_GROUP && (
                        <div className="row gap-4">
                          {renamingGroup === historyGroupFilter ? (
                            <div className="group-inline-editor">
                              <input
                                className="input group-inline-input"
                                value={renameGroupDraft}
                                maxLength={24}
                                autoFocus
                                onChange={(e) => setRenameGroupDraft(e.target.value)}
                                onKeyDown={(e) => {
                                  if (e.key === "Enter") handleRenameFavoriteGroup(historyGroupFilter);
                                  if (e.key === "Escape") setRenamingGroup(null);
                                }}
                              />
                              <button
                                type="button"
                                className="btn btn-xs btn-primary"
                                onClick={() => handleRenameFavoriteGroup(historyGroupFilter)}
                              >
                                保存
                              </button>
                              <button
                                type="button"
                                className="btn btn-xs btn-ghost"
                                onClick={() => setRenamingGroup(null)}
                              >
                                取消
                              </button>
                            </div>
                          ) : (
                            <>
                              <button
                                type="button"
                                className="btn btn-xs"
                                onClick={() => {
                                  setRenamingGroup(historyGroupFilter);
                                  setRenameGroupDraft(historyGroupFilter);
                                }}
                              >
                                重命名分组
                              </button>
                              <button
                                type="button"
                                className="btn btn-xs btn-ghost"
                                title="删除该分组，组内收藏会保留并移回「默认收藏」"
                                onClick={() => handleDeleteFavoriteGroup(historyGroupFilter)}
                              >
                                删除分组
                              </button>
                            </>
                          )}
                        </div>
                      )}
                  </div>
                </div>
              </>
            )}

            <div className={isWideWorkbench ? "hist-stage" : "stack gap-8"}>
              {isWideWorkbench && (
                <div className="hist-stage-head">
                  <div className="hist-stage-title-group">
                    <strong className="hist-stage-title">
                      {historyGroupFilter === "__all__"
                        ? "全部生成记录"
                        : historyGroupFilter === "__favorites__"
                          ? "★ 全部收藏"
                          : historyGroupFilter}
                    </strong>
                    <span className="group-pill-count">{filteredHistoryTasks.length}</span>
                    <span className="muted-xs">保留最近 80 条未收藏 · 收藏永久保留</span>
                  </div>
                  <div className="hist-stage-tools">
                    <input
                      type="search"
                      className="input hist-stage-search"
                      placeholder="搜索提示词、模型名或来源文件名..."
                      value={historySearch}
                      onChange={(e) => setHistorySearch(e.target.value)}
                    />
                    {historyGroupFilter !== "__all__" &&
                      historyGroupFilter !== "__favorites__" &&
                      historyGroupFilter !== DEFAULT_FAV_GROUP && (
                        <div className="row gap-4">
                          {renamingGroup === historyGroupFilter ? (
                            <div className="group-inline-editor">
                              <input
                                className="input group-inline-input"
                                value={renameGroupDraft}
                                maxLength={24}
                                autoFocus
                                onChange={(e) => setRenameGroupDraft(e.target.value)}
                                onKeyDown={(e) => {
                                  if (e.key === "Enter") handleRenameFavoriteGroup(historyGroupFilter);
                                  if (e.key === "Escape") setRenamingGroup(null);
                                }}
                              />
                              <button
                                type="button"
                                className="btn btn-xs btn-primary"
                                onClick={() => handleRenameFavoriteGroup(historyGroupFilter)}
                              >
                                保存
                              </button>
                              <button
                                type="button"
                                className="btn btn-xs btn-ghost"
                                onClick={() => setRenamingGroup(null)}
                              >
                                取消
                              </button>
                            </div>
                          ) : (
                            <>
                              <button
                                type="button"
                                className="btn btn-xs"
                                onClick={() => {
                                  setRenamingGroup(historyGroupFilter);
                                  setRenameGroupDraft(historyGroupFilter);
                                }}
                              >
                                重命名
                              </button>
                              <button
                                type="button"
                                className="btn btn-xs btn-ghost"
                                title="删除该分组，组内收藏会保留并移回「默认收藏」"
                                onClick={() => handleDeleteFavoriteGroup(historyGroupFilter)}
                              >
                                删除分组
                              </button>
                            </>
                          )}
                        </div>
                      )}
                  </div>
                </div>
              )}

              <div className={isWideWorkbench ? "hist-stage-body" : ""}>

            {filteredHistoryTasks.length === 0 ? (
              <div className="empty-box">
                {tasks.length === 0
                  ? "暂无生成历史记录。"
                  : historyGroupFilter === "__favorites__"
                    ? "还没有收藏记录，在生成结果图片右上角点 ☆ 即可一键收藏好用的提示词与模型。"
                    : historyGroupFilter !== "__all__"
                      ? `分组「${historyGroupFilter}」下暂无收藏记录。`
                      : "没有匹配当前搜索条件的记录。"}
              </div>
            ) : historyGroupFilter === "__favorites__" ? (
              <div className="stack gap-10">
                {groupedFavoriteSections.map(({ group, items }) => {
                  const collapsed = !!collapsedGroups[group];
                  return (
                    <div key={group} className="history-group-section">
                      <button
                        type="button"
                        className="history-group-header"
                        onClick={() =>
                          setCollapsedGroups((prev) => ({ ...prev, [group]: !prev[group] }))
                        }
                      >
                        <div className="row gap-6">
                          <span className="history-group-caret">{collapsed ? "▸" : "▾"}</span>
                          <span className="history-group-star">★</span>
                          <strong>{group}</strong>
                          <span className="group-pill-count">{items.length}</span>
                        </div>
                        <span className="muted-xs">{collapsed ? "点击展开" : "点击收起"}</span>
                      </button>
                      {!collapsed && (
                        <div className="history-grid">
                          {items.map((t) => (
                            <div
                              key={t.id}
                              className={`task-card status-${t.status} ${t.favorite ? "is-favorite" : ""}`}
                            >
                              <div className="row between gap-6">
                                <div className="task-title-wrap">
                                  <strong className="task-model">{t.model}</strong>
                                  <span className={`tag tag-${t.status}`}>{t.statusText}</span>
                                </div>
                                <div className="row wrap gap-4">
                                  <button
                                    type="button"
                                    className={`btn btn-xs ${t.favorite ? "btn-fav-active" : ""}`}
                                    title={t.favorite ? "取消收藏" : "收藏提示词与模型"}
                                    onClick={() => handleToggleFavorite(t)}
                                  >
                                    {t.favorite ? "★" : "☆"}
                                  </button>
                                  {t.favorite && (
                                    <select
                                      className="fav-group-select"
                                      title="移动到其他分组"
                                      value={t.favoriteGroup || DEFAULT_FAV_GROUP}
                                      onChange={(e) => handleChangeFavoriteGroup(t, e.target.value)}
                                    >
                                      {favoriteGroups.map((g) => (
                                        <option key={g} value={g}>
                                          {g}
                                        </option>
                                      ))}
                                    </select>
                                  )}
                                  {t.results.length > 0 && (
                                    <button
                                      type="button"
                                      className="btn btn-xs btn-tint"
                                      title="同时查看全部生成图"
                                      onClick={() => setOverviewTask(t)}
                                    >
                                      总览
                                    </button>
                                  )}
                                  {(t.status === "failed" || t.status === "cancelled" || !!t.error) && (
                                    <button
                                      type="button"
                                      className="btn btn-xs btn-sky"
                                      title="按原提示词、捕获图与模型重新提交"
                                      onClick={() => handleRetryTask(t)}
                                    >
                                      重试
                                    </button>
                                  )}
                                  <button
                                    type="button"
                                    className="btn btn-xs"
                                    title="打开这条记录对应的备份文件夹"
                                    onClick={() => handleOpenTaskFolder(t)}
                                  >
                                    文件夹
                                  </button>
                                  <button
                                    type="button"
                                    className="btn btn-xs"
                                    onClick={() => handleReuseTask(t)}
                                  >
                                    复用
                                  </button>
                                  <button
                                    type="button"
                                    className="btn btn-xs btn-ghost"
                                    title="删除这条生成记录"
                                    onClick={() => handleDeleteTask(t)}
                                  >
                                    删除
                                  </button>
                                </div>
                              </div>
                              <div className="task-prompt">{t.prompt}</div>
                              {t.error && <div className="task-error">{t.error}</div>}
                              {t.results.length > 0 && (
                                <div className="result-grid">
                                  {t.results.map((img) => (
                                    <div key={img.id} className="result-tile">
                                      <div className="result-thumb-wrap">
                                        <img
                                          src={img.previewDataUrl}
                                          alt="result"
                                          onClick={() =>
                                            setCompareState({ open: true, image: img, task: t })
                                          }
                                        />
                                        <button
                                          type="button"
                                          className={`tile-fav-btn ${t.favorite ? "active" : ""}`}
                                          title={t.favorite ? "取消收藏" : "收藏提示词与模型"}
                                          onClick={(e) => {
                                            e.stopPropagation();
                                            handleToggleFavorite(t);
                                          }}
                                        >
                                          {t.favorite ? "★" : "☆"}
                                        </button>
                                      </div>
                                      {img.model && img.model !== t.model && (
                                        <span
                                          className="result-model"
                                          title={`${img.providerName || ""} · ${img.model}`}
                                        >
                                          {img.model}
                                        </span>
                                      )}
                                      <div className="result-actions">
                                        <button
                                          type="button"
                                          className="btn btn-xs btn-primary"
                                          onClick={() => handlePlace(t, img)}
                                        >
                                          回贴 PS
                                        </button>
                                      </div>
                                    </div>
                                  ))}
                                </div>
                              )}
                            </div>
                          ))}
                        </div>
                      )}
                    </div>
                  );
                })}
              </div>
            ) : (
              <div className="history-grid">
              {filteredHistoryTasks.map((t) => (
                <div
                  key={t.id}
                  className={`task-card status-${t.status} ${t.favorite ? "is-favorite" : ""}`}
                >
                  <div className="row between gap-6">
                    <div className="task-title-wrap">
                      <strong className="task-model">{t.model}</strong>
                      <span className={`tag tag-${t.status}`}>{t.statusText}</span>
                    </div>
                    <div className="row wrap gap-4">
                      <button
                        type="button"
                        className={`btn btn-xs ${t.favorite ? "btn-fav-active" : ""}`}
                        title={
                          t.favorite
                            ? `已收藏到「${t.favoriteGroup || DEFAULT_FAV_GROUP}」，点击取消`
                            : "收藏当前提示词与模型组合"
                        }
                        onClick={() => handleToggleFavorite(t)}
                      >
                        {t.favorite ? "★" : "☆"}
                      </button>
                      {t.favorite && (
                        <select
                          className="fav-group-select"
                          title="切换收藏分组"
                          value={t.favoriteGroup || DEFAULT_FAV_GROUP}
                          onChange={(e) => handleChangeFavoriteGroup(t, e.target.value)}
                        >
                          {favoriteGroups.map((g) => (
                            <option key={g} value={g}>
                              {g}
                            </option>
                          ))}
                        </select>
                      )}
                      {t.results.length > 0 && (
                        <button
                          type="button"
                          className="btn btn-xs btn-tint"
                          title="同时查看全部生成图"
                          onClick={() => setOverviewTask(t)}
                        >
                          总览
                        </button>
                      )}
                      {(t.status === "failed" || t.status === "cancelled" || !!t.error) && (
                        <button
                          type="button"
                          className="btn btn-xs btn-sky"
                          title="按原提示词、捕获图与模型重新提交"
                          onClick={() => handleRetryTask(t)}
                        >
                          重试
                        </button>
                      )}
                      <button
                        type="button"
                        className="btn btn-xs"
                        title="打开这条记录对应的备份文件夹"
                        onClick={() => handleOpenTaskFolder(t)}
                      >
                        文件夹
                      </button>
                      <button
                        type="button"
                        className="btn btn-xs"
                        onClick={() => handleReuseTask(t)}
                      >
                        复用
                      </button>
                      <button
                        type="button"
                        className="btn btn-xs btn-ghost"
                        title="删除这条生成记录"
                        onClick={() => handleDeleteTask(t)}
                      >
                        删除
                      </button>
                    </div>
                  </div>
                  <div className="task-prompt">{t.prompt}</div>
                  {t.error && <div className="task-error">{t.error}</div>}
                  {t.results.length > 0 && (
                    <div className="result-grid">
                      {t.results.map((img) => (
                        <div key={img.id} className="result-tile">
                          <div className="result-thumb-wrap">
                            <img
                              src={img.previewDataUrl}
                              alt="result"
                              onClick={() => setCompareState({ open: true, image: img, task: t })}
                            />
                            <button
                              type="button"
                              className={`tile-fav-btn ${t.favorite ? "active" : ""}`}
                              title={
                                t.favorite
                                  ? `已收藏到「${t.favoriteGroup || DEFAULT_FAV_GROUP}」，点击取消`
                                  : "收藏当前提示词与模型组合"
                              }
                              onClick={(e) => {
                                e.stopPropagation();
                                handleToggleFavorite(t);
                              }}
                            >
                              {t.favorite ? "★" : "☆"}
                            </button>
                          </div>
                          {img.model && img.model !== t.model && (
                            <span className="result-model" title={`${img.providerName || ""} · ${img.model}`}>
                              {img.model}
                            </span>
                          )}
                          <div className="result-actions">
                            <button
                              type="button"
                              className="btn btn-xs btn-primary"
                              onClick={() => handlePlace(t, img)}
                            >
                              回贴 PS
                            </button>
                          </div>
                        </div>
                      ))}
                    </div>
                  )}
                </div>
              ))}
              </div>
            )}
              </div>
            </div>
          </div>
        )}

        {tab === "logs" && (
          <LogPanel onClear={() => logsStore.clear()} onOpenLogsDir={handleOpenLogsDir} />
        )}

        {tab === "support" && (
          <SupportTab
            onOpenWebsite={(url) => handleOpenWebsite(url)}
            onGoLogs={() => navigateTab("logs")}
          />
        )}

        {tab === "suppliers" && settings && (
          <SuppliersTab
            profiles={settings.profiles}
            activeProfile={activeProfile}
            polishProfile={polishProfile}
            selectedProfileId={editingProfileId}
            narrow={!isWideWorkbench}
            balances={balances}
            balanceErrors={balanceErrors}
            busyBalanceIds={busyBalanceIds}
            maySupportBalance={maySupportBalance}
            onSelectEditId={setEditingProfileId}
            onSelectImage={(pid) => handleSelectProfile(pid)}
            onSelectPolish={(pid) => handleSelectPolishProfile(pid)}
            onSaveProfile={handleSaveProfile}
            onDeleteProfile={handleDeleteProfile}
            onReorderProfiles={handleReorderProfiles}
            onQueryBalance={(p) => handleQueryBalance(p, false)}
            onOpenWebsite={(url) => handleOpenWebsite(url)}
            onExport={handleExportApiConfig}
            onImport={handleImportApiConfig}
            onToast={(text, tone) => showToast(text, tone)}
            onOpenComfyWorkflows={() => setComfyModalOpen(true)}
            comfyWorkflowCount={comfyWorkflows.length}
            registerLeaveGuard={(fn) => {
              suppliersLeaveGuardRef.current = fn;
            }}
          />
        )}

        {tab === "settings" && settings && (
          <div className={isWideWorkbench ? "settings-wb" : ""}>
            {isWideWorkbench && (
              <aside className="settings-rail">
                <div className="settings-rail-head">
                  <span className="wb-stage-eyebrow">系统设置</span>
                  <span className="muted-xs">v{appVersion}</span>
                </div>
                <nav className="settings-rail-nav" aria-label="设置分类">
                  {(
                    [
                      ["all", "全部设置", "总览全部配置项"],
                      ["dock", "窗口与联动", "置顶、锁位置、焦点交还"],
                      ["ps", "PS 启动与捕获", "多版本启动与画布规格"],
                      ["storage", "存储与备份", "目录分离与自动清理"],
                      ["bridge", "Photoshop 桥接", "UXP 插件安装与通信"],
                      ["network", "网络与更新", "系统代理与版本升级"]
                    ] as const
                  ).map(([id, label, desc]) => (
                    <button
                      key={id}
                      type="button"
                      className={`settings-rail-item ${settingsNavSection === id ? "active" : ""}`}
                      onClick={() => setSettingsNavSection(id)}
                    >
                      <strong>{label}</strong>
                      <span>{desc}</span>
                    </button>
                  ))}
                </nav>
                <div className="settings-rail-foot">
                  <div className="settings-rail-status">
                    <span className={`dot ${bridge.connected ? "ok" : ""}`} />
                    <span>{bridge.connected ? "PS 桥接在线" : "PS 桥接未连"}</span>
                  </div>
                  <div className="settings-rail-status muted-xs">
                    {proxyStatus?.effectiveProxy ? `代理：${proxyStatus.effectiveProxy}` : "网络：直连"}
                  </div>
                </div>
              </aside>
            )}

            <div className={isWideWorkbench ? "settings-wb-body" : ""}>
              <div
                className={`settings-layout ${
                  isWideWorkbench && settingsNavSection !== "all" ? "is-single-section" : ""
                }`}
              >
                {/* 左列：窗口与联动 + 存储与备份 */}
                <div className="settings-col">
                  {/* 1. 窗口与联动 */}
                  {(!isWideWorkbench ||
                    settingsNavSection === "all" ||
                    settingsNavSection === "dock") && (
                    <section className="card settings-card">
                      <div className="settings-card-head">
                        <div>
                          <h3 className="settings-card-title">窗口与联动</h3>
                          <p className="settings-card-sub">Photoshop 伴随停靠、相对定位与焦点交还</p>
                        </div>
                      </div>

                      <div className="settings-section">
                        <div className="field">
                          <span>窗口置顶模式</span>
                          <div className="segmented compact">
                            {(["smart-ps-top", "always-on-top", "normal"] as DockMode[]).map((m) => (
                              <button
                                key={m}
                                type="button"
                                className={`seg-btn ${settings.dockMode === m ? "active" : ""}`}
                                onClick={() => persistSettings({ ...settings, dockMode: m }, true)}
                              >
                                {dockLabel(m)}
                              </button>
                            ))}
                          </div>
                        </div>

                        <div className="settings-list">
                          <div className="setting-row">
                            <div className="setting-row-info">
                              <span className="setting-row-title">按比例锁定相对 PS 位置</span>
                              <span className="setting-row-desc">
                                {settings.followPsAnchor && settings.followAnchor
                                  ? `已锁定锚点（X ${(settings.followAnchor.rx * 100).toFixed(0)}% · Y ${(settings.followAnchor.ry * 100).toFixed(0)}%），拖动可微调`
                                  : "像插件一样跟随 PS 移动缩放，不遮挡图层面板"}
                              </span>
                            </div>
                            <div className="row gap-6">
                              {settings.followPsAnchor && (
                                <button
                                  type="button"
                                  className="btn btn-xs btn-tint"
                                  onClick={handleRelockPosition}
                                >
                                  重记位置
                                </button>
                              )}
                              <label className="switch">
                                <input
                                  type="checkbox"
                                  checked={!!settings.followPsAnchor}
                                  onChange={() => handleToggleLockPosition()}
                                />
                                <span className="switch-track" />
                              </label>
                            </div>
                          </div>

                          <div className="setting-row">
                            <div className="setting-row-info">
                              <span className="setting-row-title">自动贴齐 PS 右边缘</span>
                              <span className="setting-row-desc">随 Photoshop 窗口移动/缩放自动贴边对齐</span>
                            </div>
                            <label className="switch">
                              <input
                                type="checkbox"
                                checked={settings.autoSnapPs}
                                onChange={(e) =>
                                  persistSettings(
                                    {
                                      ...settings,
                                      autoSnapPs: e.target.checked,
                                      followPsAnchor: e.target.checked ? false : settings.followPsAnchor
                                    },
                                    true
                                  )
                                }
                              />
                              <span className="switch-track" />
                            </label>
                          </div>

                          <div className="setting-row">
                            <div className="setting-row-info">
                              <span className="setting-row-title">操作后焦点交还 PS</span>
                              <span className="setting-row-desc">提交生成或回贴后自动切回 Photoshop 继续修图</span>
                            </div>
                            <label className="switch">
                              <input
                                type="checkbox"
                                checked={settings.returnFocusToPs}
                                onChange={(e) =>
                                  persistSettings({ ...settings, returnFocusToPs: e.target.checked }, true)
                                }
                              />
                              <span className="switch-track" />
                            </label>
                          </div>
                        </div>
                      </div>
                    </section>
                  )}

                  {/* 1b. Photoshop 启动与画布捕获 */}
                  {(!isWideWorkbench ||
                    settingsNavSection === "all" ||
                    settingsNavSection === "ps") && (
                    <section className="card settings-card">
                      <div className="settings-card-head">
                        <div>
                          <h3 className="settings-card-title">Photoshop 启动与捕获</h3>
                          <p className="settings-card-sub">多版本启动器、自定义脚本与画布抓取规格</p>
                        </div>
                      </div>

                      <div className="settings-section">
                        <div className="settings-list">
                          <div className="setting-row">
                            <div className="setting-row-info">
                              <span className="setting-row-title">打开本工具时自动启动默认 PS</span>
                              <span className="setting-row-desc">
                                默认关闭；开启后启动软件时若 Photoshop 未运行，将自动拉起下方默认版本
                              </span>
                            </div>
                            <label className="switch">
                              <input
                                type="checkbox"
                                checked={!!settings.autoLaunchPs}
                                onChange={(e) =>
                                  persistSettings({ ...settings, autoLaunchPs: e.target.checked }, true)
                                }
                              />
                              <span className="switch-track" />
                            </label>
                          </div>
                        </div>

                        <div className="settings-divider" />

                  <div className="field">
                    <div className="row between gap-6">
                      <span>默认启动的 Photoshop（支持多版本）</span>
                      <div className="row gap-4">
                        <button
                          type="button"
                          className="btn btn-xs"
                          disabled={scanningPs}
                          onClick={() => {
                            void refreshPsInstallations(true);
                          }}
                        >
                          {scanningPs ? "扫描中…" : "↻ 重新扫描"}
                        </button>
                        <button
                          type="button"
                          className="btn btn-xs btn-tint"
                          disabled={launchingPs}
                          onClick={() => {
                            void handleQuickLaunchPs();
                          }}
                        >
                          {launchingPs ? "启动中…" : "▶ 启动"}
                        </button>
                      </div>
                    </div>
                    <select
                      className="input ps-select-full"
                      value={settings.preferredPsPath || ""}
                      onChange={(e) => {
                        void savePsLauncherPath(e.target.value, false);
                      }}
                    >
                      <option value="">
                        {psInstalls.length === 0
                          ? "未自动检测到（请在下方自定义启动地址）"
                          : psInstalls.length === 1
                            ? `自动（${psInstalls[0].label}）`
                            : `每次启动前询问（已检测到 ${psInstalls.length} 个版本）`}
                      </option>
                      {psInstalls.map((item) => (
                        <option key={item.path} value={item.path}>
                          {item.label}
                          {item.source === "custom" ? " [自定义]" : ""} — {item.path}
                        </option>
                      ))}
                    </select>
                  </div>

                  <div className="field">
                    <span>自定义启动地址（支持 .exe / .lnk 快捷方式 / .bat / .cmd 脚本）</span>
                    <div className="ps-custom-input-row">
                      <input
                        className="input flex-1"
                        value={customPsDraft}
                        placeholder="粘贴或浏览选择 Photoshop.exe / 启动脚本..."
                        onChange={(e) => setCustomPsDraft(e.target.value)}
                        onKeyDown={(e) => {
                          if (e.key === "Enter" && customPsDraft.trim()) {
                            e.preventDefault();
                            void savePsLauncherPath(customPsDraft, true).then(() => {
                              setCustomPsDraft("");
                              showToast("已添加自定义启动路径并设为默认", "ok");
                            });
                          }
                        }}
                      />
                      <button
                        type="button"
                        className="btn btn-sm"
                        onClick={() => {
                          void handlePickCustomPsFile(false);
                        }}
                      >
                        浏览…
                      </button>
                      <button
                        type="button"
                        className="btn btn-sm btn-primary"
                        disabled={!customPsDraft.trim()}
                        onClick={() => {
                          void savePsLauncherPath(customPsDraft, true).then(() => {
                            setCustomPsDraft("");
                            showToast("已添加自定义启动路径并设为默认", "ok");
                          });
                        }}
                      >
                        设为默认
                      </button>
                    </div>
                    {(settings.customPsPaths || []).length > 0 && (
                      <div className="ps-custom-list">
                        {(settings.customPsPaths || []).map((p) => {
                          const isDef =
                            (settings.preferredPsPath || "").replace(/\//g, "\\").toLowerCase() ===
                            p.replace(/\//g, "\\").toLowerCase();
                          return (
                            <div key={p} className={`ps-custom-chip ${isDef ? "is-def" : ""}`}>
                              <button
                                type="button"
                                className="ps-custom-pick"
                                title={`点击设为默认：${p}`}
                                onClick={() => {
                                  void savePsLauncherPath(p, false);
                                }}
                              >
                                {isDef && <span className="ps-ltag is-def">默认</span>}
                                <span className="ps-custom-path">{p}</span>
                              </button>
                              <button
                                type="button"
                                className="ps-custom-del"
                                title="移除该自定义路径"
                                onClick={() => {
                                  void removeCustomPsPath(p);
                                }}
                              >
                                ×
                              </button>
                            </div>
                          );
                        })}
                      </div>
                    )}
                  </div>

                  <div className="settings-divider" />

                  <div className="field">
                    <div className="row between gap-6">
                      <span>捕获最大边长</span>
                      <span className="muted-xs">256 – 4096 px</span>
                    </div>
                    <div className="settings-inline-control">
                      <div className="segmented compact flex-1">
                        {[1024, 1536, 2048, 4096].map((edge) => (
                          <button
                            key={edge}
                            type="button"
                            className={`seg-btn ${settings.captureMaxEdge === edge ? "active" : ""}`}
                            onClick={() => persistSettings({ ...settings, captureMaxEdge: edge }, true)}
                          >
                            {edge}
                          </button>
                        ))}
                      </div>
                      <div className="settings-num-unit">
                        <input
                          className="input input-sm"
                          type="number"
                          min={256}
                          max={4096}
                          step={64}
                          value={settings.captureMaxEdge}
                          onChange={(e) => {
                            const v = Number(e.target.value);
                            setSettings((prev) =>
                              prev
                                ? {
                                    ...prev,
                                    captureMaxEdge: Number.isFinite(v) ? Math.round(v) : 0
                                  }
                                : prev
                            );
                          }}
                          onBlur={(e) => {
                            const raw = Number(e.target.value);
                            const clamped =
                              Number.isFinite(raw) && raw > 0
                                ? Math.max(256, Math.min(4096, Math.round(raw)))
                                : 1536;
                            persistSettings({ ...settings, captureMaxEdge: clamped }, true);
                          }}
                        />
                        <span>px</span>
                      </div>
                    </div>
                  </div>

                  <div className="field">
                    <div className="row between gap-6">
                      <span>默认选区上下文扩边比例</span>
                      <span className="muted-xs">0 – 60%</span>
                    </div>
                    <div className="settings-inline-control">
                      <div className="mini-pills flex-1">
                        {[0, 15, 25, 40].map((pct) => (
                          <button
                            key={pct}
                            type="button"
                            className={`mini-pill ${(settings.contextPaddingPct ?? 0) === pct ? "active" : ""}`}
                            onClick={() => applyContextPaddingPct(pct)}
                          >
                            {pct}%
                          </button>
                        ))}
                      </div>
                      <div className="settings-num-unit">
                        <input
                          className="input input-sm"
                          type="number"
                          min={0}
                          max={60}
                          step={1}
                          value={settings.contextPaddingPct ?? 0}
                          onChange={(e) => {
                            const v = Number(e.target.value);
                            setSettings((prev) =>
                              prev
                                ? {
                                    ...prev,
                                    contextPaddingPct: Number.isFinite(v)
                                      ? Math.max(0, Math.min(60, Math.round(v)))
                                      : 0
                                  }
                                : prev
                            );
                          }}
                          onBlur={(e) => {
                            const raw = Number(e.target.value);
                            const clamped = Number.isFinite(raw)
                              ? Math.max(0, Math.min(60, Math.round(raw)))
                              : 0;
                            applyContextPaddingPct(clamped);
                          }}
                        />
                        <span>%</span>
                      </div>
                    </div>
                  </div>

                  <div className="setting-row">
                    <div className="setting-row-info">
                      <span className="setting-row-title">回贴时自动按选区添加非破坏性图层蒙版</span>
                      <span className="setting-row-desc">
                        默认开启；回贴选区图时自动隐藏扩边上下文并按选区羽化边缘
                      </span>
                    </div>
                    <label className="switch">
                      <input
                        type="checkbox"
                        checked={settings.autoApplySelectionMask ?? true}
                        onChange={(e) => applySelectionMaskSetting(e.target.checked)}
                      />
                      <span className="switch-track" />
                    </label>
                  </div>

                  <div className="setting-row">
                    <div className="setting-row-info">
                      <span className="setting-row-title">默认图层蒙版羽化像素</span>
                      <span className="setting-row-desc">选区蒙版的边缘羽化宽度，范围 0–64 px（默认 8 px）</span>
                    </div>
                    <div className="settings-num-unit">
                      <input
                        className="input input-sm"
                        type="number"
                        min={0}
                        max={64}
                        step={1}
                        value={settings.maskFeatherPx ?? 8}
                        onChange={(e) => {
                          const v = Number(e.target.value);
                          setSettings((prev) =>
                            prev
                              ? {
                                  ...prev,
                                  maskFeatherPx: Number.isFinite(v)
                                    ? Math.max(0, Math.min(64, Math.round(v)))
                                    : 8
                                }
                              : prev
                          );
                        }}
                        onBlur={(e) => {
                          const raw = Number(e.target.value);
                          const clamped = Number.isFinite(raw)
                            ? Math.max(0, Math.min(64, Math.round(raw)))
                            : 8;
                          applyMaskFeatherPx(clamped);
                        }}
                      />
                      <span>px</span>
                    </div>
                  </div>

                  <div className="setting-row setting-row-plain">
                    <div className="setting-row-info">
                      <span className="setting-row-title">整图上传体积上限</span>
                      <span className="setting-row-desc">默认 128 MB（4K 画布约 67 MB，超大画布可调高）</span>
                    </div>
                    <div className="settings-num-unit">
                      <input
                        className="input input-sm"
                        type="number"
                        min={16}
                        max={2048}
                        step={16}
                        value={settings.captureUploadLimitMb ?? 128}
                        onChange={(e) => {
                          const v = Number(e.target.value);
                          setSettings((prev) =>
                            prev
                              ? {
                                  ...prev,
                                  captureUploadLimitMb: Number.isFinite(v) ? Math.round(v) : 0
                                }
                              : prev
                          );
                        }}
                        onBlur={(e) => {
                          const raw = Number(e.target.value);
                          const clamped =
                            Number.isFinite(raw) && raw > 0
                              ? Math.max(16, Math.min(2048, Math.round(raw)))
                              : 128;
                          persistSettings({ ...settings, captureUploadLimitMb: clamped }, true);
                        }}
                      />
                      <span>MB</span>
                    </div>
                  </div>

                  <div className="setting-row">
                    <div className="setting-row-info">
                      <span className="setting-row-title">选区变化后自动预捕获</span>
                      <span className="setting-row-desc">
                        默认关闭；开启后在 Photoshop 框选并停顿 0.4 秒即自动静默捕获，无需手动点捕获
                      </span>
                    </div>
                    <label className="switch">
                      <input
                        type="checkbox"
                        checked={!!settings.autoCaptureOnSelection}
                        onChange={(e) =>
                          persistSettings(
                            { ...settings, autoCaptureOnSelection: e.target.checked },
                            true
                          )
                        }
                      />
                      <span className="switch-track" />
                    </label>
                  </div>
                </div>
              </section>
                  )}

              {/* 2. 存储与备份 */}
              {(!isWideWorkbench ||
                settingsNavSection === "all" ||
                settingsNavSection === "storage") && (
              <section className="card settings-card">
                <div className="settings-card-head">
                  <div>
                    <h3 className="settings-card-title">存储与备份</h3>
                    <p className="settings-card-sub">配置数据（DPAPI 加密）与大图缓存目录分离落盘</p>
                  </div>
                  <div className="row gap-4">
                    <button
                      type="button"
                      className="btn btn-xs btn-tint"
                      title="导出便携 API 配置文件（JSON），方便迁移到其他电脑导入"
                      onClick={handleExportApiConfig}
                    >
                      导出 API
                    </button>
                    <button
                      type="button"
                      className="btn btn-xs"
                      title="导入便携 API 配置文件并自动加密保存到本机"
                      onClick={handleImportApiConfig}
                    >
                      导入 API
                    </button>
                  </div>
                </div>

                <div className="settings-section">
                  <div className="field">
                    <div className="row between gap-6">
                      <span>软件数据目录（设置、历史、预设、日志）</span>
                      {appDataInfo && !appDataInfo.isDefault && (
                        <button
                          type="button"
                          className="link-btn"
                          onClick={async () => {
                            try {
                              const info = await api.changeDataDir(appDataInfo.defaultDir);
                              setAppDataInfo(info);
                              showToast("已切回默认软件数据目录", "ok");
                            } catch (e) {
                              showToast(`切回默认目录失败: ${String(e)}`, "err");
                            }
                          }}
                        >
                          恢复默认
                        </button>
                      )}
                    </div>
                    <div className="row gap-6">
                      <input
                        className="input input-sm flex-1 mono-input"
                        value={appDataInfo?.dataDir || "正在读取..."}
                        readOnly
                        title={appDataInfo?.dataDir || ""}
                      />
                      <button type="button" className="btn btn-xs" onClick={handleOpenDataDir}>
                        打开
                      </button>
                      <button
                        type="button"
                        className="btn btn-xs btn-primary"
                        onClick={handleChangeDataDir}
                      >
                        更改
                      </button>
                    </div>
                  </div>

                  <div className="field">
                    <span>图片保存目录（按 日期/原图名 归档，含 .cache 缓存）</span>
                    <div className="row gap-6">
                      <input
                        className="input input-sm flex-1 mono-input"
                        value={backupDirDraft}
                        onChange={(e) => setBackupDirDraft(e.target.value)}
                        onBlur={() => {
                          const trimmed = backupDirDraft.trim();
                          if (trimmed !== settings.backupDir) {
                            persistSettings({ ...settings, backupDir: trimmed }, true);
                          }
                        }}
                        onKeyDown={(e) => {
                          if (e.key === "Enter") {
                            const trimmed = backupDirDraft.trim();
                            if (trimmed !== settings.backupDir) {
                              persistSettings({ ...settings, backupDir: trimmed }, true);
                            }
                          }
                        }}
                        placeholder="例如 D:\\Canvas Bridge PS\\Images"
                        title={backupDirDraft}
                      />
                      <button
                        type="button"
                        className="btn btn-xs"
                        onClick={async () => {
                          try {
                            await api.openBackupDir();
                          } catch (e) {
                            showToast(String(e), "err");
                          }
                        }}
                      >
                        打开
                      </button>
                      <button
                        type="button"
                        className="btn btn-xs btn-primary"
                        onClick={handleChangeBackupDir}
                      >
                        更改
                      </button>
                    </div>
                  </div>

                  <div className="settings-divider" />

                  <div className="settings-list">
                    <div className="setting-row">
                      <div className="setting-row-info">
                        <span className="setting-row-title">备份完整画布原图</span>
                        <span className="setting-row-desc">保存整张原始画布（000_原图.png），生成图按 001_模型名_2K.png 序号归档</span>
                      </div>
                      <label className="switch">
                        <input
                          type="checkbox"
                          checked={settings.backupOriginal}
                          onChange={(e) =>
                            persistSettings({ ...settings, backupOriginal: e.target.checked }, true)
                          }
                        />
                        <span className="switch-track" />
                      </label>
                    </div>

                    <div className="setting-row">
                      <div className="setting-row-info">
                        <span className="setting-row-title">保存 AI 生成图与任务参数</span>
                        <span className="setting-row-desc">归档生成图及提示词 / 模型 JSON 记录</span>
                      </div>
                      <label className="switch">
                        <input
                          type="checkbox"
                          checked={settings.saveAiImages}
                          onChange={(e) =>
                            persistSettings({ ...settings, saveAiImages: e.target.checked }, true)
                          }
                        />
                        <span className="switch-track" />
                      </label>
                    </div>

                    {settings.saveAiImages && (
                      <div className="setting-row">
                        <div className="setting-row-info">
                          <span className="setting-row-title">保存选区裁剪输入图</span>
                          <span className="setting-row-desc">
                            默认关闭；开启后会在每张生成图旁同序号留存对应裁剪图（如 001_模型_2K_选区.png）
                          </span>
                        </div>
                        <label className="switch">
                          <input
                            type="checkbox"
                            checked={!!settings.saveSelectionCrop}
                            onChange={(e) =>
                              persistSettings(
                                { ...settings, saveSelectionCrop: e.target.checked },
                                true
                              )
                            }
                          />
                          <span className="switch-track" />
                        </label>
                      </div>
                    )}
                  </div>

                  {settings.saveAiImages && (
                    <div className="field">
                      <span>同原图生图保留策略</span>
                      <div className="segmented compact">
                        <button
                          type="button"
                          className={`seg-btn ${!settings.keepPlacedOnly && !settings.keepLatestOnly ? "active" : ""}`}
                          onClick={() =>
                            persistSettings(
                              { ...settings, keepPlacedOnly: false, keepLatestOnly: false },
                              true
                            )
                          }
                        >
                          全部轮次
                        </button>
                        <button
                          type="button"
                          className={`seg-btn ${!settings.keepPlacedOnly && settings.keepLatestOnly ? "active" : ""}`}
                          onClick={() =>
                            persistSettings(
                              { ...settings, keepPlacedOnly: false, keepLatestOnly: true },
                              true
                            )
                          }
                        >
                          仅最近一轮
                        </button>
                        <button
                          type="button"
                          className={`seg-btn ${settings.keepPlacedOnly ? "active" : ""}`}
                          onClick={() =>
                            persistSettings(
                              { ...settings, keepPlacedOnly: true, keepLatestOnly: false },
                              true
                            )
                          }
                        >
                          仅已回贴 PS
                        </button>
                      </div>
                    </div>
                  )}

                  <div className="settings-divider" />

                  <div className="settings-list">
                    <div className="setting-row">
                      <div className="setting-row-info">
                        <span className="setting-row-title">自动清理过期备份数据</span>
                        <span className="setting-row-desc">
                          每次启动自动删除超过保留天数的日期文件夹（已收藏任务目录自动跳过保护）
                        </span>
                      </div>
                      <label className="switch">
                        <input
                          type="checkbox"
                          checked={settings.autoCleanupEnabled !== false}
                          onChange={(e) =>
                            persistSettings(
                              { ...settings, autoCleanupEnabled: e.target.checked },
                              true
                            )
                          }
                        />
                        <span className="switch-track" />
                      </label>
                    </div>
                  </div>

                  {settings.autoCleanupEnabled !== false && (
                    <div className="field">
                      <div className="row between gap-6">
                        <span>备份保留天数</span>
                        <button
                          type="button"
                          className="link-btn"
                          disabled={cleaningBackup}
                          title="按当前保留天数立即扫描并清理已过期的日期备份目录"
                          onClick={async () => {
                            setCleaningBackup(true);
                            try {
                              const days = settings.autoCleanupDays ?? 30;
                              const res = await api.cleanupExpiredBackups(days);
                              if (res.removedFolders === 0 && res.removedFiles === 0) {
                                showToast(
                                  `暂无超过 ${days} 天的过期备份目录`,
                                  "info",
                                  undefined,
                                  false
                                );
                              } else {
                                const mb = (res.freedBytes / (1024 * 1024)).toFixed(2);
                                showToast(
                                  `已清理 ${res.removedFolders} 个目录 / ${res.removedFiles} 个文件（释放 ${mb} MB${res.skippedFavoriteFolders > 0 ? `，保护收藏 ${res.skippedFavoriteFolders} 项` : ""}）`,
                                  "ok",
                                  undefined,
                                  false
                                );
                              }
                            } catch (e) {
                              showToast(`清理失败: ${String(e)}`, "err");
                            } finally {
                              setCleaningBackup(false);
                            }
                          }}
                        >
                          {cleaningBackup ? "清理中…" : "立即清理过期数据"}
                        </button>
                      </div>
                      <div className="settings-inline-control">
                        <div className="segmented compact flex-1">
                          {[7, 15, 30, 90].map((d) => (
                            <button
                              key={d}
                              type="button"
                              className={`seg-btn ${(settings.autoCleanupDays ?? 30) === d ? "active" : ""}`}
                              onClick={() =>
                                persistSettings({ ...settings, autoCleanupDays: d }, true)
                              }
                            >
                              {d}天
                            </button>
                          ))}
                        </div>
                        <div className="settings-num-unit">
                          <input
                            className="input input-sm"
                            type="number"
                            min={1}
                            max={3650}
                            value={settings.autoCleanupDays ?? 30}
                            onChange={(e) => {
                              const v = Number(e.target.value);
                              setSettings((prev) =>
                                prev
                                  ? {
                                      ...prev,
                                      autoCleanupDays: Number.isFinite(v) ? Math.round(v) : 30
                                    }
                                  : prev
                              );
                            }}
                            onBlur={(e) => {
                              const raw = Number(e.target.value);
                              const clamped =
                                Number.isFinite(raw) && raw > 0
                                  ? Math.max(1, Math.min(3650, Math.round(raw)))
                                  : 30;
                              persistSettings({ ...settings, autoCleanupDays: clamped }, true);
                            }}
                          />
                          <span>天</span>
                        </div>
                      </div>
                    </div>
                  )}
                </div>
              </section>
              )}
            </div>

            {/* 右列：Photoshop 桥接 + 更新与关于 */}
            <div className="settings-col">
              {/* 3. Photoshop 桥接 */}
              {(!isWideWorkbench ||
                settingsNavSection === "all" ||
                settingsNavSection === "bridge") && (
              <section className="card settings-card">
                <div className="settings-card-head">
                  <div>
                    <h3 className="settings-card-title">Photoshop 桥接</h3>
                    <p className="settings-card-sub">内置 UXP 插件管理与本机通信状态</p>
                  </div>
                  <span className={`tag ${bridge.connected ? "tag-accent" : "tag-cancelled"}`}>
                    {bridge.connected ? "● 已连接" : "○ 未连接"}
                  </span>
                </div>

                <div className="settings-section">
                  <div className="settings-kv-grid">
                    <div className="settings-kv-item">
                      <span className="settings-kv-label">桥接插件</span>
                      <strong className="settings-kv-val">
                        {pluginStatus
                          ? pluginStatus.installed
                            ? `v${pluginStatus.installedVersion}${pluginStatus.needsUpdate ? "（可更新）" : ""}`
                            : `未安装（内置 v${pluginStatus.version}）`
                          : "检测中…"}
                      </strong>
                    </div>
                    <div className="settings-kv-item">
                      <span className="settings-kv-label">本机端口</span>
                      <strong className="settings-kv-val mono-text">127.0.0.1:{bridge.port}</strong>
                    </div>
                    <div className="settings-kv-item">
                      <span className="settings-kv-label">PS 主窗口</span>
                      <strong className="settings-kv-val">
                        {bridge.psWindowFound ? "已检测到运行" : "未运行"}
                      </strong>
                    </div>
                    <div className="settings-kv-item">
                      <span className="settings-kv-label">安装目标</span>
                      <strong
                        className="settings-kv-val"
                        title={
                          settings.customUxpDir ||
                          pluginStatus?.targets?.join("；") ||
                          "%APPDATA%\\Adobe\\UXP"
                        }
                      >
                        {settings.customUxpDir ? "手动目录" : "自动探测"}
                        {settings.customUxpDir && (
                          <button
                            type="button"
                            className="link-btn ml-4"
                            onClick={handleClearCustomUxpDir}
                          >
                            清除
                          </button>
                        )}
                      </strong>
                    </div>
                  </div>

                  {bridge.bindError && <div className="task-error">{bridge.bindError}</div>}

                  <div className="settings-action-bar">
                    <button
                      type="button"
                      className="btn btn-xs btn-primary"
                      disabled={installingPlugin}
                      onClick={handleInstallPlugin}
                    >
                      {installingPlugin
                        ? "安装中…"
                        : pluginStatus?.installed && !pluginStatus?.needsUpdate
                          ? "重新安装插件"
                          : "一键安装插件"}
                    </button>
                    <button
                      type="button"
                      className="btn btn-xs"
                      disabled={installingPlugin}
                      title="自动探测找不到 Photoshop 时，手动选择 Photoshop 根目录或 Adobe\\UXP 目录"
                      onClick={handlePickUxpDir}
                    >
                      手动目录
                    </button>
                    <button
                      type="button"
                      className="btn btn-xs"
                      onClick={async () => {
                        try {
                          const [st] = await Promise.all([
                            api.getBridgeStatus(),
                            refreshPluginStatus()
                          ]);
                          setBridge(st);
                        } catch (e) {
                          showToast(String(e), "err");
                        }
                      }}
                    >
                      刷新状态
                    </button>
                    <button
                      type="button"
                      className="btn btn-xs btn-ghost"
                      disabled={resettingBridge}
                      onClick={handleResetBridge}
                    >
                      {resettingBridge ? "重置中…" : "重置桥接"}
                    </button>
                  </div>

                  <p className="settings-footnote">
                    支持 Photoshop 2025 (26.0)+（需保留 UXP 运行时）。安装后请重启 PS，在菜单「增效工具 → Canvas Bridge 桥接器」中打开面板。
                  </p>
                </div>
              </section>
              )}

              {/* 4. 网络代理、软件更新与官网 */}
              {(!isWideWorkbench ||
                settingsNavSection === "all" ||
                settingsNavSection === "network") && (
              <section className="card settings-card">
                <div className="settings-card-head">
                  <div>
                    <h3 className="settings-card-title">
                      网络与更新 <span className="settings-ver-badge">v{appVersion}</span>
                    </h3>
                    <p className="settings-card-sub">
                      {updateStatusHint ||
                        (availableUpdate ? `发现新版本 v${availableUpdate.version}` : "实时跟随系统代理 · 双源签名安全升级")}
                      {settings.lastUpdateCheckAt
                        ? ` · 上次检查 ${formatPromptHistoryTime(settings.lastUpdateCheckAt)}`
                        : ""}
                    </p>
                  </div>
                  <button
                    type="button"
                    className="btn btn-xs btn-primary"
                    disabled={checkingUpdate}
                    onClick={() => handleCheckUpdate()}
                  >
                    {checkingUpdate ? "检查中…" : "检查更新"}
                  </button>
                </div>

                <div className="settings-section">
                  <div className="field">
                    <div className="row between gap-6">
                      <span>网络代理（支持实时切换，无需重启）</span>
                      <button
                        type="button"
                        className="link-btn"
                        title="重新读取当前 Windows 系统代理状态"
                        onClick={refreshProxyStatus}
                      >
                        重新检测
                      </button>
                    </div>
                    <div className="segmented compact">
                      {(
                        [
                          { id: "system", label: "跟随系统代理" },
                          { id: "direct", label: "直连" },
                          { id: "custom", label: "自定义代理" }
                        ] as Array<{ id: ProxyMode; label: string }>
                      ).map((item) => (
                        <button
                          key={item.id}
                          type="button"
                          className={`seg-btn ${(settings.proxyMode || "system") === item.id ? "active" : ""}`}
                          onClick={async () => {
                            await persistSettings({ ...settings, proxyMode: item.id }, true);
                            refreshProxyStatus();
                          }}
                        >
                          {item.label}
                        </button>
                      ))}
                    </div>
                    {(settings.proxyMode || "system") === "custom" && (
                      <div className="row gap-6">
                        <input
                          className="input input-sm flex-1 mono-input"
                          value={proxyUrlDraft}
                          onChange={(e) => setProxyUrlDraft(e.target.value)}
                          onBlur={async () => {
                            const trimmed = proxyUrlDraft.trim();
                            if (trimmed !== (settings.proxyUrl || "")) {
                              await persistSettings({ ...settings, proxyUrl: trimmed }, true);
                              refreshProxyStatus();
                            }
                          }}
                          onKeyDown={async (e) => {
                            if (e.key === "Enter") {
                              const trimmed = proxyUrlDraft.trim();
                              if (trimmed !== (settings.proxyUrl || "")) {
                                await persistSettings({ ...settings, proxyUrl: trimmed }, true);
                                refreshProxyStatus();
                              }
                            }
                          }}
                          placeholder="http://127.0.0.1:7897 或 socks5://127.0.0.1:7890"
                        />
                      </div>
                    )}
                    <div className="setting-row-desc">
                      当前通道：{proxyStatus
                        ? proxyStatus.effectiveProxy
                          ? `${proxyStatus.source}（${proxyStatus.effectiveProxy}）`
                          : proxyStatus.source
                        : "检测中…"}
                      {" · SD WebUI / PS 桥接始终直连"}
                    </div>
                  </div>

                  <div className="settings-divider" />

                  <div className="field">
                    <span>更新源</span>
                    <div className="segmented compact">
                      {(
                        [
                          { id: "auto", label: "自动（Gitee 优先）" },
                          { id: "gitee", label: "Gitee 国内" },
                          { id: "github", label: "GitHub" }
                        ] as Array<{ id: UpdateSource; label: string }>
                      ).map((item) => (
                        <button
                          key={item.id}
                          type="button"
                          className={`seg-btn ${(settings.updateSource || "auto") === item.id ? "active" : ""}`}
                          onClick={() =>
                            persistSettings({ ...settings, updateSource: item.id }, true)
                          }
                        >
                          {item.label}
                        </button>
                      ))}
                    </div>
                  </div>

                  <div className="settings-list">
                    <div className="setting-row">
                      <div className="setting-row-info">
                        <span className="setting-row-title">启动时自动检查新版本</span>
                        <span className="setting-row-desc">内置 minisign 公钥签名校验，防篡改升级</span>
                      </div>
                      <label className="switch">
                        <input
                          type="checkbox"
                          checked={settings.autoCheckUpdate !== false}
                          onChange={(e) =>
                            persistSettings({ ...settings, autoCheckUpdate: e.target.checked }, true)
                          }
                        />
                        <span className="switch-track" />
                      </label>
                    </div>
                  </div>

                  {settings.skippedUpdateVersion && (
                    <div className="setting-row setting-row-plain">
                      <span className="muted-xs">已跳过版本：v{settings.skippedUpdateVersion}</span>
                      <button
                        type="button"
                        className="link-btn"
                        onClick={() =>
                          persistSettings({ ...settings, skippedUpdateVersion: "" }, true)
                        }
                      >
                        取消跳过
                      </button>
                    </div>
                  )}

                  <div className="settings-divider" />

                  <div className="row between wrap gap-6">
                    <span className="muted-xs">产品官网与镜像下载</span>
                    <div className="row gap-6">
                      <button
                        type="button"
                        className="btn btn-xs btn-tint"
                        title={`打开国内镜像官网：${SITE_URL_CN}`}
                        onClick={() => handleOpenWebsite(SITE_URL_CN)}
                      >
                        🌐 国内镜像站 ↗
                      </button>
                      <button
                        type="button"
                        className="btn btn-xs"
                        title={`打开官网：${SITE_URL_GLOBAL}`}
                        onClick={() => handleOpenWebsite(SITE_URL_GLOBAL)}
                      >
                        官网 ↗
                      </button>
                    </div>
                  </div>
                </div>
              </section>
              )}
            </div>
              </div>
            </div>
          </div>
        )}
      </main>

      {/* Bottom Slim Status Bar: Always-visible Version (Click to Check Update) + Dual Site Links */}
      <footer className="app-statusbar">
        <button
          type="button"
          className={`statusbar-ver ${availableUpdate ? "has-update" : ""}`}
          disabled={checkingUpdate}
          title={
            availableUpdate
              ? `发现新版本 v${availableUpdate.version}，点击立即查看并升级`
              : `当前版本 v${appVersion}，点击检查更新`
          }
          onClick={() => {
            if (availableUpdate) {
              setUpdateModalOpen(true);
            } else {
              handleCheckUpdate();
            }
          }}
        >
          <span className={`statusbar-dot ${availableUpdate ? "update" : ""}`} />
          <span>
            {checkingUpdate
              ? `v${appVersion} · 检查更新中…`
              : availableUpdate
                ? `v${appVersion} → v${availableUpdate.version} 可更新`
                : `v${appVersion} · 检查更新`}
          </span>
        </button>
        <div className="statusbar-links">
          <button
            type="button"
            className="statusbar-link"
            title={`打开国内镜像站：${SITE_URL_CN}`}
            onClick={() => handleOpenWebsite(SITE_URL_CN)}
          >
            🌐 国内镜像站
          </button>
          <span className="statusbar-sep">·</span>
          <button
            type="button"
            className="statusbar-link"
            title={`打开官网：${SITE_URL_GLOBAL}`}
            onClick={() => handleOpenWebsite(SITE_URL_GLOBAL)}
          >
            官网
          </button>
          <span className="statusbar-sep">·</span>
          <button
            type="button"
            className="statusbar-link"
            title={`打开 GitHub 开源仓库：${GITHUB_REPO_URL}`}
            onClick={() => handleOpenWebsite(GITHUB_REPO_URL)}
          >
            <svg width="11" height="11" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
              <path d="M12 2C6.477 2 2 6.484 2 12.017c0 4.425 2.865 8.18 6.839 9.504.5.092.682-.217.682-.483 0-.237-.008-.868-.013-1.703-2.782.605-3.369-1.343-3.369-1.343-.454-1.158-1.11-1.466-1.11-1.466-.908-.62.069-.608.069-.608 1.003.07 1.53 1.032 1.53 1.032.892 1.53 2.341 1.088 2.91.832.092-.647.35-1.088.636-1.338-2.22-.253-4.555-1.113-4.555-4.951 0-1.093.39-1.988 1.029-2.688-.103-.253-.446-1.272.098-2.65 0 0 .84-.27 2.75 1.026A9.564 9.564 0 0 1 12 6.844a9.59 9.59 0 0 1 2.504.337c1.909-1.296 2.747-1.027 2.747-1.027.546 1.379.202 2.398.1 2.651.64.7 1.028 1.595 1.028 2.688 0 3.848-2.339 4.695-4.566 4.943.359.309.678.92.678 1.855 0 1.338-.012 2.419-.012 2.747 0 .268.18.58.688.482A10.02 10.02 0 0 0 22 12.017C22 6.484 17.522 2 12 2z" />
            </svg>
            GitHub ↗
          </button>
        </div>
      </footer>

      {toast && <div className={`toast toast-${toast.tone}`}>{toast.text}</div>}

      {multiModelOpen && settings && activeProfile && (
        <div
          className="modal-overlay"
          onMouseDown={() => setMultiModelOpen(false)}
        >
          <div className="modal-sheet slot-sheet" onMouseDown={(e) => e.stopPropagation()}>
            <div className="modal-head">
              <div>
                <strong>按张分配模型</strong>
                <span className="muted-inline">每张可独立选供应商与模型</span>
              </div>
              <div className="row gap-6">
                <button
                  type="button"
                  className="btn btn-xs"
                  title="全部跟随顶部当前生图供应商与模型"
                  onClick={() => setSlotSelections(Array.from({ length: count }, () => null))}
                >
                  全部跟随
                </button>
                <button
                  type="button"
                  className="btn btn-sm btn-ghost"
                  onClick={() => setMultiModelOpen(false)}
                >
                  关闭
                </button>
              </div>
            </div>

            <div className="slot-table">
              {Array.from({ length: count }).map((_, idx) => {
                const eff = getEffectiveSlot(idx);
                const slotProf =
                  settings.profiles.find((p) => p.id === eff.profileId) || activeProfile;
                const overridden = !!slotSelections[idx];
                return (
                  <div key={idx} className={`slot-table-row ${overridden ? "overridden" : ""}`}>
                    <span className="slot-index">第{idx + 1}张</span>
                    <ProviderSelect
                      profiles={imageProfiles}
                      activeId={eff.profileId}
                      onSelect={(pid) => {
                        const p = settings.profiles.find((x) => x.id === pid);
                        if (!p) return;
                        const m = pickDefaultImageModel(p);
                        updateSlotSelection(idx, { profileId: pid, model: m });
                      }}
                      onManage={() => {
                        setMultiModelOpen(false);
                        setTab("suppliers");
                      }}
                    />
                    <ModelPicker
                      key={`${idx}-${eff.profileId}`}
                      slotVariant
                      placeholder="选择模型..."
                      selectedModel={eff.model}
                      enabledModels={slotProf?.enabledImageModels}
                      customModels={slotProf?.customModels}
                      imageModels={slotProf?.imageModels || []}
                      allModels={slotProf?.allModels || []}
                      loading={!!slotProf && busyModelIds.includes(slotProf.id)}
                      onSelect={(m) =>
                        updateSlotSelection(idx, { profileId: eff.profileId, model: m })
                      }
                      onManualAdd={(m) => {
                        if (slotProf) {
                          handleAddManualModel(slotProf.id, m, "image", false);
                        }
                        updateSlotSelection(idx, { profileId: eff.profileId, model: m });
                      }}
                      onRefresh={() => handleRefreshModels(slotProf || undefined)}
                    />
                    {overridden ? (
                      <button
                        type="button"
                        className="slot-reset"
                        title="恢复跟随当前生图供应商与模型"
                        onClick={() => updateSlotSelection(idx, null)}
                      >
                        ×
                      </button>
                    ) : (
                      <span className="slot-follow" title="跟随工作台当前生图供应商与模型">
                        跟随
                      </span>
                    )}
                  </div>
                );
              })}
            </div>

            <div className="slot-tip">未单独设置的行会跟随顶部当前生图供应商与模型。</div>
          </div>
        </div>
      )}

      {confirmClearPromptOpen && (
        <div
          className="modal-overlay modal-overlay-top"
          onMouseDown={() => setConfirmClearPromptOpen(false)}
          onKeyDown={(e) => {
            if (e.key === "Escape") setConfirmClearPromptOpen(false);
          }}
        >
          <div className="modal-sheet confirm-sheet" onMouseDown={(e) => e.stopPropagation()}>
            <div className="modal-head">
              <strong>确认清空提示词？</strong>
              <button
                type="button"
                className="btn btn-xs btn-ghost"
                onClick={() => setConfirmClearPromptOpen(false)}
              >
                ×
              </button>
            </div>
            <p className="confirm-desc">
              当前输入框中有 {prompt.trim().length} 字提示词，清空后将无法撤销：
            </p>
            <div className="confirm-prompt-preview">{prompt}</div>
            <div className="row end gap-6">
              <button
                type="button"
                className="btn btn-sm"
                onClick={() => setConfirmClearPromptOpen(false)}
              >
                取消
              </button>
              <button
                type="button"
                className="btn btn-sm btn-danger"
                autoFocus
                onClick={() => {
                  setPrompt("");
                  setConfirmClearPromptOpen(false);
                }}
              >
                确认清空
              </button>
            </div>
          </div>
        </div>
      )}

      {confirmClearPromptHistoryOpen && (
        <div
          className="modal-overlay modal-overlay-top"
          onMouseDown={() => setConfirmClearPromptHistoryOpen(false)}
          onKeyDown={(e) => {
            if (e.key === "Escape") setConfirmClearPromptHistoryOpen(false);
          }}
        >
          <div className="modal-sheet confirm-sheet" onMouseDown={(e) => e.stopPropagation()}>
            <div className="modal-head">
              <strong>确认清空全部历史提示词？</strong>
              <button
                type="button"
                className="btn btn-xs btn-ghost"
                onClick={() => setConfirmClearPromptHistoryOpen(false)}
              >
                ×
              </button>
            </div>
            <p className="confirm-desc">
              当前共保存了 {promptHistory.length} 条历史提示词，清空后将无法恢复（生成记录与收藏不受影响）。
            </p>
            <div className="row end gap-6">
              <button
                type="button"
                className="btn btn-sm"
                onClick={() => setConfirmClearPromptHistoryOpen(false)}
              >
                取消
              </button>
              <button
                type="button"
                className="btn btn-sm btn-danger"
                autoFocus
                onClick={async () => {
                  setConfirmClearPromptHistoryOpen(false);
                  await handleClearPromptHistory();
                }}
              >
                确认清空
              </button>
            </div>
          </div>
        </div>
      )}

      <MultiCompareModal
        open={!!overviewTask}
        results={overviewTask?.results || []}
        originalUrl={originalUrlForTask(overviewTask)}
        modelSummary={overviewTask?.model || ""}
        onView={(img) => {
          const task = overviewTask;
          setOverviewTask(null);
          if (task) setCompareState({ open: true, image: img, task });
        }}
        onPlace={(img) => {
          if (overviewTask) handlePlace(overviewTask, img);
        }}
        onClose={() => setOverviewTask(null)}
      />

      <CompareModal
        open={compareState.open}
        generated={compareState.image}
        generatedFullUrl={
          compareState.image ? fullImagePreviews[compareState.image.id] || null : null
        }
        results={compareState.task?.results || []}
        originalUrl={originalUrlForTask(compareState.task)}
        modelName={compareState.image?.model || compareState.task?.model || ""}
        bounds={compareState.task?.captureBounds ?? null}
        defaultFitMode={compareState.task?.fitMode || fitMode}
        onSwitchImage={(img) =>
          setCompareState((prev) => (prev.task ? { ...prev, image: img } : prev))
        }
        onPlace={(fm, keepAspect) => {
          if (compareState.task && compareState.image) {
            handlePlace(compareState.task, compareState.image, fm, keepAspect);
          }
        }}
        onClose={() => setCompareState({ open: false, image: null, task: null })}
      />
      <ComfyWorkflowModal
        openModal={comfyModalOpen}
        workflows={comfyWorkflows}
        activeWorkflowName={selectedModel}
        profile={activeProfile?.protocol === "comfy-ui" ? activeProfile : null}
        catalog={comfyCatalog}
        onClose={() => setComfyModalOpen(false)}
        onWorkflowsChanged={(list, selectName) => {
          setComfyWorkflows(list);
          if (selectName !== undefined && activeProfile?.protocol === "comfy-ui") {
            setSelectedModel(selectName);
          }
          if (settings) {
            const wfNames = list.map((w) => w.name);
            const hasComfyProfile = settings.profiles.some((p) => p.protocol === "comfy-ui");
            if (hasComfyProfile) {
              const nextProfiles = settings.profiles.map((p) =>
                p.protocol === "comfy-ui"
                  ? {
                      ...p,
                      imageModels: wfNames,
                      allModels: wfNames,
                      defaultModel:
                        selectName !== undefined
                          ? selectName
                          : wfNames.includes(p.defaultModel)
                            ? p.defaultModel
                            : wfNames[0] || ""
                    }
                  : p
              );
              void persistSettings({ ...settings, profiles: nextProfiles }, true);
            }
          }
        }}
        onToast={(msg, tone) => showToast(msg, tone)}
      />
      <UpdateModal
        open={updateModalOpen}
        metadata={availableUpdate}
        onSkip={handleSkipUpdateVersion}
        onClose={() => setUpdateModalOpen(false)}
      />
    </div>
  );
};

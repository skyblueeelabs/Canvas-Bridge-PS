import React, { useEffect, useMemo, useRef, useState } from "react";
import { api } from "../api";
import { normalizeManualModelId } from "../constants/runninghubModels";
import {
  PROVIDER_TEMPLATES,
  suggestInstanceName,
  templateAsPreviewProfile,
  type ProviderTemplate
} from "../constants/providerTemplates";
import type { ProviderBalance, ProviderProfile, ProviderProtocol } from "../types";
import { ModelManagerModal } from "./ModelManagerModal";
import { ModelPicker } from "./ModelPicker";
import {
  ProviderIcon,
  hostOf,
  isLocalEngineProtocol,
  localEngineLabel,
  resolveBrandTag,
  supplierAdaptationNote
} from "./ProviderSelect";

function uniqueStrings(list: string[]): string[] {
  const seen = new Set<string>();
  const out: string[] = [];
  for (const item of list) {
    const clean = item.trim();
    if (!clean || seen.has(clean)) continue;
    seen.add(clean);
    out.push(clean);
  }
  return out;
}

function cloneProfile(p: ProviderProfile): ProviderProfile {
  return {
    ...p,
    imageModels: [...(p.imageModels || [])],
    allModels: [...(p.allModels || [])],
    customModels: [...(p.customModels || [])],
    enabledImageModels: [...(p.enabledImageModels || [])],
    enabledTextModels: [...(p.enabledTextModels || [])]
  };
}

function isProfileKeyReady(p: ProviderProfile): boolean {
  return p.protocol === "sd-web-ui" || p.protocol === "comfy-ui"
    ? !!p.baseUrl.trim()
    : !!p.apiKey.trim();
}

function templateShortName(tpl: ProviderTemplate): string {
  if (tpl.presetTag === "custom") return "自定义";
  if (tpl.presetTag === "comfyui") return "ComfyUI";
  if (tpl.presetTag === "sdwebui") return "SD WebUI";
  if (tpl.presetTag === "antdigital") return "蚂蚁数科";
  if (tpl.presetTag === "dashscope") return "百炼";
  if (tpl.presetTag === "ark") return "火山方舟";
  if (tpl.presetTag === "bigmodel") return "智谱";
  if (tpl.presetTag === "siliconflow") return "硅基流动";
  if (tpl.presetTag === "hunyuan") return "腾讯混元";
  if (tpl.presetTag === "moonshot") return "Kimi";
  if (tpl.presetTag === "longcat") return "LongCat";
  if (tpl.presetTag === "mimo") return "小米 MiMo";
  return tpl.name.replace(/\s*[（(][^）)]*[）)]/g, "").replace(/\s*官方$/, "");
}

function buildDraftFromTemplate(
  tpl: ProviderTemplate,
  existingProfiles: ProviderProfile[]
): ProviderProfile {
  const baseName = tpl.presetTag === "custom" ? "自定义" : templateShortName(tpl);
  return {
    id: `profile_${Date.now()}`,
    name: suggestInstanceName(baseName, existingProfiles),
    protocol: tpl.protocol,
    presetTag: tpl.presetTag,
    baseUrl: tpl.baseUrl,
    websiteUrl: tpl.websiteUrl,
    apiKey: "",
    defaultModel: tpl.defaultModel,
    imageModels: [...tpl.imageModels],
    allModels: [...tpl.allModels],
    polishModel: tpl.polishModel,
    supportsImage: tpl.supportsImage,
    supportsText: tpl.supportsText,
    customModels: [],
    enabledImageModels: [],
    enabledTextModels: [],
    authCode: ""
  };
}

function profileSignature(p: ProviderProfile): string {
  return JSON.stringify({
    name: p.name,
    protocol: p.protocol,
    baseUrl: p.baseUrl,
    websiteUrl: p.websiteUrl || "",
    apiKey: p.apiKey,
    authCode: p.authCode || "",
    supportsImage: p.supportsImage,
    supportsText: p.supportsText,
    defaultModel: p.defaultModel,
    polishModel: p.polishModel,
    imageModels: p.imageModels,
    allModels: p.allModels,
    customModels: p.customModels || [],
    enabledImageModels: p.enabledImageModels || [],
    enabledTextModels: p.enabledTextModels || []
  });
}

function protocolLabel(proto: ProviderProtocol): string {
  if (proto === "open-ai-compat") return "OpenAI 兼容";
  if (proto === "gemini") return "Gemini 原生";
  if (proto === "running-hub") return "RunningHub";
  if (proto === "comfy-ui") return "ComfyUI";
  return "SD WebUI";
}

interface ValidationErrors {
  name?: string;
  baseUrl?: string;
  apiKey?: string;
  cap?: string;
}

interface SuppliersTabProps {
  profiles: ProviderProfile[];
  activeProfile: ProviderProfile | null;
  polishProfile: ProviderProfile | null;
  selectedProfileId: string;
  narrow: boolean;
  balances: Record<string, ProviderBalance>;
  balanceErrors: Record<string, string>;
  busyBalanceIds: string[];
  maySupportBalance: (profile: ProviderProfile) => boolean;
  onSelectEditId: (profileId: string) => void;
  onSelectImage: (profileId: string) => void;
  onSelectPolish: (profileId: string) => void;
  onSaveProfile: (profile: ProviderProfile) => Promise<void> | void;
  onDeleteProfile: (profile: ProviderProfile) => Promise<void> | void;
  onReorderProfiles: (profiles: ProviderProfile[]) => Promise<void> | void;
  onQueryBalance: (profile: ProviderProfile) => void;
  onOpenWebsite: (url?: string) => void;
  onExport: () => void;
  onImport: () => void;
  onToast: (text: string, tone?: "info" | "ok" | "err") => void;
  onOpenComfyWorkflows?: () => void;
  comfyWorkflowCount?: number;
  registerLeaveGuard?: (guard: ((proceed: () => void) => boolean) | null) => void;
}

export const SuppliersTab: React.FC<SuppliersTabProps> = ({
  profiles,
  activeProfile,
  polishProfile,
  selectedProfileId,
  narrow,
  balances,
  balanceErrors,
  busyBalanceIds,
  maySupportBalance,
  onSelectEditId,
  onSelectImage,
  onSelectPolish,
  onSaveProfile,
  onDeleteProfile,
  onReorderProfiles,
  onQueryBalance,
  onOpenWebsite,
  onExport,
  onImport,
  onToast,
  onOpenComfyWorkflows,
  comfyWorkflowCount = 0,
  registerLeaveGuard
}) => {
  const [capFilter, setCapFilter] = useState<"all" | "img" | "txt">("all");
  const [hideAdd, setHideAdd] = useState(() => profiles.length > 0);
  const [showMoreAdd, setShowMoreAdd] = useState(false);
  const [editorMode, setEditorMode] = useState<"edit" | "create">(() =>
    profiles.length > 0 ? "edit" : "create"
  );
  const [draft, setDraft] = useState<ProviderProfile | null>(() => {
    const initial =
      profiles.find((p) => p.id === selectedProfileId) || activeProfile || profiles[0] || null;
    return initial ? cloneProfile(initial) : null;
  });
  const [initialCreateSig, setInitialCreateSig] = useState<string>("");
  const [showKey, setShowKey] = useState(false);
  const [refreshing, setRefreshing] = useState(false);
  const [testState, setTestState] = useState<{ tone: "ok" | "err"; text: string } | null>(null);
  const [errors, setErrors] = useState<ValidationErrors>({});
  const [apiOpenForId, setApiOpenForId] = useState<string>("");
  const [justSavedId, setJustSavedId] = useState<string>("");

  const [modelManagerOpen, setModelManagerOpen] = useState(false);
  const [templateSheetOpen, setTemplateSheetOpen] = useState(false);
  const [tplKw, setTplKw] = useState("");
  const [tplFilter, setTplFilter] = useState<"all" | "image" | "text" | "verified">("all");
  const [moreModalOpen, setMoreModalOpen] = useState(false);
  const [deleteModalOpen, setDeleteModalOpen] = useState(false);
  const [dirtyGuard, setDirtyGuard] = useState<{ msg: string; action: () => void } | null>(null);

  const [reorderMode, setReorderMode] = useState(false);
  const [workingOrder, setWorkingOrder] = useState<ProviderProfile[] | null>(null);
  const [dragGhost, setDragGhost] = useState<{
    profile: ProviderProfile;
    x: number;
    y: number;
  } | null>(null);

  const editorScrollRef = useRef<HTMLDivElement | null>(null);
  const nameInputRef = useRef<HTMLInputElement | null>(null);
  const keyInputRef = useRef<HTMLInputElement | null>(null);
  const urlInputRef = useRef<HTMLInputElement | null>(null);
  const lastPillClickRef = useRef<{ id: string; t: number } | null>(null);

  const dragRef = useRef<{
    id: string;
    offsetX: number;
    offsetY: number;
    lastSwapTarget: string | null;
    lastSwapAt: number;
    moved: boolean;
  } | null>(null);
  const workingOrderRef = useRef<ProviderProfile[] | null>(null);
  const profilesRef = useRef(profiles);
  const onReorderRef = useRef(onReorderProfiles);
  profilesRef.current = profiles;
  onReorderRef.current = onReorderProfiles;

  const savedEditingProfile = useMemo(() => {
    if (editorMode !== "edit") return null;
    return (
      profiles.find((p) => p.id === selectedProfileId) ||
      activeProfile ||
      profiles[0] ||
      null
    );
  }, [editorMode, profiles, selectedProfileId, activeProfile]);

  const isDirty = useMemo(() => {
    if (!draft) return false;
    if (editorMode === "create") return true;
    if (!savedEditingProfile) return false;
    return profileSignature(draft) !== profileSignature(savedEditingProfile);
  }, [draft, editorMode, savedEditingProfile]);

  const isMeaningfullyDirty = useMemo(() => {
    if (!draft) return false;
    if (editorMode === "create") {
      return initialCreateSig ? profileSignature(draft) !== initialCreateSig : true;
    }
    if (!savedEditingProfile) return false;
    return profileSignature(draft) !== profileSignature(savedEditingProfile);
  }, [draft, editorMode, initialCreateSig, savedEditingProfile]);

  // 退出仅剩 <= 1 个时的排序模式
  useEffect(() => {
    if (profiles.length <= 1 && reorderMode) {
      setReorderMode(false);
    }
  }, [profiles.length, reorderMode]);

  // 外部切换 selectedProfileId（例如工作台提示缺 Key 直达供应商）或保存/删除后同步编辑卡
  useEffect(() => {
    if (profiles.length === 0) {
      if (editorMode !== "create") {
        setDraft(null);
        setHideAdd(false);
      }
      return;
    }
    if (editorMode === "edit" && savedEditingProfile) {
      setDraft(cloneProfile(savedEditingProfile));
      setErrors({});
      setTestState(null);
      setShowKey(false);
      setDeleteModalOpen(false);
      setMoreModalOpen(false);
      if (editorScrollRef.current) editorScrollRef.current.scrollTop = 0;
      if (!isProfileKeyReady(savedEditingProfile)) {
        window.setTimeout(() => {
          keyInputRef.current?.focus({ preventScroll: true });
        }, 30);
      }
    }
  }, [savedEditingProfile?.id, savedEditingProfile?.allModels.length, profiles.length, editorMode]);

  // 清除保存成功脉冲动画标记
  useEffect(() => {
    if (!justSavedId) return;
    const t = window.setTimeout(() => setJustSavedId(""), 1150);
    return () => window.clearTimeout(t);
  }, [justSavedId]);

  // ESC 关闭弹层
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      if (dirtyGuard) setDirtyGuard(null);
      else if (deleteModalOpen) setDeleteModalOpen(false);
      else if (moreModalOpen) setMoreModalOpen(false);
      else if (templateSheetOpen) setTemplateSheetOpen(false);
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [dirtyGuard, deleteModalOpen, moreModalOpen, templateSheetOpen]);

  // 指针拖拽排序
  useEffect(() => {
    if (!reorderMode) {
      dragRef.current = null;
      workingOrderRef.current = null;
      setWorkingOrder(null);
      setDragGhost(null);
      return;
    }

    const onPointerMove = (ev: PointerEvent) => {
      const st = dragRef.current;
      if (!st) return;
      const list = workingOrderRef.current || profilesRef.current;
      const draggedProfile = list.find((p) => p.id === st.id);
      if (draggedProfile) {
        setDragGhost({
          profile: draggedProfile,
          x: ev.clientX - st.offsetX,
          y: ev.clientY - st.offsetY
        });
      }
      const el = document
        .elementFromPoint(ev.clientX, ev.clientY)
        ?.closest("[data-sup-drag-id]") as HTMLElement | null;
      const targetId = el?.getAttribute("data-sup-drag-id") || null;
      if (!targetId || targetId === st.id) {
        if (!targetId) st.lastSwapTarget = null;
        return;
      }
      const now = performance.now();
      if (st.lastSwapTarget === targetId && now - st.lastSwapAt < 150) return;

      const fromIdx = list.findIndex((p) => p.id === st.id);
      const toIdx = list.findIndex((p) => p.id === targetId);
      if (fromIdx < 0 || toIdx < 0 || fromIdx === toIdx) return;

      const next = [...list];
      const [movedItem] = next.splice(fromIdx, 1);
      next.splice(toIdx, 0, movedItem);
      st.moved = true;
      st.lastSwapTarget = targetId;
      st.lastSwapAt = now;
      workingOrderRef.current = next;
      setWorkingOrder(next);
    };

    const onPointerUp = () => {
      const st = dragRef.current;
      if (!st) return;
      const didMove = st.moved;
      dragRef.current = null;
      setDragGhost(null);
      const finalOrder = workingOrderRef.current;
      if (didMove && finalOrder) {
        onReorderRef.current(finalOrder);
      }
      workingOrderRef.current = null;
      setWorkingOrder(null);
    };

    window.addEventListener("pointermove", onPointerMove);
    window.addEventListener("pointerup", onPointerUp);
    window.addEventListener("pointercancel", onPointerUp);
    return () => {
      window.removeEventListener("pointermove", onPointerMove);
      window.removeEventListener("pointerup", onPointerUp);
      window.removeEventListener("pointercancel", onPointerUp);
    };
  }, [reorderMode]);

  const guardDirty = (action: () => void, msg?: string): boolean => {
    if (!isMeaningfullyDirty) {
      action();
      return false;
    }
    setDirtyGuard({
      msg: msg || "当前修改还没有保存，直接切换会丢失这些改动。",
      action
    });
    return true;
  };

  // 向父组件 App.tsx 注册切 Tab 未保存守卫
  const guardDirtyRef = useRef(guardDirty);
  guardDirtyRef.current = guardDirty;
  useEffect(() => {
    if (!registerLeaveGuard) return;
    registerLeaveGuard((proceed: () => void) =>
      guardDirtyRef.current(proceed, "离开「供应商」标签后，未保存的修改会丢失。")
    );
    return () => registerLeaveGuard(null);
  }, [registerLeaveGuard]);

  const focusNameInput = () => {
    if (editorScrollRef.current) editorScrollRef.current.scrollTop = 0;
    window.setTimeout(() => {
      const el = nameInputRef.current;
      if (el) {
        el.focus({ preventScroll: true });
        el.select();
      }
    }, 20);
  };

  const patchDraft = (patch: Partial<ProviderProfile>) => {
    setDraft((prev) => (prev ? { ...prev, ...patch } : prev));
  };

  const isNameTaken = (name: string, currentId: string): boolean => {
    const clean = name.trim().toLowerCase();
    if (!clean) return false;
    return profiles.some((p) => p.id !== currentId && p.name.trim().toLowerCase() === clean);
  };

  const validateDraft = (d: ProviderProfile): ValidationErrors => {
    const next: ValidationErrors = {};
    const cleanName = d.name.trim();
    if (!cleanName) next.name = "名称不能为空";
    else if (isNameTaken(cleanName, d.id)) next.name = "已有同名供应商，请改个名称区分";
    const cleanUrl = d.baseUrl.trim();
    if (!cleanUrl || cleanUrl === "https://") next.baseUrl = "请填写接口地址";
    else if (!/^https?:\/\//i.test(cleanUrl)) next.baseUrl = "地址需以 http:// 或 https:// 开头";
    if (!d.supportsImage && !d.supportsText) next.cap = "至少勾选一项用途";
    return next;
  };

  const handleSave = async (): Promise<boolean> => {
    if (!draft) return false;
    const errs = validateDraft(draft);
    setErrors(errs);
    if (Object.keys(errs).length > 0) {
      if (errs.baseUrl) setApiOpenForId(draft.id);
      window.setTimeout(() => {
        if (errs.name) nameInputRef.current?.focus();
        else if (errs.baseUrl) urlInputRef.current?.focus();
      }, 20);
      onToast("请先修正红色提示项", "err");
      return false;
    }

    const toSave: ProviderProfile = {
      ...draft,
      name: draft.name.trim(),
      baseUrl: draft.baseUrl.trim().replace(/\/+$/, ""),
      websiteUrl: (draft.websiteUrl || "").trim(),
      apiKey: draft.apiKey.trim(),
      authCode: (draft.authCode || "").trim()
    };

    const wasEmpty = profiles.length === 0;
    await onSaveProfile(toSave);
    setEditorMode("edit");
    setInitialCreateSig("");
    onSelectEditId(toSave.id);
    setDraft(cloneProfile(toSave));
    setErrors({});
    setJustSavedId(toSave.id);
    if (wasEmpty) setHideAdd(true);
    return true;
  };

  const selectSavedProfile = (p: ProviderProfile, after?: () => void) => {
    guardDirty(() => {
      setEditorMode("edit");
      setInitialCreateSig("");
      setShowKey(false);
      setErrors({});
      setTestState(null);
      setDeleteModalOpen(false);
      setMoreModalOpen(false);
      onSelectEditId(p.id);
      setDraft(cloneProfile(p));
      if (editorScrollRef.current) editorScrollRef.current.scrollTop = 0;
      if (after) {
        after();
      } else if (!isProfileKeyReady(p)) {
        window.setTimeout(() => keyInputRef.current?.focus({ preventScroll: true }), 25);
        onToast(`「${p.name}」还未填 Key，已聚焦密钥输入框`, "info");
      }
    }, `切换到「${p.name}」后，当前未保存的修改会丢失。`);
  };

  const startCreateFromTemplate = (tpl: ProviderTemplate) => {
    guardDirty(() => {
      const next = buildDraftFromTemplate(tpl, profiles);
      setEditorMode("create");
      setDraft(next);
      setInitialCreateSig(profileSignature(next));
      setReorderMode(false);
      setShowKey(false);
      setErrors({});
      setTestState(null);
      setTemplateSheetOpen(false);
      setMoreModalOpen(false);
      setDeleteModalOpen(false);
      focusNameInput();
    }, "新建供应商会离开当前未保存的修改。");
  };

  const startDuplicateCurrent = () => {
    if (!draft) return;
    setMoreModalOpen(false);
    guardDirty(() => {
      const src = editorMode === "edit" && savedEditingProfile ? savedEditingProfile : draft;
      const cloned: ProviderProfile = {
        ...cloneProfile(src),
        id: `profile_${Date.now()}`,
        name: suggestInstanceName(src.name.replace(/-\d+$/, ""), profiles),
        apiKey: ""
      };
      setEditorMode("create");
      setDraft(cloned);
      setInitialCreateSig(profileSignature(cloned));
      setShowKey(false);
      setErrors({});
      setTestState(null);
      focusNameInput();
      onToast("已复制配置（未带旧 Key），改名后保存即可新增", "info");
    }, "复制新建会离开当前未保存的修改。");
  };

  const handleCancelCreate = () => {
    guardDirty(() => {
      const back = activeProfile || profiles[0] || null;
      setErrors({});
      setTestState(null);
      setInitialCreateSig("");
      if (back) {
        setEditorMode("edit");
        onSelectEditId(back.id);
        setDraft(cloneProfile(back));
      } else {
        setEditorMode("edit");
        setDraft(null);
      }
    }, "取消新建后，这个未保存的草稿会被丢弃。");
  };

  const handleRefreshDraftModels = async () => {
    if (!draft || refreshing) return;
    const cleanUrl = draft.baseUrl.trim();
    const cleanKey = draft.apiKey.trim();
    if (draft.protocol !== "sd-web-ui" && draft.protocol !== "comfy-ui" && !cleanKey) {
      setErrors((prev) => ({ ...prev, apiKey: "请先填写 API Key 再测试并拉取模型" }));
      keyInputRef.current?.focus();
      return;
    }
    if (draft.protocol !== "running-hub" && (!cleanUrl || cleanUrl === "https://" || !/^https?:\/\//i.test(cleanUrl))) {
      setErrors((prev) => ({ ...prev, baseUrl: "请先填写有效的接口地址" }));
      setApiOpenForId(draft.id);
      window.setTimeout(() => urlInputRef.current?.focus(), 20);
      return;
    }

    setRefreshing(true);
    setTestState(null);
    setErrors({});
    const started = performance.now();
    try {
      const res = await api.fetchProviderModels(draft);
      const elapsed = Math.max(1, Math.round(performance.now() - started));
      const customModels = uniqueStrings(draft.customModels || []);
      const enabledImageModels = uniqueStrings(draft.enabledImageModels || []);
      const enabledTextModels = uniqueStrings(draft.enabledTextModels || []);
      const customImageModels = customModels.filter(
        (m) => enabledImageModels.includes(m) || !enabledTextModels.includes(m)
      );

      if (res.total === 0) {
        if (draft.protocol === "comfy-ui") {
          setTestState({ tone: "ok", text: `ComfyUI 已连通 · ${elapsed}ms` });
          onToast(res.warning || "ComfyUI 服务已连通，可直接使用内置工作流模板", "ok");
        } else {
          setTestState({ tone: "ok", text: `连接正常 · 0 模型` });
          onToast("接口返回模型列表为空，可手动添加模型 ID", "info");
        }
        return;
      }

      const mergedAll = uniqueStrings([
        ...res.allModels,
        ...customModels,
        ...enabledImageModels,
        ...enabledTextModels
      ]);
      const mergedImg = uniqueStrings([
        ...res.imageModels,
        ...customImageModels,
        ...enabledImageModels
      ]);
      const nextDefault =
        draft.defaultModel && mergedAll.includes(draft.defaultModel)
          ? draft.defaultModel
          : mergedImg[0] || mergedAll[0] || "";
      const nextPolish =
        draft.polishModel && mergedAll.includes(draft.polishModel)
          ? draft.polishModel
          : mergedAll.find((m) => !mergedImg.includes(m)) || mergedAll[0] || "";

      patchDraft({
        allModels: mergedAll,
        imageModels: mergedImg,
        defaultModel: draft.supportsImage ? nextDefault : draft.defaultModel,
        polishModel: draft.supportsText ? nextPolish : draft.polishModel
      });
      setTestState({ tone: "ok", text: `✓ ${res.total} 个模型 · ${elapsed}ms` });
      onToast(`已拉取 ${res.total} 个远端模型（生图 ${res.imageModels.length} 个）`, "ok");
    } catch (e) {
      setTestState({ tone: "err", text: "连接失败" });
      onToast(`拉取模型失败：${String(e)}`, "err");
    } finally {
      setRefreshing(false);
    }
  };

  const handleAddManualToDraft = (
    rawModel: string,
    kind: "image" | "chat",
    selectImmediately = false
  ) => {
    if (!draft) return;
    const clean = normalizeManualModelId(rawModel, draft.protocol === "running-hub");
    if (!clean) return;
    const customModels = uniqueStrings([...(draft.customModels || []), clean]);
    const allModels = uniqueStrings([...draft.allModels, clean]);
    const imageModels =
      kind === "image" ? uniqueStrings([...draft.imageModels, clean]) : draft.imageModels;
    const enabledImageModels =
      kind === "image"
        ? uniqueStrings([...(draft.enabledImageModels || []), clean])
        : draft.enabledImageModels || [];
    const enabledTextModels =
      kind === "chat"
        ? uniqueStrings([...(draft.enabledTextModels || []), clean])
        : draft.enabledTextModels || [];

    patchDraft({
      customModels,
      allModels,
      imageModels,
      enabledImageModels,
      enabledTextModels,
      defaultModel:
        kind === "image" && (selectImmediately || !draft.defaultModel) ? clean : draft.defaultModel,
      polishModel:
        kind === "chat" && (selectImmediately || !draft.polishModel) ? clean : draft.polishModel
    });
    onToast(`已添加模型：${clean}`, "ok");
  };

  const handleSuffixClick = (suffix: string) => {
    if (!draft) return;
    const nextName =
      draft.name.replace(/-(主号|备用|公司|个人|\d+)$/, "") + "-" + suffix;
    patchDraft({ name: nextName });
    setErrors((prev) => ({ ...prev, name: undefined }));
  };

  const effectiveFilter = reorderMode ? "all" : capFilter;
  const matchesCap = (item: { supportsImage: boolean; supportsText: boolean }) =>
    effectiveFilter === "all" ||
    (effectiveFilter === "img" ? item.supportsImage : item.supportsText);

  const visibleConfigured = useMemo(() => {
    const source = workingOrder || profiles;
    return source
      .map((p) =>
        editorMode === "edit" && draft && draft.id === p.id
          ? { ...p, ...draft, name: draft.name || p.name }
          : p
      )
      .filter((p) => matchesCap(p) || (editorMode === "edit" && draft && draft.id === p.id));
  }, [workingOrder, profiles, editorMode, draft, effectiveFilter]);

  const filteredTemplates = useMemo(
    () => PROVIDER_TEMPLATES.filter((t) => matchesCap(t)),
    [effectiveFilter]
  );
  const mainTemplates = useMemo(
    () => filteredTemplates.filter((t) => t.group === "recommended"),
    [filteredTemplates]
  );
  const moreTemplates = useMemo(
    () => filteredTemplates.filter((t) => t.group === "more"),
    [filteredTemplates]
  );
  const visibleDockTemplates = !narrow || showMoreAdd ? filteredTemplates : mainTemplates;

  const isWide = !narrow;
  const hideAddNow = profiles.length === 0 || isWide ? false : hideAdd;
  const pickingPresetTag = editorMode === "create" && draft ? draft.presetTag : "";

  const isEditingSaved = editorMode === "edit" && !!savedEditingProfile;
  const isEditingImg = isEditingSaved && savedEditingProfile?.id === activeProfile?.id;
  const isEditingTxt = isEditingSaved && savedEditingProfile?.id === polishProfile?.id;
  const balanceTarget = isEditingSaved ? savedEditingProfile : draft;
  const canQueryBalance = !!balanceTarget && maySupportBalance(balanceTarget);
  const balanceBusy =
    isEditingSaved && !!savedEditingProfile && busyBalanceIds.includes(savedEditingProfile.id);
  const activeBalance =
    isEditingSaved && savedEditingProfile ? balances[savedEditingProfile.id] : undefined;
  const activeBalanceError =
    isEditingSaved && savedEditingProfile ? balanceErrors[savedEditingProfile.id] : undefined;

  const draftNote = draft ? supplierAdaptationNote(draft) : null;
  const customCount = uniqueStrings(draft?.customModels || []).length;
  const enabledTotal = uniqueStrings([
    ...(draft?.enabledImageModels || []),
    ...(draft?.enabledTextModels || [])
  ]).length;
  const nameDuplicateTip =
    draft && !errors.name && isNameTaken(draft.name, draft.id)
      ? "已有同名供应商，请改个名称区分"
      : "";

  const templateSheetMatches = useMemo(() => {
    const kw = tplKw.trim().toLowerCase();
    const match = (t: ProviderTemplate) => {
      if (tplFilter === "image" && !t.supportsImage) return false;
      if (tplFilter === "text" && !t.supportsText) return false;
      if (
        tplFilter === "verified" &&
        !["tokeness", "runninghub", "deepseek", "mimo"].includes(t.presetTag)
      ) {
        return false;
      }
      if (kw) {
        const hay = `${t.name} ${templateShortName(t)} ${t.keywords.join(" ")}`.toLowerCase();
        if (!hay.includes(kw)) return false;
      }
      return true;
    };
    return {
      main: PROVIDER_TEMPLATES.filter((t) => t.group === "recommended" && match(t)),
      more: PROVIDER_TEMPLATES.filter((t) => t.group === "more" && match(t))
    };
  }, [tplKw, tplFilter]);

  const renderConfiguredPill = (p: ProviderProfile, isDraftPill = false) => {
    const ready = isProfileKeyReady(p);
    const isSelected = isDraftPill
      ? true
      : !reorderMode && editorMode === "edit" && savedEditingProfile?.id === p.id;
    const isPlaceholder = !isDraftPill && reorderMode && dragGhost?.profile.id === p.id;
    const isImg = !isDraftPill && p.id === activeProfile?.id;
    const isTxt = !isDraftPill && p.id === polishProfile?.id;

    return (
      <button
        key={p.id}
        type="button"
        data-sup-drag-id={!isDraftPill && reorderMode ? p.id : undefined}
        className={[
          "sup-pill",
          isDraftPill ? "is-draft selected" : "",
          isSelected ? "selected" : "",
          !isDraftPill && !ready ? "is-missing" : "",
          !isDraftPill && justSavedId === p.id ? "just-saved" : "",
          !isDraftPill && reorderMode ? "is-reordering" : "",
          isPlaceholder ? "is-drag-placeholder" : ""
        ]
          .filter(Boolean)
          .join(" ")}
        title={
          isDraftPill
            ? `${p.name || "新建供应商"}（未保存草稿）`
            : reorderMode
              ? `按住拖动「${p.name}」调整顺序`
              : `${p.name}（单击编辑 · 双击改名）\n${hostOf(p.baseUrl)}`
        }
        onPointerDown={(e) => {
          if (isDraftPill || !reorderMode || e.button !== 0) return;
          e.preventDefault();
          const rect = e.currentTarget.getBoundingClientRect();
          const snapshot = [...profiles];
          workingOrderRef.current = snapshot;
          setWorkingOrder(snapshot);
          dragRef.current = {
            id: p.id,
            offsetX: e.clientX - rect.left,
            offsetY: e.clientY - rect.top,
            lastSwapTarget: null,
            lastSwapAt: 0,
            moved: false
          };
          setDragGhost({
            profile: p,
            x: rect.left,
            y: rect.top
          });
        }}
        onClick={() => {
          if (reorderMode) return;
          if (isDraftPill) {
            focusNameInput();
            onToast("正在编辑未保存的新草稿，点底部「保存并添加」生效", "info");
            return;
          }
          const now = Date.now();
          const isDouble =
            lastPillClickRef.current &&
            lastPillClickRef.current.id === p.id &&
            now - lastPillClickRef.current.t < 380;
          if (isDouble) {
            lastPillClickRef.current = null;
            if (editorMode === "edit" && savedEditingProfile?.id === p.id) {
              focusNameInput();
              onToast("修改名称后点底部「保存」生效", "info");
            } else {
              const target = profiles.find((x) => x.id === p.id) || p;
              selectSavedProfile(target, () => {
                focusNameInput();
                onToast("修改名称后点底部「保存」生效", "info");
              });
            }
            return;
          }
          lastPillClickRef.current = { id: p.id, t: now };
          const target = profiles.find((x) => x.id === p.id) || p;
          selectSavedProfile(target);
        }}
      >
        {!isDraftPill && reorderMode && (
          <span className="sup-grip" aria-hidden="true">
            ⋮⋮
          </span>
        )}
        <ProviderIcon profile={p} size={isWide ? 18 : 16} />
        <span className="sup-pill-text">
          <span className="sup-pname">{p.name || "未命名"}</span>
          {isWide && (
            <span className="sup-phost">
              {hostOf(p.baseUrl) || protocolLabel(p.protocol)}
            </span>
          )}
        </span>
        {(isDraftPill || isImg || isTxt || !ready) && (
          <span className="sup-badges">
            {isImg && (
              <span className="sup-badge u-img" title="当前生图">
                图
              </span>
            )}
            {isTxt && (
              <span className="sup-badge u-txt" title="当前润饰">
                文
              </span>
            )}
            {isDraftPill ? (
              <span className="sup-badge u-warn">未保存</span>
            ) : !ready ? (
              <span className="sup-badge u-warn">缺 Key</span>
            ) : null}
          </span>
        )}
      </button>
    );
  };

  const isEmptyState = profiles.length === 0 && editorMode !== "create";

  return (
    <div className={`sup-shell ${isWide ? "is-wide" : ""}`}>
      {/* 顶部 / 左侧固定 Dock */}
      <aside className="sup-dock">
        <div className="sup-dock-head">
          <span className="sup-dock-title">
            <strong>已配置 {profiles.length}</strong>
            {reorderMode && <span className="sup-sort-tip">按住拖动换位</span>}
          </span>
          <span className="sup-head-actions">
            {!reorderMode && (
              <span className="sup-filter" role="group" aria-label="能力筛选">
                {(
                  [
                    ["all", "全部"],
                    ["img", "生图"],
                    ["txt", "润饰"]
                  ] as const
                ).map(([k, label]) => (
                  <button
                    key={k}
                    type="button"
                    className={effectiveFilter === k ? "on" : ""}
                    aria-pressed={effectiveFilter === k}
                    onClick={() => setCapFilter(k)}
                  >
                    {label}
                  </button>
                ))}
              </span>
            )}
            {profiles.length > 1 && (
              <button
                type="button"
                className={`sup-sort-btn ${reorderMode ? "on" : ""}`}
                title={reorderMode ? "完成排序" : "拖动排序已配置胶囊"}
                onClick={() => {
                  setReorderMode((v) => {
                    const next = !v;
                    if (next) setCapFilter("all");
                    return next;
                  });
                }}
              >
                {reorderMode ? "✓ 完成" : "↕ 排序"}
              </button>
            )}
          </span>
        </div>

        <div className={`sup-wrap sup-mine ${reorderMode ? "is-reordering" : ""}`}>
          {visibleConfigured.map((p) => renderConfiguredPill(p, false))}
          {editorMode === "create" && draft && renderConfiguredPill(draft, true)}
          {visibleConfigured.length === 0 && !(editorMode === "create" && draft) && (
            <span className="sup-none">
              {profiles.length === 0
                ? "还没有已配置的供应商，点下方任意模板开始"
                : "当前筛选下暂无已配置供应商"}
            </span>
          )}
        </div>

        <div className="sup-dock-head sup-rest-head">
          <strong>添加供应商</strong>
          <span className="sup-head-actions">
            <button
              type="button"
              className="sup-link-btn"
              onClick={() => {
                setTplKw("");
                setTplFilter(
                  capFilter === "img" ? "image" : capFilter === "txt" ? "text" : "all"
                );
                setTemplateSheetOpen(true);
              }}
            >
              搜索模板
            </button>
            {!isWide && (
              <button
                type="button"
                className="sup-link-btn"
                aria-expanded={!hideAddNow}
                onClick={() => setHideAdd((v) => (profiles.length === 0 ? false : !v))}
              >
                {hideAddNow ? "展开 ▾" : "收起 ▴"}
              </button>
            )}
          </span>
        </div>

        {!hideAddNow && (
          <div className="sup-wrap">
            {visibleDockTemplates.map((tpl) => {
              const count = profiles.filter((p) => resolveBrandTag(p) === tpl.presetTag).length;
              const preview = templateAsPreviewProfile(tpl);
              return (
                <button
                  key={tpl.templateId}
                  type="button"
                  className={`sup-add-pill ${pickingPresetTag === tpl.presetTag ? "picking" : ""}`}
                  title={`点击基于「${tpl.name}」新建（支持多账号）\n${tpl.note}`}
                  onClick={() => startCreateFromTemplate(tpl)}
                >
                  <ProviderIcon profile={preview} size={14} />
                  <span>{templateShortName(tpl)}</span>
                  {count > 0 && <b>×{count}</b>}
                </button>
              );
            })}
            {!isWide && moreTemplates.length > 0 && (
              <button
                type="button"
                className="sup-add-more-btn"
                onClick={() => setShowMoreAdd((v) => !v)}
              >
                {showMoreAdd ? "收起更多 ▴" : `更多预设 +${moreTemplates.length} ▾`}
              </button>
            )}
          </div>
        )}
      </aside>

      {/* 中间独立滚动编辑区 + 底部常驻保存栏 */}
      <div className="sup-main-col">
        <div className="sup-editor-scroll" ref={editorScrollRef}>
          <div className="sup-editor-inner">
            {isEmptyState || !draft ? (
              <section className="sup-editor-card sup-empty-card">
                <div className="sup-empty-title">先挑一个模板开始配置</div>
                <div className="sup-empty-desc">
                  点击下方常用模板立即预填接口地址，也可点「浏览全部模板」搜索 17 个内置预设。
                </div>
                <div className="sup-tpl-pills center">
                  {PROVIDER_TEMPLATES.filter((t) =>
                    ["tpl-tokeness", "tpl-runninghub", "tpl-deepseek", "tpl-custom"].includes(
                      t.templateId
                    )
                  ).map((tpl) => (
                    <button
                      key={tpl.templateId}
                      type="button"
                      className="sup-tpl-pill"
                      onClick={() => startCreateFromTemplate(tpl)}
                    >
                      <ProviderIcon profile={templateAsPreviewProfile(tpl)} size={16} />
                      <span>{templateShortName(tpl)}</span>
                    </button>
                  ))}
                </div>
                <button
                  type="button"
                  className="sup-link-btn"
                  onClick={() => {
                    setTplKw("");
                    setTplFilter("all");
                    setTemplateSheetOpen(true);
                  }}
                >
                  浏览全部 {PROVIDER_TEMPLATES.length} 个内置模板 →
                </button>
              </section>
            ) : (
              <section className="sup-editor-card">
                <div className="sup-eh-top">
                  <ProviderIcon profile={draft} size={22} />
                  <strong className="sup-eh-title">
                    {editorMode === "create"
                      ? `新建 · ${draft.name || "供应商"}`
                      : draft.name || "编辑供应商"}
                  </strong>
                  <button
                    type="button"
                    className="sup-link-btn"
                    disabled={!(draft.websiteUrl || "").trim()}
                    title={
                      (draft.websiteUrl || "").trim()
                        ? `打开官网：${draft.websiteUrl}`
                        : "未填写官网地址"
                    }
                    onClick={() => onOpenWebsite(draft.websiteUrl)}
                  >
                    官网 ↗
                  </button>
                  <button
                    type="button"
                    className="sup-round-btn"
                    title="更多操作（导入导出 / 复制 / 删除）"
                    onClick={() => setMoreModalOpen(true)}
                  >
                    ⋯
                  </button>
                </div>

                {draftNote && (
                  <div className={`sup-note-strip is-${draftNote.tone}`}>{draftNote.text}</div>
                )}

                {draft.protocol === "sd-web-ui" && (
                  <div className="sup-note-strip is-warn">
                    SD WebUI / Forge 启动需加 <code>--api</code>（默认{" "}
                    <code>http://127.0.0.1:7860</code>），请求自动直连绕过代理。
                  </div>
                )}

                {draft.protocol === "comfy-ui" && (
                  <div className="sup-note-strip is-info">
                    <div className="row between gap-6">
                      <span>
                        零侵入直连本机 ComfyUI（默认 <code>http://127.0.0.1:8188</code>，自动绕过代理），无需在 ComfyUI 安装任何自定义节点。
                      </span>
                      {onOpenComfyWorkflows && (
                        <button
                          type="button"
                          className="btn btn-xs btn-primary"
                          onClick={onOpenComfyWorkflows}
                        >
                          工作流管理（{comfyWorkflowCount}）
                        </button>
                      )}
                    </div>
                  </div>
                )}

                {activeBalanceError && (
                  <div className="sup-banner is-err">
                    {isLocalEngineProtocol(savedEditingProfile?.protocol) ? "状态读取失败" : "余额查询失败"}：{activeBalanceError}
                  </div>
                )}

                {activeBalance && !activeBalance.supported && (
                  <div className="sup-banner is-warn">
                    {activeBalance.summary}
                    {activeBalance.detail ? `（${activeBalance.detail}）` : ""}
                  </div>
                )}

                <div className="sup-form-grid">
                  <div className="sup-form-col">
                    {/* 名称 */}
                    <div className="sup-field">
                      <div className="sup-label-row">
                        <label htmlFor="sup-name-input">名称</label>
                        <span className="sup-hint">同平台多账号靠名称区分</span>
                      </div>
                      <input
                        ref={nameInputRef}
                        id="sup-name-input"
                        className={`input sup-input ${errors.name ? "is-err" : ""}`}
                        maxLength={40}
                        value={draft.name}
                        placeholder="例如：Tokeness-主号 / DeepSeek"
                        onChange={(e) => {
                          patchDraft({ name: e.target.value });
                          setErrors((prev) => ({ ...prev, name: undefined }));
                        }}
                      />
                      {(errors.name || nameDuplicateTip) && (
                        <div className="sup-err-msg">{errors.name || nameDuplicateTip}</div>
                      )}
                      <div className="sup-suffix">
                        <span>快速标注：</span>
                        {["主号", "备用", "公司", "个人"].map((tag) => (
                          <button
                            key={tag}
                            type="button"
                            onClick={() => handleSuffixClick(tag)}
                          >
                            {tag}
                          </button>
                        ))}
                      </div>
                    </div>

                    {/* API Key */}
                    <div className="sup-field">
                      <div className="sup-label-row">
                        <label htmlFor="sup-key-input">API Key</label>
                        <span className="sup-hint">
                          {draft.protocol === "sd-web-ui"
                            ? "SD WebUI 可留空（--api-auth 填 user:pass）"
                            : draft.protocol === "comfy-ui"
                              ? "ComfyUI 留空即可（远程反代可填 Token 或 user:pass）"
                              : "可先留空保存 · 本机 DPAPI 加密"}
                        </span>
                      </div>
                      <div className="sup-input-wrap">
                        <input
                          ref={keyInputRef}
                          id="sup-key-input"
                          className={`input sup-input with-eye ${errors.apiKey ? "is-err" : ""}`}
                          type={showKey ? "text" : "password"}
                          autoComplete="off"
                          value={draft.apiKey}
                          placeholder={
                            draft.protocol === "sd-web-ui" || draft.protocol === "comfy-ui"
                              ? "本地部署可留空（远程可选填鉴权）"
                              : "粘贴 sk-... 密钥"
                          }
                          onChange={(e) => {
                            patchDraft({ apiKey: e.target.value });
                            setErrors((prev) => ({ ...prev, apiKey: undefined }));
                            setTestState(null);
                          }}
                        />
                        <button
                          type="button"
                          className="sup-eye"
                          title={showKey ? "隐藏密钥" : "显示密钥"}
                          onClick={() => setShowKey((v) => !v)}
                        >
                          {showKey ? "隐" : "显"}
                        </button>
                      </div>
                      {errors.apiKey && <div className="sup-err-msg">{errors.apiKey}</div>}
                    </div>

                    {/* 接口设置（默认折叠，宽屏/自定义/报错展开） */}
                    <details
                      className="sup-api"
                      open={
                        isWide ||
                        apiOpenForId === draft.id ||
                        draft.presetTag === "custom" ||
                        !!errors.baseUrl
                      }
                      onToggle={(e) => {
                        const isOpen = (e.currentTarget as HTMLDetailsElement).open;
                        setApiOpenForId(isOpen ? draft.id : "");
                      }}
                    >
                      <summary>
                        <span>接口设置</span>
                        <span className="sup-hint">
                          {hostOf(draft.baseUrl) || "未填地址"} · {protocolLabel(draft.protocol)}
                        </span>
                      </summary>
                      <div className="sup-field">
                        <div className="sup-label-row">
                          <label htmlFor="sup-url-input">接口地址</label>
                          <span className="sup-hint">
                            {draft.protocol === "sd-web-ui" || draft.protocol === "comfy-ui"
                              ? "本地直连绕过代理"
                              : "OpenAI / 兼容地址"}
                          </span>
                        </div>
                        <input
                          ref={urlInputRef}
                          id="sup-url-input"
                          className={`input sup-input ${errors.baseUrl ? "is-err" : ""}`}
                          value={draft.baseUrl}
                          placeholder={
                            draft.protocol === "running-hub"
                              ? "https://www.runninghub.cn"
                              : draft.protocol === "comfy-ui"
                                ? "http://127.0.0.1:8188"
                                : draft.protocol === "sd-web-ui"
                                  ? "http://127.0.0.1:7860"
                                  : "https://relay.example.com/v1"
                          }
                          onChange={(e) => {
                            const val = e.target.value;
                            const lower = val.toLowerCase();
                            setErrors((prev) => ({ ...prev, baseUrl: undefined }));
                            setTestState(null);
                            if (
                              draft.protocol === "open-ai-compat" &&
                              (lower.includes("runninghub.cn") || lower.includes("runninghub.ai"))
                            ) {
                              patchDraft({ baseUrl: val, protocol: "running-hub" });
                              onToast("已自动切换协议为 RunningHub", "info");
                            } else {
                              patchDraft({ baseUrl: val });
                            }
                          }}
                        />
                        {errors.baseUrl && <div className="sup-err-msg">{errors.baseUrl}</div>}
                      </div>
                      <div className="sup-field" style={{ marginBottom: 2 }}>
                        <div className="sup-label-row">
                          <label htmlFor="sup-proto-select">接口协议</label>
                          <span className="sup-hint">选模板后已自动匹配</span>
                        </div>
                        <select
                          id="sup-proto-select"
                          className="sup-select"
                          value={draft.protocol}
                          onChange={(e) => {
                            const proto = e.target.value as ProviderProtocol;
                            if (proto === "sd-web-ui") {
                              patchDraft({
                                protocol: proto,
                                supportsImage: true,
                                supportsText: false,
                                baseUrl:
                                  !draft.baseUrl.trim() || draft.baseUrl.trim() === "https://"
                                    ? "http://127.0.0.1:7860"
                                    : draft.baseUrl
                              });
                            } else if (proto === "comfy-ui") {
                              patchDraft({
                                protocol: proto,
                                supportsImage: true,
                                supportsText: false,
                                baseUrl:
                                  !draft.baseUrl.trim() || draft.baseUrl.trim() === "https://"
                                    ? "http://127.0.0.1:8188"
                                    : draft.baseUrl
                              });
                            } else {
                              patchDraft({ protocol: proto });
                            }
                          }}
                        >
                          <option value="open-ai-compat">OpenAI 兼容</option>
                          <option value="gemini">Gemini 原生</option>
                          <option value="running-hub">RunningHub</option>
                          <option value="comfy-ui">ComfyUI</option>
                          <option value="sd-web-ui">SD WebUI</option>
                        </select>
                      </div>
                    </details>

                    {draft.protocol === "running-hub" && (
                      <div className="sup-field">
                        <div className="sup-label-row">
                          <label htmlFor="sup-auth-input">AI 应用 ID / 附加授权码</label>
                          <span className="sup-hint">选填</span>
                        </div>
                        <input
                          id="sup-auth-input"
                          className="input sup-input"
                          value={draft.authCode || ""}
                          placeholder="留空走标准模型 OpenAPI v2；填 webappId 走 AI 应用"
                          onChange={(e) => patchDraft({ authCode: e.target.value })}
                        />
                      </div>
                    )}

                    {/* 官网 / 充值链接 */}
                    <div className="sup-field" style={{ marginBottom: 2 }}>
                      <div className="sup-label-row">
                        <label htmlFor="sup-web-input">官网 / 充值链接</label>
                        <span className="sup-hint">可选</span>
                      </div>
                      <input
                        id="sup-web-input"
                        className="input sup-input"
                        value={draft.websiteUrl || ""}
                        placeholder="https://..."
                        onChange={(e) => patchDraft({ websiteUrl: e.target.value })}
                      />
                    </div>
                  </div>

                  <div className="sup-form-col">
                    {/* 测试拉取 + 余额查询行 */}
                    <div className="sup-test-row">
                      <button
                        type="button"
                        className="btn btn-xs btn-sky sup-test-btn"
                        disabled={refreshing}
                        onClick={handleRefreshDraftModels}
                      >
                        {refreshing ? "拉取中…" : "⚡ 测试并拉取模型"}
                      </button>

                      {testState && (
                        <span className={`sup-status-pill ${testState.tone === "err" ? "is-err" : ""}`}>
                          {testState.text}
                        </span>
                      )}

                      <button
                        type="button"
                        className="sup-balance-pill"
                        disabled={
                          balanceBusy ||
                          !canQueryBalance ||
                          !isEditingSaved ||
                          (savedEditingProfile?.protocol !== "sd-web-ui" &&
                            savedEditingProfile?.protocol !== "comfy-ui" &&
                            !savedEditingProfile?.apiKey.trim())
                        }
                        title={
                          !canQueryBalance
                            ? "该平台暂不支持 API 余额查询"
                            : !isEditingSaved
                              ? "请先保存后再查询余额"
                              : isLocalEngineProtocol(savedEditingProfile?.protocol)
                                ? activeBalance?.detail || `点击刷新 ${localEngineLabel(savedEditingProfile?.protocol)} 显存与队列状态`
                                : !savedEditingProfile?.apiKey.trim()
                                  ? "请先填写并保存 API Key 后再查余额"
                                  : activeBalance?.detail || "点击刷新账户余额"
                        }
                        onClick={() => {
                          if (savedEditingProfile) onQueryBalance(savedEditingProfile);
                        }}
                      >
                        {balanceBusy
                          ? "查询中…"
                          : !canQueryBalance
                            ? "不支持查余额"
                            : activeBalance?.supported
                              ? isLocalEngineProtocol(savedEditingProfile?.protocol)
                                ? `${activeBalance.summary} ↻`
                                : `余额 ${activeBalance.summary} ↻`
                              : isLocalEngineProtocol(savedEditingProfile?.protocol)
                                ? "查显存 ↻"
                                : "查余额 ↻"}
                      </button>
                    </div>

                    {draft.protocol === "comfy-ui" ? (
                      <div className="comfy-supplier-summary">
                        <div><strong>本机工作流模式</strong><span>无需 API Key；底座模型从 ComfyUI 实时读取。</span></div>
                        <span className="comfy-supplier-count">{comfyWorkflowCount} 套工作流</span>
                        {onOpenComfyWorkflows && <button type="button" className="btn btn-xs btn-primary" onClick={onOpenComfyWorkflows}>管理工作流</button>}
                      </div>
                    ) : <div className="sup-field">
                      <div className="sup-label-row">
                        <span>用途与默认模型</span>
                        <span className="sup-hint">支持搜索与内联手动添加</span>
                      </div>

                      {/* 生图块 */}
                      <div className={`sup-use-block ${draft.supportsImage ? "" : "is-off"}`}>
                        <div className="sup-use-head">
                          <label className="sup-use-check">
                            <input
                              type="checkbox"
                              checked={draft.supportsImage}
                              onChange={(e) => {
                                patchDraft({ supportsImage: e.target.checked });
                                setErrors((prev) => ({ ...prev, cap: undefined }));
                              }}
                            />
                            <span>生图</span>
                          </label>
                          {!draft.supportsImage ? (
                            <span className="sup-hint">不用于生图</span>
                          ) : isEditingImg ? (
                            <span className="sup-status-tag st-img">✓ 当前在用</span>
                          ) : isEditingSaved && savedEditingProfile?.supportsImage ? (
                            <button
                              type="button"
                              className="sup-set-role-btn"
                              onClick={() => onSelectImage(savedEditingProfile.id)}
                            >
                              设为当前
                            </button>
                          ) : (
                            <span className="sup-hint">保存后可设为当前</span>
                          )}
                        </div>
                        {draft.supportsImage && (
                          <div className="sup-mp-wrap">
                            <ModelPicker
                              selectedModel={draft.defaultModel}
                              enabledModels={draft.enabledImageModels}
                              customModels={draft.customModels}
                              imageModels={draft.imageModels}
                              allModels={draft.allModels}
                              loading={refreshing}
                              placeholder={
                                draft.allModels.length > 0
                                  ? "搜索或选择默认生图模型..."
                                  : "填好 Key 点上方「测试并拉取模型」，或点此手动输入"
                              }
                              onSelect={(m) => patchDraft({ defaultModel: m })}
                              onManualAdd={(m) => handleAddManualToDraft(m, "image", true)}
                              onRefresh={handleRefreshDraftModels}
                            />
                          </div>
                        )}
                      </div>

                      {/* 润饰块 */}
                      <div className={`sup-use-block ${draft.supportsText ? "" : "is-off"}`}>
                        <div className="sup-use-head">
                          <label className="sup-use-check">
                            <input
                              type="checkbox"
                              checked={draft.supportsText}
                              onChange={(e) => {
                                patchDraft({ supportsText: e.target.checked });
                                setErrors((prev) => ({ ...prev, cap: undefined }));
                              }}
                            />
                            <span>AI 润饰</span>
                          </label>
                          {!draft.supportsText ? (
                            <span className="sup-hint">不用于润饰</span>
                          ) : isEditingTxt ? (
                            <span className="sup-status-tag st-txt">✓ 当前在用</span>
                          ) : isEditingSaved && savedEditingProfile?.supportsText ? (
                            <button
                              type="button"
                              className="sup-set-role-btn b-txt"
                              onClick={() => onSelectPolish(savedEditingProfile.id)}
                            >
                              设为当前
                            </button>
                          ) : (
                            <span className="sup-hint">保存后可设为当前</span>
                          )}
                        </div>
                        {draft.supportsText && (
                          <div className="sup-mp-wrap">
                            <ModelPicker
                              kind="chat"
                              selectedModel={draft.polishModel}
                              enabledModels={draft.enabledTextModels}
                              customModels={draft.customModels}
                              imageModels={[]}
                              allModels={draft.allModels}
                              loading={refreshing}
                              placeholder={
                                draft.allModels.length > 0
                                  ? "搜索或选择默认润饰模型..."
                                  : "填好 Key 点上方「测试并拉取模型」，或点此手动输入"
                              }
                              onSelect={(m) => patchDraft({ polishModel: m })}
                              onManualAdd={(m) => handleAddManualToDraft(m, "chat", true)}
                              onRefresh={handleRefreshDraftModels}
                            />
                          </div>
                        )}
                      </div>

                      {errors.cap && <div className="sup-err-msg">{errors.cap}</div>}
                    </div>}

                    {draft.protocol !== "comfy-ui" && <div className="sup-models-bar">
                      <span>
                        常用 <strong>{enabledTotal}</strong> · 远端{" "}
                        <strong>{draft.allModels.length}</strong> 个
                        {customCount > 0 ? `（含 ${customCount} 手动）` : ""}
                      </span>
                      <button
                        type="button"
                        className="btn btn-xs"
                        onClick={() => setModelManagerOpen(true)}
                      >
                        管理常用 / 手动模型
                      </button>
                    </div>}
                  </div>
                </div>
              </section>
            )}
          </div>
        </div>

        {/* 底部常驻保存栏 */}
        <footer className="sup-savebar">
          {isEmptyState || !draft ? (
            <>
              <span className="sup-save-status">0 个已配置渠道</span>
              <button
                type="button"
                className="btn btn-sm btn-primary sup-pill-btn"
                onClick={() => {
                  setTplKw("");
                  setTplFilter("all");
                  setTemplateSheetOpen(true);
                }}
              >
                ＋ 搜索模板
              </button>
            </>
          ) : (
            <>
              <div className={`sup-save-status ${isDirty ? "is-dirty" : ""}`}>
                {editorMode === "create"
                  ? "● 新建草稿（未保存）"
                  : isDirty
                    ? "● 有未保存修改"
                    : "✓ 已保存"}
              </div>
              <div className="sup-save-actions">
                {editorMode === "create" ? (
                  <>
                    <button
                      type="button"
                      className="btn btn-xs sup-pill-btn"
                      onClick={handleCancelCreate}
                    >
                      取消
                    </button>
                    <button
                      type="button"
                      className="btn btn-sm btn-primary sup-pill-btn"
                      onClick={() => {
                        void handleSave();
                      }}
                    >
                      保存并添加
                    </button>
                  </>
                ) : (
                  <>
                    {isDirty && savedEditingProfile && (
                      <button
                        type="button"
                        className="btn btn-xs sup-pill-btn"
                        onClick={() => {
                          setDraft(cloneProfile(savedEditingProfile));
                          setErrors({});
                          setTestState(null);
                          onToast("已还原为上次保存的配置", "info");
                        }}
                      >
                        还原
                      </button>
                    )}
                    <button
                      type="button"
                      className="btn btn-sm btn-primary sup-pill-btn"
                      disabled={!isDirty}
                      onClick={() => {
                        void handleSave();
                      }}
                    >
                      保存
                    </button>
                  </>
                )}
              </div>
            </>
          )}
        </footer>
      </div>

      {/* 拖动排序浮影 */}
      {dragGhost && (
        <div
          className="sup-pill is-reordering sup-drag-ghost"
          style={{ left: `${dragGhost.x}px`, top: `${dragGhost.y}px` }}
        >
          <span className="sup-grip" aria-hidden="true">
            ⋮⋮
          </span>
          <ProviderIcon profile={dragGhost.profile} size={16} />
          <span className="sup-pname">{dragGhost.profile.name}</span>
        </div>
      )}

      {/* 模板搜索抽屉 */}
      {templateSheetOpen && (
        <div
          className="sup-sheet-overlay"
          onClick={(e) => {
            if (e.target === e.currentTarget) setTemplateSheetOpen(false);
          }}
        >
          <div className="sup-sheet" role="dialog" aria-modal="true" aria-label="搜索模板">
            <div className="sup-sheet-handle" />
            <div className="sup-sheet-head">
              <div className="sup-sheet-title">
                <span>＋ 全部 {PROVIDER_TEMPLATES.length} 个内置模板</span>
                <button
                  type="button"
                  className="sup-close-x"
                  aria-label="关闭"
                  onClick={() => setTemplateSheetOpen(false)}
                >
                  ✕
                </button>
              </div>
              <input
                className="input sup-input"
                autoFocus
                value={tplKw}
                placeholder="搜索名称、关键词（如 banana、豆包、润饰）…"
                onChange={(e) => setTplKw(e.target.value)}
              />
              <div className="sup-filter-row">
                {(
                  [
                    ["all", `全部 ${PROVIDER_TEMPLATES.length}`],
                    ["image", "生图"],
                    ["text", "润饰"],
                    ["verified", "已实测"]
                  ] as const
                ).map(([k, label]) => (
                  <button
                    key={k}
                    type="button"
                    className={`sup-fchip ${tplFilter === k ? "active" : ""}`}
                    onClick={() => setTplFilter(k)}
                  >
                    {label}
                  </button>
                ))}
              </div>
            </div>

            <div className="sup-sheet-body">
              {templateSheetMatches.main.length === 0 && templateSheetMatches.more.length === 0 ? (
                <div className="sup-sheet-empty">
                  <div>没有匹配「{tplKw}」的内置模板</div>
                  <button
                    type="button"
                    className="sup-tpl-pill"
                    style={{ marginTop: 10 }}
                    onClick={() => startCreateFromTemplate(PROVIDER_TEMPLATES[0])}
                  >
                    <ProviderIcon
                      profile={templateAsPreviewProfile(PROVIDER_TEMPLATES[0])}
                      size={15}
                    />
                    <span>用自定义模板</span>
                  </button>
                </div>
              ) : (
                <>
                  {templateSheetMatches.main.length > 0 && (
                    <>
                      <div className="sup-group-label">
                        常用推荐（{templateSheetMatches.main.length}）
                      </div>
                      <div className="sup-tpl-pills">
                        {templateSheetMatches.main.map((tpl) => {
                          const count = profiles.filter(
                            (p) => resolveBrandTag(p) === tpl.presetTag
                          ).length;
                          return (
                            <button
                              key={tpl.templateId}
                              type="button"
                              className="sup-tpl-pill"
                              title={tpl.note}
                              onClick={() => startCreateFromTemplate(tpl)}
                            >
                              <ProviderIcon profile={templateAsPreviewProfile(tpl)} size={15} />
                              <span>{templateShortName(tpl)}</span>
                              {count > 0 && <span className="sup-added-tag">×{count}</span>}
                            </button>
                          );
                        })}
                      </div>
                    </>
                  )}
                  {templateSheetMatches.more.length > 0 && (
                    <>
                      <div className="sup-group-label">
                        更多内置预设（{templateSheetMatches.more.length}）
                      </div>
                      <div className="sup-tpl-pills">
                        {templateSheetMatches.more.map((tpl) => {
                          const count = profiles.filter(
                            (p) => resolveBrandTag(p) === tpl.presetTag
                          ).length;
                          return (
                            <button
                              key={tpl.templateId}
                              type="button"
                              className="sup-tpl-pill"
                              title={tpl.note}
                              onClick={() => startCreateFromTemplate(tpl)}
                            >
                              <ProviderIcon profile={templateAsPreviewProfile(tpl)} size={15} />
                              <span>{templateShortName(tpl)}</span>
                              {count > 0 && <span className="sup-added-tag">×{count}</span>}
                            </button>
                          );
                        })}
                      </div>
                    </>
                  )}
                </>
              )}
            </div>

            <div className="sup-sheet-foot">
              <span>单击任意模板立即新建</span>
              <button
                type="button"
                className="sup-link-btn"
                onClick={() => setTemplateSheetOpen(false)}
              >
                收起
              </button>
            </div>
          </div>
        </div>
      )}

      {/* 更多操作弹窗 */}
      {moreModalOpen && draft && (
        <div
          className="sup-modal-overlay"
          onClick={(e) => {
            if (e.target === e.currentTarget) setMoreModalOpen(false);
          }}
        >
          <div className="sup-dialog" role="dialog" aria-modal="true" aria-label="更多操作">
            <div className="sup-dlg-title">更多操作</div>
            <div className="sup-dlg-sub">当前渠道「{draft.name || "未命名"}」与配置迁移</div>
            <div className="sup-dlg-actions-col">
              <button
                type="button"
                className="btn btn-sm sup-menu-btn"
                onClick={() => {
                  setMoreModalOpen(false);
                  onExport();
                }}
              >
                导出 API 配置（便携 JSON）
              </button>
              <button
                type="button"
                className="btn btn-sm sup-menu-btn"
                onClick={() => {
                  setMoreModalOpen(false);
                  onImport();
                }}
              >
                导入 API 配置并合并…
              </button>
              <button
                type="button"
                className="btn btn-sm sup-menu-btn"
                onClick={() => {
                  setMoreModalOpen(false);
                  setTplKw("");
                  setTplFilter("all");
                  setTemplateSheetOpen(true);
                }}
              >
                ＋ 从模板新建供应商
              </button>
              <button
                type="button"
                className="btn btn-sm sup-menu-btn"
                onClick={startDuplicateCurrent}
              >
                复制配置为新账号（不带旧 Key）
              </button>
              {isEditingSaved && savedEditingProfile && (
                <button
                  type="button"
                  className="btn btn-sm btn-danger sup-menu-btn"
                  onClick={() => {
                    setMoreModalOpen(false);
                    setDeleteModalOpen(true);
                  }}
                >
                  删除该供应商
                </button>
              )}
              <button
                type="button"
                className="btn btn-sm"
                onClick={() => setMoreModalOpen(false)}
              >
                关闭
              </button>
            </div>
          </div>
        </div>
      )}

      {/* 删除二次确认弹窗 */}
      {deleteModalOpen && isEditingSaved && savedEditingProfile && (
        <div
          className="sup-modal-overlay"
          onClick={(e) => {
            if (e.target === e.currentTarget) setDeleteModalOpen(false);
          }}
        >
          <div className="sup-dialog" role="dialog" aria-modal="true" aria-label="确认删除">
            <div className="sup-dlg-title">删除「{savedEditingProfile.name}」？</div>
            <div className="sup-dlg-body">
              本机保存的 Key 会一起清除；如果它正在用于生图或润饰，会自动切换到剩余可用渠道。
            </div>
            <div className="row gap-6">
              <button
                type="button"
                className="btn btn-sm flex-1"
                onClick={() => setDeleteModalOpen(false)}
              >
                取消
              </button>
              <button
                type="button"
                className="btn btn-sm btn-danger-solid flex-1"
                onClick={async () => {
                  setDeleteModalOpen(false);
                  await onDeleteProfile(savedEditingProfile);
                }}
              >
                确认删除
              </button>
            </div>
          </div>
        </div>
      )}

      {/* 未保存守卫弹窗 */}
      {dirtyGuard && (
        <div className="sup-modal-overlay">
          <div className="sup-dialog" role="dialog" aria-modal="true" aria-label="未保存修改">
            <div className="sup-dlg-title">当前修改还没保存</div>
            <div className="sup-dlg-body">{dirtyGuard.msg}</div>
            <div className="sup-dlg-actions-col">
              <button
                type="button"
                className="btn btn-sm btn-primary"
                onClick={async () => {
                  const fn = dirtyGuard.action;
                  const ok = await handleSave();
                  if (ok) {
                    setDirtyGuard(null);
                    fn();
                  }
                }}
              >
                保存并继续
              </button>
              <div className="row gap-6">
                <button
                  type="button"
                  className="btn btn-sm flex-1"
                  onClick={() => setDirtyGuard(null)}
                >
                  继续编辑
                </button>
                <button
                  type="button"
                  className="btn btn-sm btn-danger flex-1"
                  onClick={() => {
                    const fn = dirtyGuard.action;
                    if (editorMode === "edit" && savedEditingProfile) {
                      setDraft(cloneProfile(savedEditingProfile));
                    }
                    setErrors({});
                    setDirtyGuard(null);
                    fn();
                  }}
                >
                  放弃修改
                </button>
              </div>
            </div>
          </div>
        </div>
      )}

      {/* 常用模型与手动模型管理弹窗 */}
      <ModelManagerModal
        open={modelManagerOpen}
        profile={draft}
        loading={refreshing}
        onRefresh={handleRefreshDraftModels}
        onUpdateProfile={(patch) => patchDraft(patch)}
        onAddManualModel={(modelId, kind) => handleAddManualToDraft(modelId, kind, false)}
        onClose={() => setModelManagerOpen(false)}
      />
    </div>
  );
};

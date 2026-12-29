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
  isSupplierConfigured,
  supplierAdaptationNote,
  supplierCapKind,
  supplierOriginKind,
  supplierPillName,
  type SupplierCapKind
} from "./ProviderSelect";

const TEMPLATE_ORDER_KEY = "cb_supplier_template_order";
const MORE_TEMPLATE_ORDER_KEY = "cb_supplier_more_template_order";

function loadSavedOrder(key: string): string[] {
  try {
    const raw = localStorage.getItem(key);
    if (!raw) return [];
    const parsed = JSON.parse(raw);
    return Array.isArray(parsed) ? parsed.filter((x): x is string => typeof x === "string") : [];
  } catch {
    return [];
  }
}

function saveOrder(key: string, ids: string[]) {
  try {
    if (ids.length === 0) {
      localStorage.removeItem(key);
    } else {
      localStorage.setItem(key, JSON.stringify(ids));
    }
  } catch {
    // ignore
  }
}

function sortTemplatesByIds(
  templates: ProviderTemplate[],
  savedIds: string[]
): ProviderTemplate[] {
  if (savedIds.length === 0) return templates;
  const byId = new Map(templates.map((t) => [t.templateId, t]));
  const out: ProviderTemplate[] = [];
  const used = new Set<string>();
  for (const id of savedIds) {
    const tpl = byId.get(id);
    if (tpl && !used.has(id)) {
      out.push(tpl);
      used.add(id);
    }
  }
  for (const tpl of templates) {
    if (!used.has(tpl.templateId)) {
      out.push(tpl);
    }
  }
  return out;
}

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

function buildDraftFromTemplate(
  tpl: ProviderTemplate,
  existingProfiles: ProviderProfile[]
): ProviderProfile {
  const baseName = tpl.presetTag === "custom" ? "自定义中转" : tpl.name;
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

function templateShortName(tpl: ProviderTemplate): string {
  if (tpl.presetTag === "custom") return "自定义";
  if (tpl.presetTag === "sdwebui") return "本地 SD";
  if (tpl.presetTag === "antdigital") return "蚂蚁数科";
  if (tpl.presetTag === "dashscope") return "百炼";
  if (tpl.presetTag === "ark") return "方舟";
  if (tpl.presetTag === "bigmodel") return "智谱";
  if (tpl.presetTag === "siliconflow") return "硅基";
  if (tpl.presetTag === "hunyuan") return "混元";
  if (tpl.presetTag === "moonshot") return "Kimi";
  if (tpl.presetTag === "longcat") return "LongCat";
  if (tpl.presetTag === "mimo") return "MiMo";
  return tpl.name.replace(/\s*[（(][^）)]*[）)]/g, "").replace(/\s*官方$/, "");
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
  onToast
}) => {
  const [capFilter, setCapFilter] = useState<"all" | Exclude<SupplierCapKind, "none">>("all");
  const [moreCollapsed, setMoreCollapsed] = useState(() => profiles.length > 0);
  const [editorMode, setEditorMode] = useState<"edit" | "create">(() =>
    profiles.length > 0 ? "edit" : "create"
  );
  const [selectedTemplateId, setSelectedTemplateId] = useState<string>("tpl-custom");
  const [draft, setDraft] = useState<ProviderProfile | null>(() => {
    const initial =
      profiles.find((p) => p.id === selectedProfileId) || activeProfile || profiles[0] || null;
    return initial ? cloneProfile(initial) : buildDraftFromTemplate(PROVIDER_TEMPLATES[0], profiles);
  });
  const [showKey, setShowKey] = useState(false);
  const [refreshing, setRefreshing] = useState(false);
  const [manualModelDraft, setManualModelDraft] = useState("");
  const [manualModelKind, setManualModelKind] = useState<"image" | "chat">("image");
  const [modelManagerOpen, setModelManagerOpen] = useState(false);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [reorderMode, setReorderMode] = useState(false);
  const [tplReorderMode, setTplReorderMode] = useState(false);
  const [moreReorderMode, setMoreReorderMode] = useState(false);
  const [templateOrder, setTemplateOrder] = useState<string[]>(() => loadSavedOrder(TEMPLATE_ORDER_KEY));
  const [moreTemplateOrder, setMoreTemplateOrder] = useState<string[]>(() =>
    loadSavedOrder(MORE_TEMPLATE_ORDER_KEY)
  );
  const [workingOrder, setWorkingOrder] = useState<ProviderProfile[] | null>(null);
  const [workingTplOrder, setWorkingTplOrder] = useState<string[] | null>(null);
  const [workingMoreTplOrder, setWorkingMoreTplOrder] = useState<string[] | null>(null);
  const [dragGhost, setDragGhost] = useState<
    | { kind: "profile"; profile: ProviderProfile; x: number; y: number }
    | { kind: "template"; group: "recommended" | "more"; template: ProviderTemplate; x: number; y: number }
    | null
  >(null);

  const dragRef = useRef<{
    kind: "profile" | "template" | "more-template";
    id: string;
    offsetX: number;
    offsetY: number;
    lastSwapTarget: string | null;
    lastSwapAt: number;
    moved: boolean;
  } | null>(null);
  const workingOrderRef = useRef<ProviderProfile[] | null>(null);
  const workingTplOrderRef = useRef<string[] | null>(null);
  const workingMoreTplOrderRef = useRef<string[] | null>(null);
  const profilesRef = useRef(profiles);
  const onReorderRef = useRef(onReorderProfiles);
  profilesRef.current = profiles;
  onReorderRef.current = onReorderProfiles;

  useEffect(() => {
    if (profiles.length <= 1 && reorderMode) {
      setReorderMode(false);
    }
  }, [profiles.length, reorderMode]);

  useEffect(() => {
    if (!reorderMode && !tplReorderMode && !moreReorderMode) {
      dragRef.current = null;
      workingOrderRef.current = null;
      workingTplOrderRef.current = null;
      workingMoreTplOrderRef.current = null;
      setWorkingOrder(null);
      setWorkingTplOrder(null);
      setWorkingMoreTplOrder(null);
      setDragGhost(null);
      return;
    }

    const onPointerMove = (ev: PointerEvent) => {
      const st = dragRef.current;
      if (!st) return;

      if (st.kind === "profile") {
        const list = workingOrderRef.current || profilesRef.current;
        const draggedProfile = list.find((p) => p.id === st.id);
        if (draggedProfile) {
          setDragGhost({
            kind: "profile",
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
        if (st.lastSwapTarget === targetId && now - st.lastSwapAt < 180) return;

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
      } else {
        const isMore = st.kind === "more-template";
        const ids = (isMore ? workingMoreTplOrderRef.current : workingTplOrderRef.current) || [];
        const draggedTpl = PROVIDER_TEMPLATES.find((t) => t.templateId === st.id);
        if (draggedTpl) {
          setDragGhost({
            kind: "template",
            group: isMore ? "more" : "recommended",
            template: draggedTpl,
            x: ev.clientX - st.offsetX,
            y: ev.clientY - st.offsetY
          });
        }
        const attr = isMore ? "data-more-tpl-drag-id" : "data-tpl-drag-id";
        const el = document
          .elementFromPoint(ev.clientX, ev.clientY)
          ?.closest(`[${attr}]`) as HTMLElement | null;
        const targetId = el?.getAttribute(attr) || null;
        if (!targetId || targetId === st.id) {
          if (!targetId) st.lastSwapTarget = null;
          return;
        }
        const now = performance.now();
        if (st.lastSwapTarget === targetId && now - st.lastSwapAt < 180) return;

        const fromIdx = ids.indexOf(st.id);
        const toIdx = ids.indexOf(targetId);
        if (fromIdx < 0 || toIdx < 0 || fromIdx === toIdx) return;

        const next = [...ids];
        const [movedId] = next.splice(fromIdx, 1);
        next.splice(toIdx, 0, movedId);
        st.moved = true;
        st.lastSwapTarget = targetId;
        st.lastSwapAt = now;
        if (isMore) {
          workingMoreTplOrderRef.current = next;
          setWorkingMoreTplOrder(next);
        } else {
          workingTplOrderRef.current = next;
          setWorkingTplOrder(next);
        }
      }
    };

    const onPointerUp = () => {
      const st = dragRef.current;
      if (!st) return;
      const didMove = st.moved;
      const kind = st.kind;
      dragRef.current = null;
      setDragGhost(null);
      if (kind === "profile") {
        const finalOrder = workingOrderRef.current;
        if (didMove && finalOrder) {
          onReorderRef.current(finalOrder);
        }
        workingOrderRef.current = null;
        setWorkingOrder(null);
      } else if (kind === "more-template") {
        const finalIds = workingMoreTplOrderRef.current;
        if (didMove && finalIds) {
          setMoreTemplateOrder(finalIds);
          saveOrder(MORE_TEMPLATE_ORDER_KEY, finalIds);
        }
        workingMoreTplOrderRef.current = null;
        setWorkingMoreTplOrder(null);
      } else {
        const finalIds = workingTplOrderRef.current;
        if (didMove && finalIds) {
          setTemplateOrder(finalIds);
          saveOrder(TEMPLATE_ORDER_KEY, finalIds);
        }
        workingTplOrderRef.current = null;
        setWorkingTplOrder(null);
      }
    };

    window.addEventListener("pointermove", onPointerMove);
    window.addEventListener("pointerup", onPointerUp);
    window.addEventListener("pointercancel", onPointerUp);
    return () => {
      window.removeEventListener("pointermove", onPointerMove);
      window.removeEventListener("pointerup", onPointerUp);
      window.removeEventListener("pointercancel", onPointerUp);
    };
  }, [reorderMode, tplReorderMode, moreReorderMode]);

  const editorCardRef = useRef<HTMLElement | null>(null);

  const savedEditingProfile = useMemo(() => {
    if (editorMode !== "edit") return null;
    return (
      profiles.find((p) => p.id === selectedProfileId) ||
      activeProfile ||
      profiles[0] ||
      null
    );
  }, [editorMode, profiles, selectedProfileId, activeProfile]);

  // 外部切换 selectedProfileId（例如工作台提示未填 Key 跳转）或保存/删除后同步内联编辑卡
  useEffect(() => {
    if (profiles.length === 0) {
      if (editorMode !== "create" || !draft) {
        setEditorMode("create");
        setSelectedTemplateId("tpl-custom");
        setDraft(buildDraftFromTemplate(PROVIDER_TEMPLATES[0], []));
        setMoreCollapsed(false);
      }
      return;
    }
    if (editorMode === "edit" && savedEditingProfile) {
      setDraft(cloneProfile(savedEditingProfile));
      setManualModelDraft("");
      setManualModelKind(
        !savedEditingProfile.supportsImage && savedEditingProfile.supportsText ? "chat" : "image"
      );
      setConfirmDelete(false);
    }
  }, [savedEditingProfile?.id, savedEditingProfile?.allModels.length, profiles.length, editorMode]);

  useEffect(() => {
    if (!confirmDelete) return;
    const t = window.setTimeout(() => setConfirmDelete(false), 3200);
    return () => window.clearTimeout(t);
  }, [confirmDelete]);

  const counts = useMemo(
    () => ({
      all: profiles.length,
      both: profiles.filter((p) => supplierCapKind(p) === "both").length,
      image: profiles.filter((p) => supplierCapKind(p) === "image").length,
      text: profiles.filter((p) => supplierCapKind(p) === "text").length
    }),
    [profiles]
  );

  const visibleConfigured = useMemo(() => {
    const source = workingOrder || profiles;
    return source.filter((p) => capFilter === "all" || supplierCapKind(p) === capFilter);
  }, [workingOrder, profiles, capFilter]);

  const filterTemplateByCap = (tpl: ProviderTemplate) => {
    if (capFilter === "all") return true;
    const k =
      tpl.supportsImage && tpl.supportsText
        ? "both"
        : tpl.supportsImage
          ? "image"
          : "text";
    return k === capFilter;
  };

  const allRecommendedTemplates = useMemo(
    () =>
      sortTemplatesByIds(
        PROVIDER_TEMPLATES.filter((t) => t.group === "recommended"),
        workingTplOrder || templateOrder
      ),
    [workingTplOrder, templateOrder]
  );

  const allMoreTemplates = useMemo(
    () =>
      sortTemplatesByIds(
        PROVIDER_TEMPLATES.filter((t) => t.group === "more"),
        workingMoreTplOrder || moreTemplateOrder
      ),
    [workingMoreTplOrder, moreTemplateOrder]
  );

  const primaryTemplates = useMemo(
    () => allRecommendedTemplates.filter(filterTemplateByCap),
    [allRecommendedTemplates, capFilter]
  );
  const moreTemplates = useMemo(
    () => allMoreTemplates.filter(filterTemplateByCap),
    [allMoreTemplates, capFilter]
  );

  const isDirty = useMemo(() => {
    if (!draft) return false;
    if (editorMode === "create") return true;
    if (!savedEditingProfile) return false;
    return profileSignature(draft) !== profileSignature(savedEditingProfile);
  }, [draft, editorMode, savedEditingProfile]);

  const scrollToEditorOnNarrow = () => {
    if (narrow && editorCardRef.current) {
      editorCardRef.current.scrollIntoView({ behavior: "smooth", block: "nearest" });
    }
  };

  const selectSavedProfile = (p: ProviderProfile) => {
    setEditorMode("edit");
    setSelectedTemplateId("");
    setConfirmDelete(false);
    setShowKey(false);
    onSelectEditId(p.id);
    setDraft(cloneProfile(p));
    setManualModelDraft("");
    setManualModelKind(!p.supportsImage && p.supportsText ? "chat" : "image");
  };

  const startCreateFromTemplate = (tpl: ProviderTemplate) => {
    const next = buildDraftFromTemplate(tpl, profiles);
    setEditorMode("create");
    setSelectedTemplateId(tpl.templateId);
    setDraft(next);
    setShowKey(false);
    setConfirmDelete(false);
    setManualModelDraft("");
    setManualModelKind(!tpl.supportsImage && tpl.supportsText ? "chat" : "image");
    scrollToEditorOnNarrow();
  };

  const startDuplicateCurrent = () => {
    if (!draft) return;
    const cloned: ProviderProfile = {
      ...cloneProfile(draft),
      id: `profile_${Date.now()}`,
      name: suggestInstanceName(draft.name, profiles),
      apiKey: ""
    };
    setEditorMode("create");
    setSelectedTemplateId("");
    setDraft(cloned);
    setShowKey(false);
    setConfirmDelete(false);
    onToast("已复制配置，填写新 Key 后点保存即可新增实例", "info");
  };

  const patchDraft = (patch: Partial<ProviderProfile>) => {
    setDraft((prev) => (prev ? { ...prev, ...patch } : prev));
  };

  const handleRefreshDraftModels = async () => {
    if (!draft || refreshing) return;
    setRefreshing(true);
    try {
      const res = await api.fetchProviderModels(draft);
      const customModels = uniqueStrings(draft.customModels || []);
      const enabledImageModels = uniqueStrings(draft.enabledImageModels || []);
      const enabledTextModels = uniqueStrings(draft.enabledTextModels || []);
      const customImageModels = customModels.filter(
        (m) => enabledImageModels.includes(m) || !enabledTextModels.includes(m)
      );

      if (res.total === 0) {
        onToast("接口返回模型列表为空，请检查地址与 Key 或手动添加模型", "info");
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
      onToast(`已拉取 ${res.total} 个远端模型（生图 ${res.imageModels.length} 个）`, "ok");
    } catch (e) {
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

  const submitQuickManual = () => {
    if (!manualModelDraft.trim()) return;
    handleAddManualToDraft(manualModelDraft, manualModelKind, false);
    setManualModelDraft("");
  };

  const handleSave = async () => {
    if (!draft) return;
    const cleanName = draft.name.trim();
    const cleanUrl = draft.baseUrl.trim();
    if (!cleanName) {
      onToast("请填写供应商名称", "err");
      return;
    }
    if (!cleanUrl || cleanUrl === "https://") {
      onToast("请填写有效的接口地址", "err");
      return;
    }
    const toSave: ProviderProfile = {
      ...draft,
      name: cleanName,
      baseUrl: cleanUrl,
      websiteUrl: (draft.websiteUrl || "").trim(),
      apiKey: draft.apiKey.trim(),
      authCode: (draft.authCode || "").trim()
    };
    await onSaveProfile(toSave);
    setEditorMode("edit");
    setSelectedTemplateId("");
    onSelectEditId(toSave.id);
    setDraft(cloneProfile(toSave));
  };

  const renderPillInner = (p: ProviderProfile, showGrip: boolean) => {
    const origin = supplierOriginKind(p);
    const cap = supplierCapKind(p);
    const showCap = capFilter === "all" && cap !== "none";
    const originLabel = origin === "relay" ? "中转" : origin === "local" ? "本地" : "官方";
    const originChar = origin === "relay" ? "转" : origin === "local" ? "本" : "官";
    const capChar = cap === "both" ? "全" : cap === "image" ? "图" : "文";
    const capDesc =
      cap === "both" ? "生图+润饰" : cap === "image" ? "仅生图" : cap === "text" ? "仅润饰" : "停用";
    return (
      <>
        {showGrip && (
          <span className="supplier-grip" aria-hidden="true">
            ⋮⋮
          </span>
        )}
        <ProviderIcon profile={p} size={15} />
        <span className="supplier-pill-name">{supplierPillName(p, narrow)}</span>
        <span className={`supplier-micro-badge is-${origin}`} title={originLabel}>
          {originChar}
        </span>
        {showCap && (
          <span className={`supplier-micro-badge is-${cap}`} title={capDesc}>
            {capChar}
          </span>
        )}
        {p.id === activeProfile?.id && <span className="dot-mini accent" title="生图使用中" />}
        {p.id === polishProfile?.id && <span className="dot-mini sky" title="润饰使用中" />}
      </>
    );
  };

  const renderConfiguredPill = (p: ProviderProfile) => {
    const origin = supplierOriginKind(p);
    const cap = supplierCapKind(p);
    const originLabel = origin === "relay" ? "中转" : origin === "local" ? "本地" : "官方";
    const capDesc =
      cap === "both" ? "生图+润饰" : cap === "image" ? "仅生图" : cap === "text" ? "仅润饰" : "停用";
    const configured = isSupplierConfigured(p, {
      imageId: activeProfile?.id,
      polishId: polishProfile?.id
    });
    const isSelected = !reorderMode && editorMode === "edit" && savedEditingProfile?.id === p.id;
    const isPlaceholder = dragGhost?.kind === "profile" && dragGhost.profile.id === p.id;

    return (
      <button
        key={p.id}
        type="button"
        data-sup-drag-id={reorderMode ? p.id : undefined}
        className={`supplier-pill ${reorderMode ? "is-reorder-mode" : ""} ${isSelected ? "active" : ""} ${configured ? "" : "is-unconfigured"} ${isPlaceholder ? "is-drag-placeholder" : ""}`}
        title={
          reorderMode
            ? `按住拖动「${p.name}」调整顺序`
            : `${p.name}（${originLabel} · ${capDesc}）\n${hostOf(p.baseUrl)}${configured ? " · 已配置" : " · 未填 Key"}${p.id === activeProfile?.id ? "\n当前生图供应商" : ""}${p.id === polishProfile?.id ? "\n当前润饰供应商" : ""}`
        }
        onPointerDown={(e) => {
          if (!reorderMode || e.button !== 0) return;
          e.preventDefault();
          const rect = e.currentTarget.getBoundingClientRect();
          const offsetX = e.clientX - rect.left;
          const offsetY = e.clientY - rect.top;
          const snapshot = [...profiles];
          workingOrderRef.current = snapshot;
          setWorkingOrder(snapshot);
          dragRef.current = {
            kind: "profile",
            id: p.id,
            offsetX,
            offsetY,
            lastSwapTarget: null,
            lastSwapAt: 0,
            moved: false
          };
          setDragGhost({
            kind: "profile",
            profile: p,
            x: rect.left,
            y: rect.top
          });
        }}
        onClick={() => {
          if (reorderMode) return;
          selectSavedProfile(p);
        }}
      >
        {renderPillInner(p, reorderMode)}
      </button>
    );
  };

  const renderTemplatePillInner = (tpl: ProviderTemplate, showGrip: boolean) => {
    const preview = templateAsPreviewProfile(tpl);
    const cap =
      tpl.supportsImage && tpl.supportsText
        ? "both"
        : tpl.supportsImage
          ? "image"
          : "text";
    const showCap = capFilter === "all";
    const originChar = tpl.origin === "relay" ? "转" : tpl.origin === "local" ? "本" : "官";
    const originLabel = tpl.origin === "relay" ? "中转" : tpl.origin === "local" ? "本地" : "官方";
    const capChar = cap === "both" ? "全" : cap === "image" ? "图" : "文";
    const capDesc = cap === "both" ? "生图+润饰" : cap === "image" ? "仅生图" : "仅润饰";
    return (
      <>
        {showGrip && (
          <span className="supplier-grip" aria-hidden="true">
            ⋮⋮
          </span>
        )}
        <ProviderIcon profile={preview} size={15} />
        <span className="supplier-pill-name">{templateShortName(tpl)}</span>
        <span className={`supplier-micro-badge is-${tpl.origin}`} title={originLabel}>
          {originChar}
        </span>
        {showCap && (
          <span className={`supplier-micro-badge is-${cap}`} title={capDesc}>
            {capChar}
          </span>
        )}
      </>
    );
  };

  const renderTemplatePill = (tpl: ProviderTemplate, group: "recommended" | "more") => {
    const cap =
      tpl.supportsImage && tpl.supportsText
        ? "both"
        : tpl.supportsImage
          ? "image"
          : "text";
    const originLabel = tpl.origin === "relay" ? "中转" : tpl.origin === "local" ? "本地" : "官方";
    const capDesc = cap === "both" ? "生图+润饰" : cap === "image" ? "仅生图" : "仅润饰";
    const reordering = group === "more" ? moreReorderMode : tplReorderMode;
    const isSelected = !reordering && editorMode === "create" && selectedTemplateId === tpl.templateId;
    const isPlaceholder =
      reordering &&
      dragGhost?.kind === "template" &&
      dragGhost.group === group &&
      dragGhost.template.templateId === tpl.templateId;

    return (
      <button
        key={tpl.templateId}
        type="button"
        data-tpl-drag-id={group === "recommended" && reordering ? tpl.templateId : undefined}
        data-more-tpl-drag-id={group === "more" && reordering ? tpl.templateId : undefined}
        className={`supplier-pill supplier-tpl-pill ${reordering ? "is-reorder-mode" : ""} ${isSelected ? "active" : ""} ${isPlaceholder ? "is-drag-placeholder" : ""}`}
        title={
          reordering
            ? `按住拖动「${tpl.name}」调整顺序`
            : `点击基于「${tpl.name}」模板新建实例（${originLabel} · ${capDesc}）\n${tpl.note}`
        }
        onPointerDown={(e) => {
          if (!reordering || e.button !== 0) return;
          e.preventDefault();
          const rect = e.currentTarget.getBoundingClientRect();
          const offsetX = e.clientX - rect.left;
          const offsetY = e.clientY - rect.top;
          if (group === "more") {
            const snapshotIds = allMoreTemplates.map((t) => t.templateId);
            workingMoreTplOrderRef.current = snapshotIds;
            setWorkingMoreTplOrder(snapshotIds);
          } else {
            const snapshotIds = allRecommendedTemplates.map((t) => t.templateId);
            workingTplOrderRef.current = snapshotIds;
            setWorkingTplOrder(snapshotIds);
          }
          dragRef.current = {
            kind: group === "more" ? "more-template" : "template",
            id: tpl.templateId,
            offsetX,
            offsetY,
            lastSwapTarget: null,
            lastSwapAt: 0,
            moved: false
          };
          setDragGhost({
            kind: "template",
            group,
            template: tpl,
            x: rect.left,
            y: rect.top
          });
        }}
        onClick={() => {
          if (reordering) return;
          startCreateFromTemplate(tpl);
        }}
      >
        {renderTemplatePillInner(tpl, reordering)}
      </button>
    );
  };

  const draftOrigin = draft ? supplierOriginKind(draft) : "official";
  const draftCap = draft ? supplierCapKind(draft) : "none";
  const draftNote = draft ? supplierAdaptationNote(draft) : null;
  const isEditingSaved = editorMode === "edit" && !!savedEditingProfile;
  const isEditingImg = isEditingSaved && savedEditingProfile?.id === activeProfile?.id;
  const isEditingTxt = isEditingSaved && savedEditingProfile?.id === polishProfile?.id;
  const balanceBusy = isEditingSaved && !!savedEditingProfile && busyBalanceIds.includes(savedEditingProfile.id);

  const canRefresh =
    !!draft &&
    !refreshing &&
    (draft.protocol === "sd-web-ui"
      ? !!draft.baseUrl.trim()
      : draft.protocol === "running-hub"
        ? !!draft.apiKey.trim()
        : !!draft.baseUrl.trim() && draft.baseUrl.trim() !== "https://" && !!draft.apiKey.trim());

  const customSet = new Set(uniqueStrings(draft?.customModels || []));
  const enabledTotal = uniqueStrings([
    ...(draft?.enabledImageModels || []),
    ...(draft?.enabledTextModels || [])
  ]).length;

  return (
    <>
      <div className="suppliers-layout">
        {/* 左 / 上卡：紧凑胶囊墙（上层已配置实例 + 下层完整供应商模板） */}
        <section className="card supplier-dir-card">
          <div className="row between wrap gap-6 mb-6">
            <span className="label">供应商</span>
            <div className="row gap-4">
              <button
                type="button"
                className="btn btn-xs"
                title="导出便携 API 配置文件（JSON），可用于换机迁移"
                onClick={onExport}
              >
                导出 API
              </button>
              <button
                type="button"
                className="btn btn-xs"
                title="从导出的 API 配置文件导入并合并供应商与 Key"
                onClick={onImport}
              >
                导入 API
              </button>
              <button
                type="button"
                className="btn btn-xs btn-tint"
                title="基于自定义模板在编辑区新建一个供应商"
                onClick={() => startCreateFromTemplate(PROVIDER_TEMPLATES[0])}
              >
                ＋ 自定义
              </button>
            </div>
          </div>

          {/* 能力分类筛选 */}
          <div className="supplier-filter-bar mb-6">
            <div className="supplier-cap-tabs">
              {(
                [
                  ["all", `全部 ${counts.all}`],
                  ["both", `图+文 ${counts.both}`],
                  ["image", `生图 ${counts.image}`],
                  ["text", `润饰 ${counts.text}`]
                ] as const
              ).map(([key, label]) => (
                <button
                  key={key}
                  type="button"
                  className={`supplier-cap-tab ${capFilter === key ? "active" : ""}`}
                  onClick={() => {
                    setCapFilter(key);
                    setReorderMode(false);
                    setTplReorderMode(false);
                    setMoreReorderMode(false);
                  }}
                >
                  {label}
                </button>
              ))}
            </div>
          </div>

          <div className="stack gap-8">
            {/* 1. 已配置实例 */}
            <div className="supplier-group">
              <div className="supplier-group-head">
                <div className="supplier-group-label">
                  已配置 · {visibleConfigured.length}
                  {reorderMode && (
                    <span className="supplier-group-sub is-accent"> · 按住胶囊拖动换位</span>
                  )}
                </div>
                {visibleConfigured.length > 1 && (
                  <button
                    type="button"
                    className={`supplier-sort-toggle ${reorderMode ? "active" : ""}`}
                    title={reorderMode ? "退出排序模式" : "开启胶囊拖动排序"}
                    onClick={() => {
                      setReorderMode((v) => !v);
                      setTplReorderMode(false);
                      setMoreReorderMode(false);
                    }}
                  >
                    {reorderMode ? "✓ 完成排序" : "↕ 排序"}
                  </button>
                )}
              </div>
              {visibleConfigured.length > 0 ? (
                <div className={`supplier-pills ${reorderMode ? "is-reordering" : ""}`}>
                  {visibleConfigured.map(renderConfiguredPill)}
                </div>
              ) : (
                <div className="supplier-inline-empty">
                  {profiles.length === 0
                    ? "尚未配置，点下方任意模板胶囊即可快速添加"
                    : "该分类下暂无已配置实例"}
                </div>
              )}
            </div>

            {/* 2. 完整供应商模板（始终展示全部常用模板，不因已配而抠走） */}
            {primaryTemplates.length > 0 && (
              <div className="supplier-group supplier-more-group">
                <div className="supplier-group-head">
                  <div className="supplier-group-label">
                    供应商模板 · {primaryTemplates.length}
                    {tplReorderMode ? (
                      <span className="supplier-group-sub is-accent"> · 按住胶囊拖动换位</span>
                    ) : (
                      <span className="supplier-group-sub">（点选新建，支持多账号）</span>
                    )}
                  </div>
                  {primaryTemplates.length > 1 && (
                    <div className="row gap-4">
                      {tplReorderMode && templateOrder.length > 0 && (
                        <button
                          type="button"
                          className="supplier-sort-toggle"
                          title="恢复模板默认顺序"
                          onClick={() => {
                            setTemplateOrder([]);
                            saveOrder(TEMPLATE_ORDER_KEY, []);
                          }}
                        >
                          重置
                        </button>
                      )}
                      <button
                        type="button"
                        className={`supplier-sort-toggle ${tplReorderMode ? "active" : ""}`}
                        title={tplReorderMode ? "退出模板排序模式" : "开启模板胶囊拖动排序"}
                        onClick={() => {
                          setTplReorderMode((v) => !v);
                          setReorderMode(false);
                          setMoreReorderMode(false);
                        }}
                      >
                        {tplReorderMode ? "✓ 完成排序" : "↕ 排序"}
                      </button>
                    </div>
                  )}
                </div>
                <div className={`supplier-pills ${tplReorderMode ? "is-reordering" : ""}`}>
                  {primaryTemplates.map((tpl) => renderTemplatePill(tpl, "recommended"))}
                </div>
              </div>
            )}

            {/* 3. 更多内置预设（可折叠 + 同款排序） */}
            {moreTemplates.length > 0 && (
              <div className="supplier-group supplier-more-group">
                <div className="supplier-group-head">
                  <button
                    type="button"
                    className="supplier-more-toggle"
                    style={{ width: "auto", gap: "6px" }}
                    onClick={() => {
                      setMoreCollapsed((v) => {
                        const next = !v;
                        if (next) setMoreReorderMode(false);
                        return next;
                      });
                    }}
                  >
                    <span>
                      更多内置预设 · {moreTemplates.length}
                      {moreReorderMode && (
                        <span className="supplier-group-sub is-accent"> · 按住胶囊拖动换位</span>
                      )}
                    </span>
                    <span>{moreCollapsed ? "展开 ▾" : "收起 ▴"}</span>
                  </button>
                  {!moreCollapsed && moreTemplates.length > 1 && (
                    <div className="row gap-4">
                      {moreReorderMode && moreTemplateOrder.length > 0 && (
                        <button
                          type="button"
                          className="supplier-sort-toggle"
                          title="恢复更多内置预设默认顺序"
                          onClick={() => {
                            setMoreTemplateOrder([]);
                            saveOrder(MORE_TEMPLATE_ORDER_KEY, []);
                          }}
                        >
                          重置
                        </button>
                      )}
                      <button
                        type="button"
                        className={`supplier-sort-toggle ${moreReorderMode ? "active" : ""}`}
                        title={moreReorderMode ? "退出排序模式" : "开启更多内置预设拖动排序"}
                        onClick={() => {
                          setMoreReorderMode((v) => !v);
                          setReorderMode(false);
                          setTplReorderMode(false);
                        }}
                      >
                        {moreReorderMode ? "✓ 完成排序" : "↕ 排序"}
                      </button>
                    </div>
                  )}
                </div>
                {!moreCollapsed && (
                  <div className={`supplier-pills ${moreReorderMode ? "is-reordering" : ""}`}>
                    {moreTemplates.map((tpl) => renderTemplatePill(tpl, "more"))}
                  </div>
                )}
              </div>
            )}
          </div>

          {/* 微标图例 + 加密提示 */}
          <div className="supplier-legend">
            <span className="supplier-legend-item">
              <span className="supplier-micro-badge is-official">官</span>官方
            </span>
            <span className="supplier-legend-item">
              <span className="supplier-micro-badge is-relay">转</span>中转
            </span>
            <span className="supplier-legend-item">
              <span className="supplier-micro-badge is-local">本</span>本地
            </span>
            <span className="supplier-legend-sep">｜</span>
            <span className="supplier-legend-item">
              <span className="supplier-micro-badge is-both">全</span>图+文
            </span>
            <span className="supplier-legend-item">
              <span className="supplier-micro-badge is-image">图</span>生图
            </span>
            <span className="supplier-legend-item">
              <span className="supplier-micro-badge is-text">文</span>润饰
            </span>
          </div>
        </section>

        {/* 右 / 下卡：内联编辑 / 新建草稿区（无弹窗） */}
        {draft && (
          <section className="card" ref={editorCardRef}>
            <div className="supplier-editor-head mb-6">
              <div className="supplier-editor-identity">
                <ProviderIcon profile={draft} size={20} />
                <strong className="supplier-editor-title">
                  {editorMode === "create" ? `新建 · ${draft.name || "供应商"}` : draft.name}
                </strong>
                <span className={`supplier-full-tag is-${draftOrigin}`}>
                  {draftOrigin === "relay" ? "中转" : draftOrigin === "local" ? "本地" : "官方"}
                </span>
                {draftCap !== "none" && (
                  <span className={`supplier-full-tag is-${draftCap}`}>
                    {draftCap === "both" ? "图+文" : draftCap === "image" ? "生图" : "润饰"}
                  </span>
                )}
                {isDirty && (
                  <span className="supplier-dirty-badge">
                    {editorMode === "create" ? "新建草稿" : "未保存"}
                  </span>
                )}
              </div>

              <span className="row wrap gap-4">
                {isEditingSaved && savedEditingProfile && (
                  <>
                    {draft.supportsImage && (
                      <button
                        type="button"
                        className={`btn btn-xs ${isEditingImg ? "btn-tint" : ""}`}
                        disabled={isEditingImg}
                        title={isEditingImg ? "当前生图供应商" : "设为当前生图供应商"}
                        onClick={() => onSelectImage(savedEditingProfile.id)}
                      >
                        {isEditingImg ? "● 生图" : "设为生图"}
                      </button>
                    )}
                    {draft.supportsText && (
                      <button
                        type="button"
                        className={`btn btn-xs ${isEditingTxt ? "btn-sky" : ""}`}
                        disabled={isEditingTxt}
                        title={isEditingTxt ? "当前润饰供应商" : "设为当前 AI 润饰供应商"}
                        onClick={() => onSelectPolish(savedEditingProfile.id)}
                      >
                        {isEditingTxt ? "● 润饰" : "设为润饰"}
                      </button>
                    )}
                    <button
                      type="button"
                      className="btn btn-xs"
                      disabled={
                        balanceBusy ||
                        !maySupportBalance(savedEditingProfile) ||
                        (savedEditingProfile.protocol !== "sd-web-ui" &&
                          !savedEditingProfile.apiKey.trim())
                      }
                      title={
                        !maySupportBalance(savedEditingProfile)
                          ? "该平台暂不支持 API 余额查询"
                          : "查询当前供应商账户余额"
                      }
                      onClick={() => onQueryBalance(savedEditingProfile)}
                    >
                      {balanceBusy ? "查询中…" : "查余额"}
                    </button>
                    <button
                      type="button"
                      className="btn btn-xs"
                      title="复制当前配置作为新草稿（方便同平台添加多账号）"
                      onClick={startDuplicateCurrent}
                    >
                      复制
                    </button>
                  </>
                )}
                {(draft.websiteUrl || "").trim() && (
                  <button
                    type="button"
                    className="btn btn-xs btn-sky"
                    title={`打开官网：${draft.websiteUrl}`}
                    onClick={() => onOpenWebsite(draft.websiteUrl)}
                  >
                    官网 ↗
                  </button>
                )}
              </span>
            </div>

            {draftNote && (
              <div className={`supplier-note-banner is-${draftNote.tone} mb-6`}>
                {draftNote.text}
              </div>
            )}

            {isEditingSaved &&
              savedEditingProfile &&
              (balances[savedEditingProfile.id] || balanceErrors[savedEditingProfile.id]) && (
                <div className="supplier-balance-bar mb-6">
                  {balanceErrors[savedEditingProfile.id] ? (
                    <span className="balance-err">{balanceErrors[savedEditingProfile.id]}</span>
                  ) : (
                    <>
                      <span
                        className={
                          balances[savedEditingProfile.id].supported
                            ? "balance-value"
                            : "balance-muted"
                        }
                      >
                        余额：{balances[savedEditingProfile.id].summary}
                      </span>
                      {balances[savedEditingProfile.id].detail && (
                        <span className="balance-detail">
                          {balances[savedEditingProfile.id].detail}
                        </span>
                      )}
                    </>
                  )}
                </div>
              )}

            <div className="stack gap-8">
              <label className="field">
                <span>名称</span>
                <input
                  className="input"
                  value={draft.name}
                  onChange={(e) => patchDraft({ name: e.target.value })}
                  placeholder="例如：Tokeness-主号 / DeepSeek"
                />
              </label>

              <div className="field">
                <span>协议</span>
                <div className="segmented compact">
                  {(["open-ai-compat", "gemini", "running-hub", "sd-web-ui"] as ProviderProtocol[]).map(
                    (proto) => (
                      <button
                        key={proto}
                        type="button"
                        className={`seg-btn ${draft.protocol === proto ? "active" : ""}`}
                        onClick={() => patchDraft({ protocol: proto })}
                      >
                        {proto === "open-ai-compat"
                          ? "OpenAI 兼容"
                          : proto === "gemini"
                            ? "Gemini 原生"
                            : proto === "running-hub"
                              ? "RunningHub"
                              : "本地 SD"}
                      </button>
                    )
                  )}
                </div>
              </div>

              <div className="field">
                <span>支持能力</span>
                <div className="cap-row">
                  <label className="check-label">
                    <input
                      type="checkbox"
                      checked={draft.supportsImage}
                      onChange={(e) => patchDraft({ supportsImage: e.target.checked })}
                    />
                    <span>支持生图</span>
                  </label>
                  <label className="check-label">
                    <input
                      type="checkbox"
                      checked={draft.supportsText}
                      onChange={(e) => patchDraft({ supportsText: e.target.checked })}
                    />
                    <span>支持 AI 润饰</span>
                  </label>
                </div>
              </div>

              <label className="field">
                <span>接口地址</span>
                <input
                  className="input"
                  value={draft.baseUrl}
                  onChange={(e) => {
                    const val = e.target.value;
                    const lower = val.toLowerCase();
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
                  placeholder={
                    draft.protocol === "running-hub"
                      ? "https://www.runninghub.cn"
                      : draft.protocol === "sd-web-ui"
                        ? "http://127.0.0.1:7860"
                        : "https://relay.example.com/v1"
                  }
                />
              </label>

              {draft.protocol === "sd-web-ui" && (
                <div className="backup-hint">
                  本地 SD WebUI / Forge 启动参数请加上 <code>--api</code>（默认端口{" "}
                  <code>http://127.0.0.1:7860</code>），请求自动直连绕过系统代理。
                </div>
              )}

              <label className="field">
                <span>官网 / 充值网址（可选）</span>
                <div className="row gap-6">
                  <input
                    className="input flex-1"
                    value={draft.websiteUrl || ""}
                    onChange={(e) => patchDraft({ websiteUrl: e.target.value })}
                    placeholder="https://tokeness.ai"
                  />
                  <button
                    type="button"
                    className="btn btn-sm"
                    disabled={!(draft.websiteUrl || "").trim()}
                    onClick={() => onOpenWebsite(draft.websiteUrl)}
                  >
                    打开官网 ↗
                  </button>
                </div>
              </label>

              <label className="field">
                <span>
                  {draft.protocol === "sd-web-ui"
                    ? "API Key（本地 SD 可留空；若开了 --api-auth 可填 用户名:密码）"
                    : "API Key（本机 DPAPI 加密保存）"}
                </span>
                <div className="row gap-6">
                  <input
                    className="input flex-1"
                    type={showKey ? "text" : "password"}
                    value={draft.apiKey}
                    onChange={(e) => patchDraft({ apiKey: e.target.value })}
                    placeholder={
                      draft.protocol === "sd-web-ui" ? "可留空（或填 user:pass）" : "sk-..."
                    }
                  />
                  <button
                    type="button"
                    className="btn btn-sm"
                    onClick={() => setShowKey((v) => !v)}
                  >
                    {showKey ? "隐藏" : "显示"}
                  </button>
                </div>
              </label>

              {draft.protocol === "running-hub" && (
                <label className="field">
                  <span>AI 应用 ID / 附加授权码（选填）</span>
                  <input
                    className="input"
                    value={draft.authCode || ""}
                    onChange={(e) => patchDraft({ authCode: e.target.value })}
                    placeholder="留空走标准模型 OpenAPI v2；填 webappId 走 AI 应用（支持 webappId:提示词节点:图片节点）"
                  />
                </label>
              )}

              {/* 模型管理：支持未保存的新建草稿直接刷新与挑选 */}
              <div className="supplier-model-box">
                <div className="supplier-model-head">
                  <div className="supplier-refresh-info">
                    <strong>模型管理</strong>
                    <span className="muted-xs">
                      已启用 {enabledTotal} 个 · 远端 {draft.allModels.length} 个
                      {customSet.size > 0 ? `（含 ${customSet.size} 手动）` : ""}
                    </span>
                  </div>
                  <div className="row gap-4">
                    <button
                      type="button"
                      className="btn btn-xs btn-tint"
                      disabled={!canRefresh}
                      onClick={handleRefreshDraftModels}
                    >
                      {refreshing ? "拉取中…" : "↻ 刷新远端"}
                    </button>
                    <button
                      type="button"
                      className="btn btn-xs btn-sky"
                      onClick={() => setModelManagerOpen(true)}
                    >
                      ⚙ 挑选模型
                    </button>
                  </div>
                </div>

                <div className="model-manual-add-row">
                  <input
                    className="input input-sm flex-1"
                    type="text"
                    value={manualModelDraft}
                    onChange={(e) => setManualModelDraft(e.target.value)}
                    placeholder={
                      draft.protocol === "running-hub"
                        ? "粘贴 RunningHub 接口 URL，或「中文名 | 接口路径」"
                        : "手动输入模型 ID（刷新不会删除）"
                    }
                    onKeyDown={(e) => {
                      if (e.key === "Enter") {
                        e.preventDefault();
                        submitQuickManual();
                      }
                    }}
                  />
                  <div className="segmented compact manual-kind-seg">
                    <button
                      type="button"
                      className={`seg-btn ${manualModelKind === "image" ? "active" : ""}`}
                      onClick={() => setManualModelKind("image")}
                    >
                      生图
                    </button>
                    <button
                      type="button"
                      className={`seg-btn ${manualModelKind === "chat" ? "active" : ""}`}
                      onClick={() => setManualModelKind("chat")}
                    >
                      对话
                    </button>
                  </div>
                  <button
                    type="button"
                    className="btn btn-xs btn-primary"
                    disabled={!manualModelDraft.trim()}
                    onClick={submitQuickManual}
                  >
                    ＋ 添加
                  </button>
                </div>
              </div>

              {draft.supportsImage && (
                <div className="field">
                  <span>
                    默认生图模型（已启用 {(draft.enabledImageModels || []).length} / 远端{" "}
                    {draft.allModels.length}）
                  </span>
                  <ModelPicker
                    selectedModel={draft.defaultModel}
                    enabledModels={draft.enabledImageModels}
                    customModels={draft.customModels}
                    imageModels={draft.imageModels}
                    allModels={draft.allModels}
                    loading={refreshing}
                    placeholder="选择或搜索生图模型..."
                    onSelect={(m) => patchDraft({ defaultModel: m })}
                    onManualAdd={(m) => handleAddManualToDraft(m, "image", true)}
                    onRefresh={handleRefreshDraftModels}
                  />
                </div>
              )}

              {draft.supportsText && (
                <div className="field">
                  <span>
                    默认 AI 润饰模型（已启用 {(draft.enabledTextModels || []).length} / 对话模型）
                  </span>
                  <ModelPicker
                    kind="chat"
                    selectedModel={draft.polishModel}
                    enabledModels={draft.enabledTextModels}
                    customModels={draft.customModels}
                    imageModels={[]}
                    allModels={draft.allModels}
                    loading={refreshing}
                    placeholder="获取并选择润饰用的对话模型..."
                    onSelect={(m) => patchDraft({ polishModel: m })}
                    onManualAdd={(m) => handleAddManualToDraft(m, "chat", true)}
                    onRefresh={handleRefreshDraftModels}
                  />
                </div>
              )}

              {!draft.supportsImage && !draft.supportsText && (
                <div className="backup-hint">
                  已关闭全部能力，该供应商不会出现在工作台的下拉选择中。
                </div>
              )}

              <div className="row between gap-6 pt-4">
                {isEditingSaved && savedEditingProfile ? (
                  <button
                    type="button"
                    className={`btn btn-sm ${confirmDelete ? "btn-danger-solid" : "btn-danger"}`}
                    onClick={() => {
                      if (confirmDelete) {
                        setConfirmDelete(false);
                        onDeleteProfile(savedEditingProfile);
                      } else {
                        setConfirmDelete(true);
                      }
                    }}
                  >
                    {confirmDelete ? "确认删除" : "删除"}
                  </button>
                ) : (
                  <button
                    type="button"
                    className="btn btn-sm"
                    disabled={profiles.length === 0}
                    onClick={() => {
                      const back = activeProfile || profiles[0];
                      if (back) selectSavedProfile(back);
                    }}
                  >
                    取消新建
                  </button>
                )}

                <div className="row gap-6">
                  {isEditingSaved && isDirty && savedEditingProfile && (
                    <button
                      type="button"
                      className="btn btn-sm"
                      onClick={() => setDraft(cloneProfile(savedEditingProfile))}
                    >
                      还原
                    </button>
                  )}
                  <button
                    type="button"
                    className="btn btn-sm btn-primary"
                    onClick={handleSave}
                  >
                    {editorMode === "create" ? "保存并添加到已配置" : "保存"}
                  </button>
                </div>
              </div>
            </div>
          </section>
        )}
      </div>

      {dragGhost && (
        <div
          className="supplier-pill is-reorder-mode supplier-drag-ghost"
          style={{
            left: `${dragGhost.x}px`,
            top: `${dragGhost.y}px`
          }}
        >
          {dragGhost.kind === "profile"
            ? renderPillInner(dragGhost.profile, true)
            : renderTemplatePillInner(dragGhost.template, true)}
        </div>
      )}

      <ModelManagerModal
        open={modelManagerOpen}
        profile={draft}
        loading={refreshing}
        onRefresh={handleRefreshDraftModels}
        onUpdateProfile={(patch) => patchDraft(patch)}
        onAddManualModel={(modelId, kind) => handleAddManualToDraft(modelId, kind, false)}
        onClose={() => setModelManagerOpen(false)}
      />
    </>
  );
};

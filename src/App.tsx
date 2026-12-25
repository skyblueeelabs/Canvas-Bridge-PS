import React, { useEffect, useMemo, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { api } from "./api";
import { ModelPicker } from "./components/ModelPicker";
import { CompareModal } from "./components/CompareModal";
import type {
  AppSettings,
  BridgeStatus,
  CapturedImage,
  DockMode,
  GeneratedImage,
  GenerationTask,
  PromptPreset,
  ProviderProfile,
  ProviderProtocol,
  ReferenceImageItem
} from "./types";

type TabId = "workspace" | "history" | "settings";

const ASPECT_OPTIONS = ["auto", "1:1", "16:9", "9:16", "4:3", "3:4", "3:2", "2:3"];
const TIER_OPTIONS = ["1K", "2K", "4K"];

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

export const App: React.FC = () => {
  const [tab, setTab] = useState<TabId>("workspace");
  const [settings, setSettings] = useState<AppSettings | null>(null);
  const [presets, setPresets] = useState<PromptPreset[]>([]);
  const [tasks, setTasks] = useState<GenerationTask[]>([]);
  const [bridge, setBridge] = useState<BridgeStatus>({
    connected: false,
    port: 27182,
    doc: { hasDocument: false },
    psWindowFound: false
  });

  // Workspace states
  const [selectedModel, setSelectedModel] = useState("");
  const [capture, setCapture] = useState<CapturedImage | null>(null);
  const [refs, setRefs] = useState<ReferenceImageItem[]>([]);
  const [prompt, setPrompt] = useState("");
  const [aspectRatio, setAspectRatio] = useState("auto");
  const [resolutionTier, setResolutionTier] = useState("1K");
  const [count, setCount] = useState(1);
  const [fitMode, setFitMode] = useState<"selection" | "canvas" | "center">("selection");
  const [autoPlace, setAutoPlace] = useState(true);

  // UI feedback states
  const [busyCapture, setBusyCapture] = useState(false);
  const [busyModels, setBusyModels] = useState(false);
  const [modelPickerTarget, setModelPickerTarget] = useState<"workspace" | "settings" | null>(null);
  const [toast, setToast] = useState<{ text: string; tone: "info" | "ok" | "err" } | null>(null);
  const [showKey, setShowKey] = useState(false);
  const [editingProfileId, setEditingProfileId] = useState<string>("");
  const [presetTitleInput, setPresetTitleInput] = useState("");
  const [savingPreset, setSavingPreset] = useState(false);
  const [compareState, setCompareState] = useState<{
    open: boolean;
    image: GeneratedImage | null;
    task: GenerationTask | null;
  }>({ open: false, image: null, task: null });

  const fileInputRef = useRef<HTMLInputElement | null>(null);
  const toastTimer = useRef<number | null>(null);

  const showToast = (text: string, tone: "info" | "ok" | "err" = "info") => {
    setToast({ text, tone });
    if (toastTimer.current) window.clearTimeout(toastTimer.current);
    toastTimer.current = window.setTimeout(() => setToast(null), 3200);
  };

  useEffect(() => {
    (async () => {
      try {
        const [s, p, t, st] = await Promise.all([
          api.getSettings(),
          api.getPresets(),
          api.getTasks(),
          api.getBridgeStatus()
        ]);
        setSettings(s);
        setPresets(p);
        setTasks(t);
        setBridge(st);
        setAutoPlace(s.autoPlaceAfterGen);
        setFitMode(s.defaultFitMode || "selection");
        const active = s.profiles.find((x) => x.id === s.activeProfileId) || s.profiles[0];
        if (active) {
          setSelectedModel(active.defaultModel || active.imageModels[0] || active.allModels[0] || "");
          setEditingProfileId(active.id);
        }
      } catch (e) {
        showToast(`初始化失败: ${String(e)}`, "err");
      }
    })();

    let unlistenStatus: (() => void) | null = null;
    let unlistenTask: (() => void) | null = null;

    listen<BridgeStatus>("ps:status", (ev) => {
      setBridge(ev.payload);
    }).then((fn) => {
      unlistenStatus = fn;
    });

    listen<GenerationTask>("task:updated", (ev) => {
      const updated = ev.payload;
      setTasks((prev) => {
        const idx = prev.findIndex((x) => x.id === updated.id);
        if (idx >= 0) {
          const next = [...prev];
          next[idx] = updated;
          return next;
        }
        return [updated, ...prev].slice(0, 40);
      });
    }).then((fn) => {
      unlistenTask = fn;
    });

    return () => {
      if (unlistenStatus) unlistenStatus();
      if (unlistenTask) unlistenTask();
    };
  }, []);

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

  const activeProfile = useMemo(() => {
    if (!settings) return null;
    return settings.profiles.find((p) => p.id === settings.activeProfileId) || settings.profiles[0] || null;
  }, [settings]);

  const editingProfile = useMemo(() => {
    if (!settings) return null;
    return settings.profiles.find((p) => p.id === editingProfileId) || activeProfile;
  }, [settings, editingProfileId, activeProfile]);

  const persistSettings = async (next: AppSettings, quiet = false) => {
    setSettings(next);
    try {
      await api.saveSettings(next);
      if (!quiet) showToast("设置已保存", "ok");
    } catch (e) {
      showToast(`保存失败: ${String(e)}`, "err");
    }
  };

  const handleSelectProfile = async (profileId: string) => {
    if (!settings) return;
    const p = settings.profiles.find((x) => x.id === profileId);
    if (!p) return;
    const nextModel = p.defaultModel || p.imageModels[0] || p.allModels[0] || "";
    setSelectedModel(nextModel);
    await persistSettings({ ...settings, activeProfileId: profileId }, true);
  };

  const handleSelectModel = async (model: string, targetProfileId?: string) => {
    if (!settings) return;
    const pid = targetProfileId || activeProfile?.id;
    if (!pid) return;
    if (activeProfile && pid === activeProfile.id) {
      setSelectedModel(model);
    }
    const profiles = settings.profiles.map((p) =>
      p.id === pid ? { ...p, defaultModel: model } : p
    );
    await persistSettings({ ...settings, profiles }, true);
    showToast(`已选择模型：${model}`, "ok");
  };

  const handleRefreshModels = async (targetProfile?: ProviderProfile) => {
    const prof = targetProfile || activeProfile;
    if (!prof || !settings) return;
    setBusyModels(true);
    try {
      const res = await api.fetchProviderModels(prof);
      const nextDefault =
        prof.defaultModel && res.allModels.includes(prof.defaultModel)
          ? prof.defaultModel
          : res.imageModels[0] || res.allModels[0] || prof.defaultModel;
      const profiles = settings.profiles.map((p) =>
        p.id === prof.id
          ? {
              ...p,
              imageModels: res.imageModels,
              allModels: res.allModels,
              defaultModel: nextDefault
            }
          : p
      );
      await persistSettings({ ...settings, profiles }, true);
      if (activeProfile && prof.id === activeProfile.id && nextDefault) {
        setSelectedModel(nextDefault);
      }
      showToast(`已拉取 ${res.total} 个模型（识别生图模型 ${res.imageModels.length} 个）`, "ok");
    } catch (e) {
      showToast(String(e), "err");
    } finally {
      setBusyModels(false);
    }
  };

  const handleCapture = async (mode: "auto" | "selection" | "document") => {
    setBusyCapture(true);
    try {
      const res = await api.captureFromPs(mode, settings?.captureMaxEdge);
      setCapture(res);
      setFitMode(res.isSelection ? "selection" : "canvas");
      showToast(`已捕获${res.isSelection ? "选区" : "整图"} ${res.width}×${res.height}`, "ok");
    } catch (e) {
      showToast(String(e), "err");
    } finally {
      setBusyCapture(false);
    }
  };

  const addReferenceFile = (file: File) => {
    const reader = new FileReader();
    reader.onload = () => {
      const dataUrl = String(reader.result || "");
      setRefs((prev) => [
        ...prev.slice(0, 5),
        {
          id: `ref_${Date.now()}_${Math.random().toString(36).slice(2, 6)}`,
          name: file.name || "reference.png",
          mime: file.type || "image/png",
          base64: dataUrl,
          previewUrl: dataUrl
        }
      ]);
    };
    reader.readAsDataURL(file);
  };

  const handleGenerate = async () => {
    if (!activeProfile) {
      showToast("请先配置一个 AI 渠道", "err");
      setTab("settings");
      return;
    }
    if (!activeProfile.apiKey.trim()) {
      showToast("当前渠道尚未填写 API Key，请先在「渠道设置」中填写", "err");
      setEditingProfileId(activeProfile.id);
      setTab("settings");
      return;
    }
    if (!selectedModel.trim()) {
      showToast("请先选择一个生图模型", "err");
      setModelPickerTarget("workspace");
      return;
    }
    if (!prompt.trim()) {
      showToast("请输入提示词", "err");
      return;
    }

    try {
      await api.submitGeneration({
        profileId: activeProfile.id,
        model: selectedModel.trim(),
        prompt: prompt.trim(),
        aspectRatio,
        size: "auto",
        resolutionTier,
        count,
        captureId: capture?.id ?? null,
        captureBounds: capture?.bounds ?? null,
        referenceImages: refs.map((r) => ({ name: r.name, mime: r.mime, base64: r.base64 })),
        autoPlace,
        fitMode
      });
      showToast("已提交生成任务", "info");
    } catch (e) {
      showToast(String(e), "err");
    }
  };

  const handlePlace = async (task: GenerationTask, img: GeneratedImage, overrideFit?: string) => {
    try {
      await api.placeImageToPs({
        imageId: img.id,
        layerName: `AI · ${task.model}`,
        fitMode: overrideFit || task.fitMode || fitMode,
        bounds: task.captureBounds ?? null,
        taskId: task.id
      });
      setTasks((prev) => prev.map((t) => (t.id === task.id ? { ...t, placed: true } : t)));
      showToast("已回贴到 Photoshop 新图层", "ok");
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

  const updateEditingProfile = (patch: Partial<ProviderProfile>) => {
    if (!settings || !editingProfile) return;
    const profiles = settings.profiles.map((p) =>
      p.id === editingProfile.id ? { ...p, ...patch } : p
    );
    setSettings({ ...settings, profiles });
  };

  const addNewProfile = (template: "custom-openai" | "custom-gemini" | "openai" | "gemini") => {
    if (!settings) return;
    const id = `profile_${Date.now()}`;
    const map: Record<typeof template, ProviderProfile> = {
      "custom-openai": {
        id,
        name: "新自定义中转 (OpenAI)",
        protocol: "open-ai-compat",
        presetTag: "custom",
        baseUrl: "https://",
        apiKey: "",
        defaultModel: "",
        imageModels: [],
        allModels: []
      },
      "custom-gemini": {
        id,
        name: "新自定义中转 (Gemini)",
        protocol: "gemini",
        presetTag: "custom",
        baseUrl: "https://",
        apiKey: "",
        defaultModel: "",
        imageModels: [],
        allModels: []
      },
      openai: {
        id,
        name: "OpenAI 官方",
        protocol: "open-ai-compat",
        presetTag: "openai",
        baseUrl: "https://api.openai.com/v1",
        apiKey: "",
        defaultModel: "gpt-image-1",
        imageModels: ["gpt-image-1", "gpt-image-1-mini", "dall-e-3"],
        allModels: ["gpt-image-1", "gpt-image-1-mini", "dall-e-3"]
      },
      gemini: {
        id,
        name: "Google Gemini 官方",
        protocol: "gemini",
        presetTag: "gemini",
        baseUrl: "https://generativelanguage.googleapis.com",
        apiKey: "",
        defaultModel: "gemini-2.5-flash-image-preview",
        imageModels: ["gemini-2.5-flash-image-preview", "imagen-3.0-generate-002"],
        allModels: ["gemini-2.5-flash-image-preview", "imagen-3.0-generate-002"]
      }
    };
    const nextProfile = map[template];
    const nextSettings = { ...settings, profiles: [...settings.profiles, nextProfile] };
    setEditingProfileId(id);
    persistSettings(nextSettings, true);
  };

  const deleteEditingProfile = () => {
    if (!settings || !editingProfile || settings.profiles.length <= 1) return;
    const remaining = settings.profiles.filter((p) => p.id !== editingProfile.id);
    const activeProfileId =
      settings.activeProfileId === editingProfile.id ? remaining[0].id : settings.activeProfileId;
    setEditingProfileId(remaining[0].id);
    persistSettings({ ...settings, profiles: remaining, activeProfileId }, false);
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
    await api.savePresets(next);
    showToast("已保存提示词预设", "ok");
  };

  const handleDeletePreset = async (id: string) => {
    const next = presets.filter((p) => p.id !== id);
    setPresets(next);
    await api.savePresets(next);
  };

  const activeTasks = tasks.slice(0, 6);

  return (
    <div className="shell">
      {/* Top Status & Smart Dock Bar */}
      <header className="topbar">
        <div className="ps-pill" title={bridge.doc.title || "Photoshop 桥接状态"}>
          <span className={`dot ${bridge.connected ? "ok" : ""}`} />
          <span className="ps-pill-text">
            {bridge.connected
              ? bridge.doc.hasDocument
                ? `${bridge.doc.title} (${bridge.doc.width}×${bridge.doc.height}${bridge.doc.hasSelection ? " · 选区" : ""})`
                : "PS 已连接（无文档）"
              : "等待 PS 桥接"}
          </span>
        </div>
        <div className="row gap-4">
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
          <button
            type="button"
            className="btn btn-xs"
            onClick={handleSnap}
            title="立即吸附到 Photoshop 窗口右侧"
          >
            贴边PS
          </button>
        </div>
      </header>

      {/* Main 3-Tab Nav */}
      <nav className="tabs">
        <button
          type="button"
          className={`tab ${tab === "workspace" ? "active" : ""}`}
          onClick={() => setTab("workspace")}
        >
          工作台
        </button>
        <button
          type="button"
          className={`tab ${tab === "history" ? "active" : ""}`}
          onClick={() => setTab("history")}
        >
          历史 ({tasks.length})
        </button>
        <button
          type="button"
          className={`tab ${tab === "settings" ? "active" : ""}`}
          onClick={() => setTab("settings")}
        >
          渠道设置
        </button>
      </nav>

      {/* Main Scrollable Area */}
      <main className="main">
        {tab === "workspace" && (
          <div className="stack gap-10">
            {/* 1. Channel + Searchable Model Selector */}
            <section className="card">
              <div className="row between mb-6">
                <span className="label">AI 渠道与模型</span>
                <button
                  type="button"
                  className="link-btn"
                  onClick={() => {
                    if (activeProfile) setEditingProfileId(activeProfile.id);
                    setTab("settings");
                  }}
                >
                  管理渠道
                </button>
              </div>
              <div className="channel-chips">
                {settings?.profiles.map((p) => (
                  <button
                    key={p.id}
                    type="button"
                    className={`chip ${p.id === activeProfile?.id ? "active" : ""}`}
                    onClick={() => handleSelectProfile(p.id)}
                  >
                    {p.name}
                  </button>
                ))}
              </div>
              <div className="model-trigger-row">
                <button
                  type="button"
                  className="model-trigger"
                  onClick={() => setModelPickerTarget("workspace")}
                >
                  <span className="model-trigger-name">
                    {selectedModel || "点击选择或搜索生图模型..."}
                  </span>
                  <span className="model-trigger-arrow">搜索全部 ▾</span>
                </button>
                <button
                  type="button"
                  className="btn btn-sm"
                  disabled={busyModels || !activeProfile}
                  onClick={() => handleRefreshModels()}
                  title="从当前渠道拉取全量模型列表"
                >
                  {busyModels ? "..." : "刷新"}
                </button>
              </div>
              {activeProfile && activeProfile.imageModels.length > 0 && (
                <div className="model-quick-chips">
                  {activeProfile.imageModels.map((m) => (
                    <button
                      key={m}
                      type="button"
                      className={`model-chip ${m === selectedModel ? "active" : ""}`}
                      onClick={() => handleSelectModel(m, activeProfile.id)}
                      title={m}
                    >
                      {m}
                    </button>
                  ))}
                </div>
              )}
            </section>

            {/* 2. PS Capture & Reference Images */}
            <section className="card">
              <div className="row between mb-6">
                <span className="label">
                  画布输入 {capture ? `(${capture.isSelection ? "选区" : "整图"} ${capture.width}×${capture.height})` : "（可选，不抓则为文生图）"}
                </span>
                <div className="row gap-4">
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
                    {capture.isSelection ? "选区" : "整图"} · {capture.bounds.width}×{capture.bounds.height}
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
                  <span>有选区时自动按选区坐标抓取并支持精准回贴</span>
                </button>
              )}

              {/* Reference images */}
              <div className="ref-strip">
                <input
                  ref={fileInputRef}
                  type="file"
                  accept="image/*"
                  multiple
                  hidden
                  onChange={(e) => {
                    for (const f of Array.from(e.target.files || [])) addReferenceFile(f);
                    e.target.value = "";
                  }}
                />
                <button
                  type="button"
                  className="ref-add-btn"
                  onClick={() => fileInputRef.current?.click()}
                  title="添加本地参考图，或直接按 Ctrl+V 粘贴剪贴板图片"
                >
                  + 参考图 / Ctrl+V
                </button>
                {refs.map((r) => (
                  <div key={r.id} className="ref-thumb">
                    <img src={r.previewUrl} alt={r.name} />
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
            </section>

            {/* 3. Prompt + Parameters + Generate */}
            <section className="card">
              <div className="row between mb-6">
                <span className="label">提示词</span>
                <div className="row gap-4">
                  <button
                    type="button"
                    className="link-btn"
                    onClick={() => setSavingPreset((v) => !v)}
                  >
                    + 存预设
                  </button>
                  {prompt && (
                    <button type="button" className="link-btn" onClick={() => setPrompt("")}>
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

              {presets.length > 0 && (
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

              <textarea
                className="textarea"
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
                  <div className="param-cell" style={{ width: 96 }}>
                    <span>张数</span>
                    <div className="segmented compact">
                      {[1, 2, 4].map((n) => (
                        <button
                          key={n}
                          type="button"
                          className={`seg-btn ${count === n ? "active" : ""}`}
                          onClick={() => setCount(n)}
                        >
                          {n}
                        </button>
                      ))}
                    </div>
                  </div>
                </div>

                <div className="row between wrap gap-6">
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

              <button type="button" className="btn btn-primary btn-run" onClick={handleGenerate}>
                开始生成 · {selectedModel || "未选模型"}
              </button>
            </section>

            {/* 4. Live Queue & Recent Results */}
            {activeTasks.length > 0 && (
              <section className="stack gap-8">
                {activeTasks.map((t) => (
                  <div key={t.id} className={`task-card status-${t.status}`}>
                    <div className="row between gap-6">
                      <div className="task-title-wrap">
                        <strong className="task-model">{t.model}</strong>
                        <span className={`tag tag-${t.status}`}>{t.statusText}</span>
                      </div>
                      {t.status === "running" && (
                        <button
                          type="button"
                          className="btn btn-xs btn-danger"
                          onClick={() => api.cancelTask(t.id)}
                        >
                          取消
                        </button>
                      )}
                    </div>
                    <div className="task-prompt">{t.prompt}</div>
                    {t.error && <div className="task-error">{t.error}</div>}
                    {t.results.length > 0 && (
                      <div className="result-grid">
                        {t.results.map((img) => (
                          <div key={img.id} className="result-tile">
                            <img
                              src={img.previewDataUrl}
                              alt="result"
                              onClick={() => setCompareState({ open: true, image: img, task: t })}
                            />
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
              </section>
            )}
          </div>
        )}

        {tab === "history" && (
          <div className="stack gap-8">
            <div className="row between">
              <span className="label">最近生成记录（保留最近 40 条）</span>
              <button
                type="button"
                className="btn btn-xs btn-ghost"
                onClick={async () => {
                  await api.clearHistory();
                  setTasks((prev) => prev.filter((t) => t.status === "running"));
                  showToast("已清空已完成历史", "info");
                }}
              >
                清空历史
              </button>
            </div>
            {tasks.length === 0 ? (
              <div className="empty-box">暂无生成历史记录。</div>
            ) : (
              tasks.map((t) => (
                <div key={t.id} className={`task-card status-${t.status}`}>
                  <div className="row between gap-6">
                    <div className="task-title-wrap">
                      <strong className="task-model">{t.model}</strong>
                      <span className={`tag tag-${t.status}`}>{t.statusText}</span>
                    </div>
                    <button
                      type="button"
                      className="btn btn-xs"
                      onClick={() => {
                        setPrompt(t.prompt);
                        setSelectedModel(t.model);
                        setTab("workspace");
                        showToast("已复用提示词和模型", "info");
                      }}
                    >
                      复用
                    </button>
                  </div>
                  <div className="task-prompt">{t.prompt}</div>
                  {t.error && <div className="task-error">{t.error}</div>}
                  {t.results.length > 0 && (
                    <div className="result-grid">
                      {t.results.map((img) => (
                        <div key={img.id} className="result-tile">
                          <img
                            src={img.previewDataUrl}
                            alt="result"
                            onClick={() => setCompareState({ open: true, image: img, task: t })}
                          />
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
              ))
            )}
          </div>
        )}

        {tab === "settings" && settings && editingProfile && (
          <div className="stack gap-10">
            {/* Profile list & quick add */}
            <section className="card">
              <div className="row between mb-6">
                <span className="label">AI 渠道配置（支持多站点与自定义中转）</span>
              </div>
              <div className="channel-chips mb-8">
                {settings.profiles.map((p) => (
                  <button
                    key={p.id}
                    type="button"
                    className={`chip ${p.id === editingProfile.id ? "active" : ""}`}
                    onClick={() => setEditingProfileId(p.id)}
                  >
                    {p.name}
                  </button>
                ))}
              </div>
              <div className="row wrap gap-4 mb-10">
                <button type="button" className="btn btn-xs" onClick={() => addNewProfile("custom-openai")}>
                  + 自定义 OpenAI 兼容
                </button>
                <button type="button" className="btn btn-xs" onClick={() => addNewProfile("custom-gemini")}>
                  + 自定义 Gemini
                </button>
                <button type="button" className="btn btn-xs" onClick={() => addNewProfile("openai")}>
                  + OpenAI 官方
                </button>
                <button type="button" className="btn btn-xs" onClick={() => addNewProfile("gemini")}>
                  + Gemini 官方
                </button>
              </div>

              <div className="stack gap-8">
                <label className="field">
                  <span>渠道名称</span>
                  <input
                    className="input"
                    value={editingProfile.name}
                    onChange={(e) => updateEditingProfile({ name: e.target.value })}
                  />
                </label>

                <div className="field">
                  <span>接口协议</span>
                  <div className="segmented">
                    {(["open-ai-compat", "gemini"] as ProviderProtocol[]).map((proto) => (
                      <button
                        key={proto}
                        type="button"
                        className={`seg-btn ${editingProfile.protocol === proto ? "active" : ""}`}
                        onClick={() => updateEditingProfile({ protocol: proto })}
                      >
                        {proto === "open-ai-compat" ? "OpenAI 兼容 (/v1/images)" : "Google Gemini 原生"}
                      </button>
                    ))}
                  </div>
                </div>

                <label className="field">
                  <span>Base URL</span>
                  <input
                    className="input"
                    value={editingProfile.baseUrl}
                    onChange={(e) => updateEditingProfile({ baseUrl: e.target.value })}
                    placeholder="例如 https://your-relay.com/v1"
                  />
                </label>

                <label className="field">
                  <span>API Key（仅保存在本机 %APPDATA%\CanvasBridgePS）</span>
                  <div className="row gap-6">
                    <input
                      className="input flex-1"
                      type={showKey ? "text" : "password"}
                      value={editingProfile.apiKey}
                      onChange={(e) => updateEditingProfile({ apiKey: e.target.value })}
                      placeholder="sk-..."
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

                <div className="field">
                  <span>默认生图模型（已缓存 {editingProfile.imageModels.length} 生图 / {editingProfile.allModels.length} 全部）</span>
                  <div className="row gap-6">
                    <input
                      className="input flex-1"
                      value={editingProfile.defaultModel}
                      onChange={(e) => {
                        const val = e.target.value;
                        updateEditingProfile({ defaultModel: val });
                        if (activeProfile && editingProfile.id === activeProfile.id) {
                          setSelectedModel(val);
                        }
                      }}
                      placeholder="例如 qwen-image-2.0 / gpt-image-1"
                    />
                    <button
                      type="button"
                      className="btn btn-sm"
                      onClick={() => setModelPickerTarget("settings")}
                    >
                      选择 ▾
                    </button>
                    <button
                      type="button"
                      className="btn btn-sm btn-sky"
                      disabled={busyModels}
                      onClick={() => handleRefreshModels(editingProfile)}
                    >
                      {busyModels ? "拉取中..." : "拉取模型"}
                    </button>
                  </div>
                  {editingProfile.imageModels.length > 0 && (
                    <div className="model-quick-chips">
                      {editingProfile.imageModels.map((m) => (
                        <button
                          key={m}
                          type="button"
                          className={`model-chip ${m === editingProfile.defaultModel ? "active" : ""}`}
                          onClick={() => handleSelectModel(m, editingProfile.id)}
                          title={m}
                        >
                          {m}
                        </button>
                      ))}
                    </div>
                  )}
                </div>

                <div className="row between gap-6 pt-4">
                  <button
                    type="button"
                    className="btn btn-sm btn-danger"
                    disabled={settings.profiles.length <= 1}
                    onClick={deleteEditingProfile}
                  >
                    删除此渠道
                  </button>
                  <div className="row gap-6">
                    <button
                      type="button"
                      className="btn btn-sm"
                      onClick={() => {
                        const nextModel =
                          editingProfile.defaultModel ||
                          editingProfile.imageModels[0] ||
                          editingProfile.allModels[0] ||
                          "";
                        setSelectedModel(nextModel);
                        persistSettings({ ...settings, activeProfileId: editingProfile.id }, false);
                      }}
                    >
                      设为当前使用
                    </button>
                    <button
                      type="button"
                      className="btn btn-sm btn-primary"
                      onClick={() => {
                        if (activeProfile && editingProfile.id === activeProfile.id) {
                          setSelectedModel(editingProfile.defaultModel);
                        }
                        persistSettings(settings, false);
                      }}
                    >
                      保存配置
                    </button>
                  </div>
                </div>
              </div>
            </section>

            {/* Window & PS Bridge Settings */}
            <section className="card">
              <span className="label mb-6">Photoshop 置顶联动与捕获设置</span>
              <div className="stack gap-8">
                <div className="field">
                  <span>窗口置顶策略</span>
                  <div className="segmented">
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

                <label className="check-label">
                  <input
                    type="checkbox"
                    checked={settings.autoSnapPs}
                    onChange={(e) =>
                      persistSettings({ ...settings, autoSnapPs: e.target.checked }, true)
                    }
                  />
                  <span>跟随 Photoshop 窗口移动/缩放自动贴齐右边缘</span>
                </label>

                <label className="check-label">
                  <input
                    type="checkbox"
                    checked={settings.returnFocusToPs}
                    onChange={(e) =>
                      persistSettings({ ...settings, returnFocusToPs: e.target.checked }, true)
                    }
                  />
                  <span>提交生成或回贴后，自动把焦点交还给 Photoshop</span>
                </label>

                <div className="field">
                  <span>捕获画布最大边长（像素）</span>
                  <div className="segmented compact">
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
                </div>

                <div className="bridge-info-box">
                  <div>本机桥接端口：<code>http://127.0.0.1:{bridge.port}</code></div>
                  <div>PS 桥接插件状态：{bridge.connected ? "已连接" : "未连接（请在 PS 菜单「增效工具 → Canvas Bridge 桥接器」打开）"}</div>
                  <div>PS 窗口探测：{bridge.psWindowFound ? "已检测到 Photoshop 主窗口" : "未检测到运行中的 Photoshop"}</div>
                </div>
              </div>
            </section>
          </div>
        )}
      </main>

      {toast && <div className={`toast toast-${toast.tone}`}>{toast.text}</div>}

      <ModelPicker
        open={modelPickerTarget !== null}
        selectedModel={
          modelPickerTarget === "settings"
            ? editingProfile?.defaultModel || ""
            : selectedModel
        }
        imageModels={
          (modelPickerTarget === "settings" ? editingProfile : activeProfile)?.imageModels || []
        }
        allModels={
          (modelPickerTarget === "settings" ? editingProfile : activeProfile)?.allModels || []
        }
        loading={busyModels}
        onSelect={(m) => {
          const prof = modelPickerTarget === "settings" ? editingProfile : activeProfile;
          handleSelectModel(m, prof?.id);
        }}
        onRefresh={() =>
          handleRefreshModels((modelPickerTarget === "settings" ? editingProfile : activeProfile) || undefined)
        }
        onClose={() => setModelPickerTarget(null)}
      />

      <CompareModal
        open={compareState.open}
        generated={compareState.image}
        originalUrl={
          compareState.task?.captureId && capture && compareState.task.captureId === capture.id
            ? capture.previewDataUrl
            : null
        }
        modelName={compareState.task?.model || ""}
        bounds={compareState.task?.captureBounds ?? null}
        defaultFitMode={compareState.task?.fitMode || fitMode}
        onPlace={(fm) => {
          if (compareState.task && compareState.image) {
            handlePlace(compareState.task, compareState.image, fm);
          }
        }}
        onClose={() => setCompareState({ open: false, image: null, task: null })}
      />
    </div>
  );
};

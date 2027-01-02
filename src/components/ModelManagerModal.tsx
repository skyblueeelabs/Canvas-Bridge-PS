import React, { useEffect, useMemo, useState } from "react";
import type { ProviderProfile } from "../types";
import { chatModelsFrom } from "./ModelPicker";
import { getModelDisplayInfo, normalizeManualModelId } from "../constants/runninghubModels";

type FilterMode = "all" | "image" | "chat" | "enabled" | "custom";

function uniqueModels(items: string[]): string[] {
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

interface ModelManagerModalProps {
  open: boolean;
  profile: ProviderProfile | null;
  loading: boolean;
  onRefresh: () => void;
  onUpdateProfile: (patch: Partial<ProviderProfile>) => void;
  onAddManualModel: (modelId: string, kind: "image" | "chat") => void;
  onClose: () => void;
}

export const ModelManagerModal: React.FC<ModelManagerModalProps> = ({
  open,
  profile,
  loading,
  onRefresh,
  onUpdateProfile,
  onAddManualModel,
  onClose
}) => {
  const [keyword, setKeyword] = useState("");
  const [filter, setFilter] = useState<FilterMode>("all");
  const [manualDraft, setManualDraft] = useState("");
  const [manualKind, setManualKind] = useState<"image" | "chat">("image");

  useEffect(() => {
    if (!open || !profile) return;
    setKeyword("");
    setManualDraft("");
    setFilter("all");
    setManualKind(!profile.supportsImage && profile.supportsText ? "chat" : "image");
  }, [open, profile?.id]);

  useEffect(() => {
    if (!open) return;
    const onKey = (ev: KeyboardEvent) => {
      if (ev.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [open, onClose]);

  const customSet = useMemo(
    () => new Set(uniqueModels(profile?.customModels || [])),
    [profile?.customModels]
  );
  const enabledImageSet = useMemo(
    () => new Set(uniqueModels(profile?.enabledImageModels || [])),
    [profile?.enabledImageModels]
  );
  const enabledTextSet = useMemo(
    () => new Set(uniqueModels(profile?.enabledTextModels || [])),
    [profile?.enabledTextModels]
  );

  const universe = useMemo(() => {
    if (!profile) return [];
    return uniqueModels([
      ...(profile.customModels || []),
      ...(profile.enabledImageModels || []),
      ...(profile.enabledTextModels || []),
      ...profile.imageModels,
      ...profile.allModels
    ]);
  }, [profile]);

  const imageSet = useMemo(() => {
    const s = new Set(profile?.imageModels || []);
    for (const m of enabledImageSet) s.add(m);
    return s;
  }, [profile?.imageModels, enabledImageSet]);

  const chatSet = useMemo(() => {
    const s = new Set(chatModelsFrom(universe));
    for (const m of enabledTextSet) s.add(m);
    return s;
  }, [universe, enabledTextSet]);

  const counts = useMemo(() => {
    let image = 0;
    let chat = 0;
    let enabled = 0;
    let custom = 0;
    for (const m of universe) {
      if (imageSet.has(m)) image += 1;
      if (chatSet.has(m)) chat += 1;
      if (enabledImageSet.has(m) || enabledTextSet.has(m)) enabled += 1;
      if (customSet.has(m)) custom += 1;
    }
    return { all: universe.length, image, chat, enabled, custom };
  }, [universe, imageSet, chatSet, enabledImageSet, enabledTextSet, customSet]);

  const filtered = useMemo(() => {
    const kw = keyword.trim().toLowerCase();
    return universe.filter((m) => {
      if (filter === "image" && !imageSet.has(m)) return false;
      if (filter === "chat" && !chatSet.has(m)) return false;
      if (filter === "enabled" && !enabledImageSet.has(m) && !enabledTextSet.has(m)) return false;
      if (filter === "custom" && !customSet.has(m)) return false;
      if (kw) {
        const info = getModelDisplayInfo(m);
        if (!info.searchText.includes(kw)) return false;
      }
      return true;
    });
  }, [universe, filter, keyword, imageSet, chatSet, enabledImageSet, enabledTextSet, customSet]);

  if (!open || !profile) return null;

  const targetBucketFor = (m: string): "image" | "chat" => {
    if (filter === "image") return "image";
    if (filter === "chat") return "chat";
    if (profile.supportsImage && !profile.supportsText) return "image";
    if (!profile.supportsImage && profile.supportsText) return "chat";
    if (imageSet.has(m)) return "image";
    if (chatSet.has(m)) return "chat";
    return "image";
  };

  const toggleModel = (m: string) => {
    const curImg = uniqueModels(profile.enabledImageModels || []);
    const curTxt = uniqueModels(profile.enabledTextModels || []);

    if (filter === "image") {
      const nextImg = curImg.includes(m) ? curImg.filter((x) => x !== m) : [...curImg, m];
      onUpdateProfile({ enabledImageModels: nextImg });
      return;
    }
    if (filter === "chat") {
      const nextTxt = curTxt.includes(m) ? curTxt.filter((x) => x !== m) : [...curTxt, m];
      onUpdateProfile({ enabledTextModels: nextTxt });
      return;
    }

    const currentlyEnabled = curImg.includes(m) || curTxt.includes(m);
    if (currentlyEnabled) {
      onUpdateProfile({
        enabledImageModels: curImg.filter((x) => x !== m),
        enabledTextModels: curTxt.filter((x) => x !== m)
      });
    } else {
      const bucket = targetBucketFor(m);
      if (bucket === "image") {
        onUpdateProfile({ enabledImageModels: [...curImg, m] });
      } else {
        onUpdateProfile({ enabledTextModels: [...curTxt, m] });
      }
    }
  };

  const handleCheckFiltered = () => {
    if (filtered.length === 0) return;
    const nextImg = [...uniqueModels(profile.enabledImageModels || [])];
    const nextTxt = [...uniqueModels(profile.enabledTextModels || [])];
    for (const m of filtered) {
      const bucket = targetBucketFor(m);
      if (bucket === "image") {
        if (!nextImg.includes(m)) nextImg.push(m);
      } else {
        if (!nextTxt.includes(m)) nextTxt.push(m);
      }
    }
    onUpdateProfile({
      enabledImageModels: nextImg,
      enabledTextModels: nextTxt
    });
  };

  const handleClearEnabled = () => {
    if (filter === "image") {
      onUpdateProfile({ enabledImageModels: [] });
    } else if (filter === "chat") {
      onUpdateProfile({ enabledTextModels: [] });
    } else {
      onUpdateProfile({ enabledImageModels: [], enabledTextModels: [] });
    }
  };

  const handleDeleteCustom = (m: string) => {
    onUpdateProfile({
      customModels: uniqueModels(profile.customModels || []).filter((x) => x !== m),
      enabledImageModels: uniqueModels(profile.enabledImageModels || []).filter((x) => x !== m),
      enabledTextModels: uniqueModels(profile.enabledTextModels || []).filter((x) => x !== m),
      imageModels: profile.imageModels.filter((x) => x !== m),
      allModels: profile.allModels.filter((x) => x !== m)
    });
  };

  const submitManual = () => {
    const clean = normalizeManualModelId(manualDraft, profile.protocol === "running-hub");
    if (!clean) return;
    onAddManualModel(clean, manualKind);
    setManualDraft("");
  };

  return (
    <div className="modal-overlay modal-overlay-top" onMouseDown={onClose}>
      <div
        className="modal-sheet model-manager-sheet"
        onMouseDown={(e) => e.stopPropagation()}
      >
        <div className="modal-head">
          <strong className="model-manager-heading" title={`挑选启用模型 · ${profile.name}`}>
            挑选启用模型 · {profile.name}
          </strong>
          <div className="row gap-4 model-manager-head-actions">
            <button
              type="button"
              className="btn btn-xs btn-tint"
              disabled={
                loading ||
                (profile.protocol === "sd-web-ui" || profile.protocol === "comfy-ui"
                  ? !profile.baseUrl.trim()
                  : profile.protocol === "running-hub"
                    ? !profile.apiKey.trim()
                    : !profile.baseUrl.trim() || !profile.apiKey.trim())
              }
              onClick={onRefresh}
              title={
                profile.protocol === "comfy-ui"
                  ? "测试 ComfyUI 服务并同步已导入的工作流列表"
                  : profile.protocol === "sd-web-ui"
                    ? "从本地 SD WebUI / Forge 拉取已安装的模型（Checkpoint）列表"
                    : "重新向远端接口拉取模型列表（会保留手动模型与已启用勾选）"
              }
            >
              {loading ? "拉取中…" : "↻ 刷新远端"}
            </button>
            <button
              type="button"
              className="btn btn-xs btn-ghost"
              onClick={onClose}
            >
              关闭
            </button>
          </div>
        </div>
        <div className="model-manager-sub">
          勾选后工作台下拉优先展示已启用模型，刷新远端不会丢失手动模型。
        </div>

        <div className="model-manager-controls">
          <div className="model-manager-search-row">
            <input
              className="input input-sm flex-1"
              type="text"
              autoFocus
              value={keyword}
              onChange={(e) => setKeyword(e.target.value)}
              placeholder="搜索模型 ID..."
            />
            <div className="row gap-4 model-manager-bulk-btns">
              <button
                type="button"
                className="btn btn-xs"
                disabled={filtered.length === 0}
                onClick={handleCheckFiltered}
                title="将当前筛选结果全部加入已启用列表"
              >
                勾选当前结果
              </button>
              <button
                type="button"
                className="btn btn-xs btn-ghost"
                disabled={counts.enabled === 0}
                onClick={handleClearEnabled}
                title={
                  filter === "image"
                    ? "清空已启用的生图模型"
                    : filter === "chat"
                      ? "清空已启用的对话模型"
                      : "清空所有已启用模型"
                }
              >
                清空已选
              </button>
            </div>
          </div>

          <div className="model-manager-pills">
            {(
              [
                { id: "all", label: "全部", count: counts.all },
                { id: "image", label: "推荐生图", count: counts.image },
                { id: "chat", label: "推荐对话", count: counts.chat },
                { id: "enabled", label: "已启用", count: counts.enabled },
                { id: "custom", label: "手动添加", count: counts.custom }
              ] as Array<{ id: FilterMode; label: string; count: number }>
            ).map((pill) => (
              <button
                key={pill.id}
                type="button"
                className={`mini-pill ${filter === pill.id ? "active" : ""}`}
                onClick={() => setFilter(pill.id)}
              >
                {pill.label} ({pill.count})
              </button>
            ))}
          </div>

          <div className="model-manual-add-row">
            <input
              className="input input-sm flex-1"
              type="text"
              value={manualDraft}
              onChange={(e) => setManualDraft(e.target.value)}
              placeholder={
                profile.protocol === "running-hub"
                  ? "粘贴 RunningHub 接口地址，或填「中文名 | 接口路径」"
                  : "手动输入模型 ID（刷新不会删除）"
              }
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  e.preventDefault();
                  submitManual();
                }
              }}
            />
            <div className="segmented compact manual-kind-seg">
              <button
                type="button"
                className={`seg-btn ${manualKind === "image" ? "active" : ""}`}
                onClick={() => setManualKind("image")}
              >
                生图
              </button>
              <button
                type="button"
                className={`seg-btn ${manualKind === "chat" ? "active" : ""}`}
                onClick={() => setManualKind("chat")}
              >
                对话
              </button>
            </div>
            <button
              type="button"
              className="btn btn-xs btn-primary"
              disabled={!manualDraft.trim()}
              onClick={submitManual}
            >
              ＋ 添加
            </button>
          </div>
        </div>

        <div className="model-manager-list">
          {filtered.length === 0 ? (
            <div className="empty-box">
              {universe.length === 0
                ? "暂无模型，可点右上角「刷新远端」或在上方手动添加模型 ID。"
                : "没有匹配的模型，请调整搜索词或切换筛选标签。"}
            </div>
          ) : (
            filtered.map((m) => {
              const isCustom = customSet.has(m);
              const isEnabledImg = enabledImageSet.has(m);
              const isEnabledTxt = enabledTextSet.has(m);
              const checked =
                filter === "image"
                  ? isEnabledImg
                  : filter === "chat"
                    ? isEnabledTxt
                    : isEnabledImg || isEnabledTxt;
              const isImg = imageSet.has(m);
              const isChat = chatSet.has(m);
              const display = getModelDisplayInfo(m);

              return (
                <div
                  key={m}
                  role="button"
                  tabIndex={0}
                  className={`model-manager-row ${checked ? "checked" : ""}`}
                  onClick={() => toggleModel(m)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter" || e.key === " ") {
                      e.preventDefault();
                      toggleModel(m);
                    }
                  }}
                >
                  <input
                    type="checkbox"
                    className="model-manager-check"
                    checked={checked}
                    readOnly
                    tabIndex={-1}
                  />
                  <div className="model-manager-name-col" title={display.subtitle ? `${display.title}\n${display.subtitle}` : m}>
                    <span className={display.subtitle ? "model-manager-label" : "model-manager-id"}>
                      {display.title}
                    </span>
                    {display.subtitle && (
                      <span className="model-manager-endpoint">{display.subtitle}</span>
                    )}
                  </div>
                  <div className="model-manager-badges">
                    {isCustom && <span className="mm-badge mm-badge-custom">手动</span>}
                    {(isEnabledImg || (isImg && !isEnabledTxt)) && (
                      <span className={`mm-badge ${isEnabledImg ? "mm-badge-img-on" : "mm-badge-img"}`}>
                        生图
                      </span>
                    )}
                    {(isEnabledTxt || (!isImg && isChat)) && (
                      <span className={`mm-badge ${isEnabledTxt ? "mm-badge-chat-on" : "mm-badge-chat"}`}>
                        对话
                      </span>
                    )}
                    {isCustom && (
                      <button
                        type="button"
                        className="mm-del-btn"
                        title="删除该手动模型"
                        onClick={(e) => {
                          e.stopPropagation();
                          handleDeleteCustom(m);
                        }}
                      >
                        ×
                      </button>
                    )}
                  </div>
                </div>
              );
            })
          )}
        </div>

        <div className="modal-head model-manager-foot">
          <span className="muted-xs">
            已启用：生图 {enabledImageSet.size} 个 · 对话 {enabledTextSet.size} 个（手动 {customSet.size} 个）
          </span>
          <button type="button" className="btn btn-sm btn-primary" onClick={onClose}>
            完成
          </button>
        </div>
      </div>
    </div>
  );
};

import React, { useEffect, useRef, useState } from "react";
import type { CapturedImage, GeneratedImage, GenerationTask } from "../types";
import {
  estimateModelDurationMs,
  protocolFullUrlFrom
} from "../stores/runtimeStores";

interface OutputWorkbenchProps {
  tasks: GenerationTask[];
  selectedTaskId: string | null;
  onSelectTask: (taskId: string) => void;
  capture: CapturedImage | null;
  originalUrlForTask: (task: GenerationTask | null) => string | null;
  fullImagePreviews: Record<string, string>;
  onEnsureFullImage: (img: GeneratedImage) => void;
  onEnsureOriginal: (task: GenerationTask) => void;
  fitMode: "selection" | "canvas" | "center";
  onCompare: (task: GenerationTask, img: GeneratedImage) => void;
  onOverview: (task: GenerationTask) => void;
  onPlace: (
    task: GenerationTask,
    img: GeneratedImage,
    overrideFit?: string,
    preserveAspect?: boolean,
    replaceLastLayer?: boolean
  ) => void;
  onRetry: (task: GenerationTask) => void;
  onCancel: (taskId: string) => void;
  onDelete: (task: GenerationTask) => void;
  onOpenTaskFolder: (task: GenerationTask) => void;
  onReuse: (task: GenerationTask) => void;
  onGoHistory: () => void;
  favoriteGroups: string[];
  onToggleFavorite: (task: GenerationTask) => void;
  onChangeFavoriteGroup: (task: GenerationTask, group: string) => void;
  hasLastPlacedLayer?: boolean;
}

function formatRunTime(iso: string): string {
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return "";
  return d.toLocaleTimeString("zh-CN", {
    hour: "2-digit",
    minute: "2-digit",
    hour12: false
  });
}

export const OutputWorkbench: React.FC<OutputWorkbenchProps> = React.memo(({
  tasks,
  selectedTaskId,
  onSelectTask,
  capture,
  originalUrlForTask,
  fullImagePreviews,
  onEnsureFullImage,
  onEnsureOriginal,
  fitMode,
  onCompare,
  onOverview,
  onPlace,
  onRetry,
  onCancel,
  onDelete,
  onOpenTaskFolder,
  onReuse,
  onGoHistory,
  favoriteGroups,
  onToggleFavorite,
  onChangeFavoriteGroup,
  hasLastPlacedLayer = false
}) => {
  const activeTask =
    tasks.find((t) => t.id === selectedTaskId) || tasks[0] || null;

  const [viewMode, setViewMode] = useState<"grid" | "focus">("focus");
  const [focusedImageId, setFocusedImageId] = useState<string | null>(null);
  const [inlineCompare, setInlineCompare] = useState(false);
  const [blinkOriginal, setBlinkOriginal] = useState(false);
  const [preserveAspect, setPreserveAspect] = useState(false);
  const [replaceLastLayer, setReplaceLastLayer] = useState(false);
  const [elapsedMs, setElapsedMs] = useState(0);

  const heroStageRef = useRef<HTMLDivElement>(null);
  const splitRef = useRef(50);
  const rafRef = useRef<number | null>(null);
  const draggingSplitRef = useRef(false);

  const flushSplitVar = () => {
    rafRef.current = null;
    if (heroStageRef.current) {
      heroStageRef.current.style.setProperty("--cb-split", `${splitRef.current}%`);
    }
  };

  const scheduleSplitFlush = () => {
    if (rafRef.current === null) {
      rafRef.current = window.requestAnimationFrame(flushSplitVar);
    }
  };

  // 运行中任务实时阶段计时与 ETA 进度条（仅在当前任务 running 时每秒微更新本组件）
  useEffect(() => {
    if (!activeTask || activeTask.status !== "running") {
      setElapsedMs(0);
      return;
    }
    const createdTs = Date.parse(activeTask.createdAt);
    const startTs = Number.isFinite(createdTs) ? createdTs : Date.now();
    const tick = () => setElapsedMs(Math.max(0, Date.now() - startTs));
    tick();
    const timer = window.setInterval(tick, 250);
    return () => window.clearInterval(timer);
  }, [activeTask?.id, activeTask?.status, activeTask?.createdAt]);

  // 切换任务时自动决定默认视图：多张默认画廊网格，单张默认聚焦大图
  useEffect(() => {
    if (!activeTask) {
      setFocusedImageId(null);
      setInlineCompare(false);
      return;
    }
    onEnsureOriginal(activeTask);
    const expectedTotal = Math.max(activeTask.results.length, activeTask.count || 1);
    if (activeTask.results.length > 1 || (activeTask.status === "running" && expectedTotal > 1 && activeTask.results.length > 0)) {
      setViewMode("grid");
      setFocusedImageId((prev) => prev || activeTask.results[0]?.id || null);
    } else if (activeTask.results.length === 1) {
      setViewMode("focus");
      setFocusedImageId(activeTask.results[0].id);
    } else {
      setFocusedImageId(null);
    }
    setInlineCompare(false);
    setBlinkOriginal(false);
    splitRef.current = 50;
    scheduleSplitFlush();
  }, [activeTask?.id, activeTask?.results.length]);

  useEffect(() => {
    return () => {
      if (rafRef.current !== null) {
        window.cancelAnimationFrame(rafRef.current);
      }
    };
  }, []);

  const focusedImage: GeneratedImage | null =
    activeTask?.results.find((r) => r.id === focusedImageId) ||
    activeTask?.results[0] ||
    null;

  // 聚焦大图时仅对旧 Base64 缩略图才按需 IPC 拉取原图；cbimg 协议直接 0ms 切换 URL
  useEffect(() => {
    if (viewMode === "focus" && focusedImage) {
      if (!protocolFullUrlFrom(focusedImage.previewDataUrl)) {
        onEnsureFullImage(focusedImage);
      }
    }
  }, [viewMode, focusedImage?.id]);

  useEffect(() => {
    if (viewMode === "grid" && activeTask && activeTask.results.length > 0) {
      for (const img of activeTask.results) {
        if (!protocolFullUrlFrom(img.previewDataUrl)) {
          onEnsureFullImage(img);
        }
      }
    }
  }, [viewMode, activeTask?.id, activeTask?.results.length]);

  const originalUrl = originalUrlForTask(activeTask);

  // 聚焦舞台按住空格眨眼对比原图（焦点不在输入框时生效）
  useEffect(() => {
    if (viewMode !== "focus" || !focusedImage || !originalUrl) return;
    const isTypingTarget = (el: EventTarget | null) => {
      if (!(el instanceof HTMLElement)) return false;
      const tag = el.tagName;
      return tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT" || el.isContentEditable;
    };
    const onKeyDown = (ev: KeyboardEvent) => {
      if (ev.code === "Space" && !ev.repeat && !isTypingTarget(ev.target)) {
        ev.preventDefault();
        setBlinkOriginal(true);
      }
    };
    const onKeyUp = (ev: KeyboardEvent) => {
      if (ev.code === "Space") setBlinkOriginal(false);
    };
    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("keyup", onKeyUp);
    return () => {
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("keyup", onKeyUp);
    };
  }, [viewMode, focusedImage?.id, originalUrl]);

  const recentStrip = tasks.slice(0, 14);

  const imageSrc = (img: GeneratedImage) =>
    fullImagePreviews[img.id] ||
    protocolFullUrlFrom(img.previewDataUrl) ||
    img.previewDataUrl;

  const updateSplit = (clientX: number) => {
    const rect = heroStageRef.current?.getBoundingClientRect();
    if (!rect || rect.width <= 0) return;
    const pct = ((clientX - rect.left) / rect.width) * 100;
    splitRef.current = Math.max(0, Math.min(100, pct));
    scheduleSplitFlush();
  };

  const expectedSlots = activeTask ? Math.max(activeTask.results.length, activeTask.count || 1) : 1;
  const pendingSkeletonCount =
    activeTask && activeTask.status === "running"
      ? Math.max(0, expectedSlots - activeTask.results.length)
      : 0;
  const estMs = activeTask ? estimateModelDurationMs(activeTask.model) : 20_000;
  const progressPct =
    activeTask && activeTask.status === "running"
      ? Math.min(96, Math.round((elapsedMs / Math.max(3000, estMs)) * 92 + 4))
      : 0;
  const canReplaceLayer = Boolean(hasLastPlacedLayer || activeTask?.placedLayerId);

  return (
    <section className="wb-output">
      {/* 顶部输出工具栏 */}
      <div className="wb-out-head">
        <div className="wb-out-head-left">
          <span className="wb-stage-eyebrow">输出工作台</span>
          {activeTask ? (
            <>
              <strong className="wb-out-model" title={activeTask.model}>
                {activeTask.model}
              </strong>
              <span className={`tag tag-${activeTask.status}`}>{activeTask.statusText}</span>
            </>
          ) : (
            <span className="muted-xs">等待生成结果</span>
          )}
        </div>

        {activeTask && (
          <div className="row wrap gap-4">
            {activeTask.results.length > 1 && (
              <div className="segmented compact">
                <button
                  type="button"
                  className={`seg-btn ${viewMode === "grid" ? "active" : ""}`}
                  onClick={() => setViewMode("grid")}
                >
                  画廊 ({activeTask.results.length})
                </button>
                <button
                  type="button"
                  className={`seg-btn ${viewMode === "focus" ? "active" : ""}`}
                  onClick={() => setViewMode("focus")}
                >
                  大图
                </button>
              </div>
            )}
            {activeTask.results.length > 0 && (
              <button
                type="button"
                className="btn btn-xs"
                title="弹窗总览全部图片与原图"
                onClick={() => onOverview(activeTask)}
              >
                总览
              </button>
            )}
            <button
              type="button"
              className={`btn btn-xs ${activeTask.favorite ? "btn-fav-active" : ""}`}
              title={
                activeTask.favorite
                  ? `已收藏到「${activeTask.favoriteGroup || "默认收藏"}」，点击取消收藏`
                  : "收藏当前提示词与模型组合"
              }
              onClick={() => onToggleFavorite(activeTask)}
            >
              {activeTask.favorite ? "★ 已收藏" : "☆ 收藏"}
            </button>
            {activeTask.favorite && (
              <select
                className="fav-group-select"
                title="切换收藏分组"
                value={activeTask.favoriteGroup || "默认收藏"}
                onChange={(e) => onChangeFavoriteGroup(activeTask, e.target.value)}
              >
                {favoriteGroups.map((g) => (
                  <option key={g} value={g}>
                    {g}
                  </option>
                ))}
              </select>
            )}
            <button
              type="button"
              className="btn btn-xs"
              title="复用这条任务的提示词和模型配置"
              onClick={() => onReuse(activeTask)}
            >
              复用
            </button>
            <button
              type="button"
              className="btn btn-xs"
              title="打开该任务对应的本地图片文件夹"
              onClick={() => onOpenTaskFolder(activeTask)}
            >
              文件夹
            </button>
            {(activeTask.status === "failed" ||
              activeTask.status === "cancelled" ||
              !!activeTask.error) && (
              <button
                type="button"
                className="btn btn-xs btn-sky"
                onClick={() => onRetry(activeTask)}
              >
                重试
              </button>
            )}
            {activeTask.status === "running" && (
              <button
                type="button"
                className="btn btn-xs btn-danger"
                onClick={() => onCancel(activeTask.id)}
              >
                取消
              </button>
            )}
            <button
              type="button"
              className="btn btn-xs btn-ghost"
              title="删除该任务记录"
              onClick={() => onDelete(activeTask)}
            >
              删除
            </button>
          </div>
        )}
      </div>

      {/* 提示词与错误条 */}
      {activeTask && (
        <div className="wb-out-prompt-bar">
          <div className="wb-out-prompt" title={activeTask.prompt}>
            {activeTask.prompt}
          </div>
          {activeTask.error && <div className="task-error">{activeTask.error}</div>}
        </div>
      )}

      {/* 核心主输出舞台 */}
      <div className="wb-stage-body">
        {!activeTask ? (
          <div className="wb-empty-stage">
            {capture ? (
              <div className="wb-empty-capture">
                <div className="wb-empty-capture-label">
                  当前已捕获画布 · {capture.isSelection ? "选区" : "整图"} {capture.width}×
                  {capture.height}（{capture.docTitle}）
                </div>
                <div className="wb-empty-capture-frame">
                  <img src={capture.previewDataUrl} alt="Captured canvas" decoding="async" />
                </div>
                <span className="muted-xs">在左侧输入提示词并按 Ctrl+Enter 或点击「开始生成」</span>
              </div>
            ) : (
              <div className="wb-empty-placeholder">
                <div className="wb-empty-glyph">✦</div>
                <strong>左侧输入，右侧实时出图</strong>
                <span className="muted-xs">
                  捕获 Photoshop 选区或直接输入提示词开始生成，支持按住空格眨眼对比、Alt+1~4 一键回贴
                </span>
              </div>
            )}
          </div>
        ) : activeTask.status === "running" && activeTask.results.length === 0 ? (
          <div className="wb-running-stage">
            <div className="wb-spinner" />
            <strong>{activeTask.statusText || "正在调用模型生成…"}</strong>
            <span className="muted-xs">
              {activeTask.model} · 已用 {(elapsedMs / 1000).toFixed(1)}s（预计 ~
              {Math.round(estMs / 1000)}s）
            </span>
            <div className="wb-eta-track" role="progressbar" aria-valuenow={progressPct}>
              <div className="wb-eta-fill" style={{ width: `${progressPct}%` }} />
            </div>
            {originalUrl && (
              <div className="wb-running-ref">
                <img src={originalUrl} alt="Source capture" decoding="async" />
                <span>参考原图</span>
              </div>
            )}
          </div>
        ) : activeTask.results.length === 0 ? (
          <div className="wb-empty-stage">
            <div className="wb-empty-placeholder">
              <strong>
                {activeTask.status === "cancelled" ? "该任务已取消" : "本次生成未产出图片"}
              </strong>
              <span className="muted-xs">可点击右上角「重试」或修改左侧参数重新生成</span>
              <button
                type="button"
                className="btn btn-sm btn-primary"
                onClick={() => onRetry(activeTask)}
              >
                重新生成
              </button>
            </div>
          </div>
        ) : (viewMode === "grid" && (activeTask.results.length > 1 || pendingSkeletonCount > 0)) ? (
          /* 多图宽屏画廊网格（支持流式逐张出图 + 骨架占位） */
          <div className="wb-gallery-wrap">
            {originalUrl && (
              <div className="wb-gallery-source-bar">
                <img src={originalUrl} alt="Original" loading="lazy" decoding="async" />
                <div className="stack gap-4">
                  <strong>捕获原图参考</strong>
                  <span className="muted-xs">
                    {activeTask.sourceName || "Photoshop 画布"}
                    {activeTask.captureBounds
                      ? ` · 选区 ${activeTask.captureBounds.width}×${activeTask.captureBounds.height}`
                      : ""}
                    {" · 快捷键 Alt+1~4 回贴对应结果"}
                  </span>
                </div>
              </div>
            )}
            <div
              className={`wb-gallery-grid ${expectedSlots === 2 ? "cols-2" : "cols-auto"}`}
            >
              {activeTask.results.map((img, idx) => (
                <div key={img.id} className="wb-gallery-card">
                  <div
                    className="wb-gallery-frame"
                    onClick={() => {
                      setFocusedImageId(img.id);
                      setViewMode("focus");
                    }}
                    title="点击在大图舞台聚焦查看"
                  >
                    <img src={imageSrc(img)} alt={`result-${idx + 1}`} loading="lazy" decoding="async" />
                    <span className="overview-index">#{idx + 1}</span>
                    <button
                      type="button"
                      className={`tile-fav-btn ${activeTask.favorite ? "active" : ""}`}
                      title={
                        activeTask.favorite
                          ? `已收藏（${activeTask.favoriteGroup || "默认收藏"}），点击取消`
                          : "收藏提示词与模型组合"
                      }
                      onClick={(e) => {
                        e.stopPropagation();
                        onToggleFavorite(activeTask);
                      }}
                    >
                      {activeTask.favorite ? "★" : "☆"}
                    </button>
                    <span className="wb-gallery-size">
                      {img.width}×{img.height}
                    </span>
                  </div>
                  <div className="wb-gallery-foot">
                    <span
                      className="wb-gallery-model"
                      title={`${img.providerName || ""} · ${img.model || activeTask.model}`}
                    >
                      {img.model || activeTask.model}
                    </span>
                    <div className="row gap-4">
                      <button
                        type="button"
                        className="btn btn-xs"
                        onClick={() => onCompare(activeTask, img)}
                      >
                        缩放对比
                      </button>
                      <button
                        type="button"
                        className="btn btn-xs btn-primary"
                        onClick={() =>
                          onPlace(activeTask, img, undefined, preserveAspect, replaceLastLayer)
                        }
                      >
                        {activeTask.placed ? "再次回贴" : "回贴 PS"}
                      </button>
                    </div>
                  </div>
                </div>
              ))}
              {Array.from({ length: pendingSkeletonCount }).map((_, idx) => (
                <div key={`pending-${idx}`} className="wb-gallery-card wb-gallery-skeleton">
                  <div className="wb-gallery-frame wb-skeleton-frame">
                    <div className="wb-spinner" />
                    <span className="muted-xs">
                      生成中… {(elapsedMs / 1000).toFixed(0)}s
                    </span>
                  </div>
                  <div className="wb-gallery-foot">
                    <span className="muted-xs">
                      #{activeTask.results.length + idx + 1} 等待返回
                    </span>
                  </div>
                </div>
              ))}
            </div>
          </div>
        ) : (
          /* 聚焦大图主舞台 */
          focusedImage && (
            <div className="wb-focus-wrap">
              <div
                ref={heroStageRef}
                className={`wb-hero-stage ${inlineCompare && originalUrl ? "comparing" : ""}`}
                onPointerDown={(e) => {
                  if (!inlineCompare || !originalUrl) return;
                  draggingSplitRef.current = true;
                  e.currentTarget.setPointerCapture(e.pointerId);
                  updateSplit(e.clientX);
                }}
                onPointerMove={(e) => {
                  if (!draggingSplitRef.current || !inlineCompare || !originalUrl) return;
                  updateSplit(e.clientX);
                }}
                onPointerUp={(e) => {
                  draggingSplitRef.current = false;
                  try {
                    e.currentTarget.releasePointerCapture(e.pointerId);
                  } catch {
                    // ignore
                  }
                }}
                onPointerCancel={() => {
                  draggingSplitRef.current = false;
                }}
                onDoubleClick={() => {
                  if (inlineCompare && originalUrl) {
                    splitRef.current = 50;
                    scheduleSplitFlush();
                  } else {
                    onCompare(activeTask, focusedImage);
                  }
                }}
              >
                <img
                  src={imageSrc(focusedImage)}
                  alt="Generated output"
                  className="wb-hero-img"
                  decoding="async"
                  draggable={false}
                />
                {originalUrl && (inlineCompare || blinkOriginal) && (
                  <>
                    <div
                      className="compare-overlay"
                      style={{
                        clipPath: blinkOriginal
                          ? "inset(0 0% 0 0)"
                          : "inset(0 calc(100% - var(--cb-split, 50%)) 0 0)"
                      }}
                    >
                      <img
                        src={originalUrl}
                        alt="Original"
                        className="wb-hero-img"
                        decoding="async"
                        draggable={false}
                      />
                    </div>
                    {!blinkOriginal && (
                      <div className="compare-divider" style={{ left: "var(--cb-split, 50%)" }}>
                        <span className="compare-handle" />
                      </div>
                    )}
                  </>
                )}
                <span className="wb-hero-badge">
                  {blinkOriginal
                    ? "正在查看原图（松开空格恢复）"
                    : `${focusedImage.model || activeTask.model} · ${focusedImage.width}×${focusedImage.height}`}
                </span>
                <button
                  type="button"
                  className={`tile-fav-btn tile-fav-pill ${activeTask.favorite ? "active" : ""}`}
                  title={
                    activeTask.favorite
                      ? `已收藏到「${activeTask.favoriteGroup || "默认收藏"}」，点击取消`
                      : "收藏这条提示词与模型组合"
                  }
                  onPointerDown={(e) => e.stopPropagation()}
                  onClick={(e) => {
                    e.stopPropagation();
                    onToggleFavorite(activeTask);
                  }}
                >
                  <span>{activeTask.favorite ? "★" : "☆"}</span>
                  <span>
                    {activeTask.favorite ? activeTask.favoriteGroup || "默认收藏" : "收藏"}
                  </span>
                </button>
              </div>

              {/* 聚焦态底部操作栏 */}
              <div className="wb-focus-toolbar">
                <div className="row wrap gap-6">
                  {originalUrl && (
                    <button
                      type="button"
                      className={`btn btn-xs ${inlineCompare ? "btn-tint" : ""}`}
                      title="也可在非输入状态下长按空格键眨眼对比原图"
                      onClick={() => setInlineCompare((v) => !v)}
                    >
                      {inlineCompare ? "退出原图对比" : "原图分割对比"}
                    </button>
                  )}
                  <button
                    type="button"
                    className="btn btn-xs"
                    onClick={() => onCompare(activeTask, focusedImage)}
                  >
                    全屏缩放对比
                  </button>
                  {fitMode !== "center" && (
                    <label className="check-label" title="回贴时按原图比例等比缩放，避免拉伸变形">
                      <input
                        type="checkbox"
                        checked={preserveAspect}
                        onChange={(e) => setPreserveAspect(e.target.checked)}
                      />
                      <span>等比回贴</span>
                    </label>
                  )}
                  {canReplaceLayer && (
                    <label
                      className="check-label"
                      title="开启后回贴新图时会自动删除上一次回贴的 AI 图层，反复抽卡不堆积废图层"
                    >
                      <input
                        type="checkbox"
                        checked={replaceLastLayer}
                        onChange={(e) => setReplaceLastLayer(e.target.checked)}
                      />
                      <span>替换上次图层</span>
                    </label>
                  )}
                </div>

                <button
                  type="button"
                  className="btn btn-sm btn-primary"
                  onClick={() =>
                    onPlace(activeTask, focusedImage, fitMode, preserveAspect, replaceLastLayer)
                  }
                >
                  {replaceLastLayer && canReplaceLayer
                    ? "替换回贴 PS"
                    : activeTask.placed
                      ? "再次回贴 PS"
                      : "回贴到 Photoshop"}
                </button>
              </div>

              {/* 多张结果时的本轮切换条 */}
              {activeTask.results.length > 1 && (
                <div className="wb-cur-thumbs-bar">
                  <span className="wb-cur-thumbs-label">
                    本轮结果 ({activeTask.results.findIndex((x) => x.id === focusedImage.id) + 1}/
                    {activeTask.results.length})
                  </span>
                  <div className="compare-thumbs wb-cur-thumbs-list">
                    {activeTask.results.map((img, idx) => (
                      <button
                        key={img.id}
                        type="button"
                        className={`compare-thumb ${img.id === focusedImage.id ? "active" : ""}`}
                        onClick={() => setFocusedImageId(img.id)}
                      >
                        <img
                          src={img.previewDataUrl}
                          alt={`thumb-${idx + 1}`}
                          loading="lazy"
                          decoding="async"
                        />
                        <span>{img.model || `#${idx + 1}`}</span>
                      </button>
                    ))}
                  </div>
                </div>
              )}
            </div>
          )
        )}
      </div>

      {/* 底部独立分区的「最近生成批次」切换栏 */}
      {recentStrip.length > 0 && (
        <div className="wb-filmstrip-bar">
          <div className="wb-filmstrip-head">
            <div className="row gap-6">
              <span className="wb-filmstrip-title">最近生成批次</span>
              <span className="muted-xs">点击卡片切换不同轮次的生成结果</span>
            </div>
            <button
              type="button"
              className="link-btn wb-history-jump"
              onClick={onGoHistory}
            >
              全部历史 ({tasks.length}) →
            </button>
          </div>
          <div className="wb-filmstrip-scroll">
            {recentStrip.map((t) => {
              const selected = activeTask?.id === t.id;
              const thumb = t.results[0]?.previewDataUrl;
              const timeStr = formatRunTime(t.createdAt);
              return (
                <button
                  key={t.id}
                  type="button"
                  className={`wb-run-chip ${selected ? "active" : ""} status-${t.status}`}
                  title={`${t.model} · ${t.statusText}\n${t.prompt}`}
                  onClick={() => onSelectTask(t.id)}
                >
                  <div className="wb-run-thumb">
                    {thumb ? (
                      <img src={thumb} alt="" loading="lazy" decoding="async" />
                    ) : (
                      <span className={`wb-run-dot dot-${t.status}`} />
                    )}
                    {t.results.length > 1 && (
                      <span className="wb-run-count">{t.results.length}</span>
                    )}
                    {t.favorite && (
                      <span
                        className="wb-run-fav"
                        title={`已收藏 · ${t.favoriteGroup || "默认收藏"}`}
                      >
                        ★
                      </span>
                    )}
                  </div>
                  <div className="wb-run-meta">
                    <div className="wb-run-top">
                      <span className="wb-run-time">{timeStr || "刚才"}</span>
                      <span className="wb-run-model">{t.model}</span>
                    </div>
                    <span className="wb-run-prompt">
                      {t.prompt || t.statusText}
                    </span>
                  </div>
                </button>
              );
            })}
          </div>
        </div>
      )}
    </section>
  );
});

import React, { useEffect, useMemo, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { api } from "../api";
import type {
  ComfyModelCatalog,
  ComfyNodeFieldRef,
  ComfyWorkflowInspectResult,
  ComfyWorkflowItem,
  ComfyWorkflowMapping,
  ComfyWorkflowNodeSummary,
  ProviderProfile
} from "../types";

interface ComfyWorkflowModalProps {
  openModal: boolean;
  workflows: ComfyWorkflowItem[];
  activeWorkflowName?: string;
  profile?: ProviderProfile | null;
  catalog?: ComfyModelCatalog | null;
  onClose: () => void;
  onWorkflowsChanged: (list: ComfyWorkflowItem[], selectName?: string) => void;
  onToast: (msg: string, tone?: "ok" | "err" | "info") => void;
}

type RefKey = "positivePrompt" | "negativePrompt" | "inputImage" | "referenceImage" | "maskImage" | "seed" | "steps" | "cfg" | "denoise" | "width" | "height";

const REF_FIELDS: Array<{ key: RefKey; label: string; valueType: "string" | "number"; empty: string }> = [
  { key: "positivePrompt", label: "正向提示词", valueType: "string", empty: "不覆盖" },
  { key: "negativePrompt", label: "负向提示词", valueType: "string", empty: "不覆盖" },
  { key: "inputImage", label: "PS 捕获图", valueType: "string", empty: "纯文生图" },
  { key: "referenceImage", label: "参考图", valueType: "string", empty: "未绑定" },
  { key: "maskImage", label: "选区蒙版输入（LoadImageMask / Mask，可选）", valueType: "string", empty: "未绑定" },
  { key: "seed", label: "随机种子", valueType: "number", empty: "不覆盖" },
  { key: "steps", label: "步数", valueType: "number", empty: "不覆盖" },
  { key: "cfg", label: "引导 CFG", valueType: "number", empty: "不覆盖" },
  { key: "denoise", label: "重绘幅度", valueType: "number", empty: "不覆盖" },
  { key: "width", label: "宽度", valueType: "number", empty: "不覆盖" },
  { key: "height", label: "高度", valueType: "number", empty: "不覆盖" }
];

function fieldKey(ref?: ComfyNodeFieldRef | null): string {
  return ref?.nodeId && ref.field ? `${ref.nodeId}::${ref.field}` : "";
}

function primaryModelType(mapping?: ComfyWorkflowMapping): "checkpoint" | "unet" | null {
  if (!mapping) return null;
  return mapping.primaryModelType || (mapping.checkpoint ? "checkpoint" : mapping.unet ? "unet" : null);
}

function primaryModelRef(mapping?: ComfyWorkflowMapping): ComfyNodeFieldRef | null {
  if (!mapping) return null;
  const type = primaryModelType(mapping);
  return mapping.primaryModel || (type === "unet" ? mapping.unet : mapping.checkpoint || mapping.unet) || null;
}

function workflowMode(mapping?: ComfyWorkflowMapping): "指令修图" | "图生图" | "文生图" {
  if (!mapping?.inputImage) return "文生图";
  return mapping.denoise ? "图生图" : "指令修图";
}

function readInput(item: ComfyWorkflowItem | null, ref?: ComfyNodeFieldRef | null): string {
  if (!item || !ref) return "";
  const node = item.workflowJson[ref.nodeId] as { inputs?: Record<string, unknown> } | undefined;
  const value = node?.inputs?.[ref.field];
  return typeof value === "string" ? value : "";
}

function nodeSummaries(graph: Record<string, unknown>): ComfyWorkflowNodeSummary[] {
  return Object.entries(graph)
    .map(([nodeId, raw]) => {
      if (!raw || typeof raw !== "object" || Array.isArray(raw)) return null;
      const node = raw as Record<string, unknown>;
      const classType = typeof node.class_type === "string" ? node.class_type : "";
      if (!classType) return null;
      const meta = node._meta as Record<string, unknown> | undefined;
      const title = typeof meta?.title === "string" && meta.title.trim() ? meta.title.trim() : classType;
      const inputs = node.inputs && typeof node.inputs === "object" ? node.inputs as Record<string, unknown> : {};
      const fields = Object.entries(inputs).flatMap(([name, value]) => {
        if (typeof value === "string") return [{ name, valueType: "string", preview: value.slice(0, 42) }];
        if (typeof value === "number") return [{ name, valueType: "number", preview: String(value) }];
        return [];
      });
      const lower = classType.toLowerCase();
      return {
        nodeId,
        classType,
        title,
        fields,
        isOutput: lower.includes("saveimage") || lower.includes("previewimage")
      };
    })
    .filter((node): node is ComfyWorkflowNodeSummary => !!node);
}

function encodeBytes(bytes: Uint8Array): string {
  let binary = "";
  const chunkSize = 0x8000;
  for (let offset = 0; offset < bytes.length; offset += chunkSize) {
    binary += String.fromCharCode(...bytes.subarray(offset, Math.min(offset + chunkSize, bytes.length)));
  }
  return btoa(binary);
}

export const ComfyWorkflowModal: React.FC<ComfyWorkflowModalProps> = ({
  openModal,
  workflows,
  activeWorkflowName,
  profile,
  catalog,
  onClose,
  onWorkflowsChanged,
  onToast
}) => {
  const [selectedId, setSelectedId] = useState("");
  const [draftId, setDraftId] = useState("");
  const [draftName, setDraftName] = useState("");
  const [draftDesc, setDraftDesc] = useState("");
  const [draftJson, setDraftJson] = useState<Record<string, unknown> | null>(null);
  const [draftMapping, setDraftMapping] = useState<ComfyWorkflowMapping>({});
  const [draftModel, setDraftModel] = useState("");
  const [nodes, setNodes] = useState<ComfyWorkflowNodeSummary[]>([]);
  const [rawOpen, setRawOpen] = useState(false);
  const [rawText, setRawText] = useState("");
  const [advancedOpen, setAdvancedOpen] = useState(false);
  const [dragging, setDragging] = useState(false);
  const [busy, setBusy] = useState(false);
  const [templates, setTemplates] = useState<ComfyWorkflowItem[]>([]);
  const [confirmDeleteId, setConfirmDeleteId] = useState<string | null>(null);

  const loadItem = (item: ComfyWorkflowItem) => {
    setSelectedId(item.id);
    setDraftId(item.id);
    setDraftName(item.name);
    setDraftDesc(item.description || "");
    setDraftJson(item.workflowJson);
    setDraftMapping(item.mapping || {});
    setDraftModel(readInput(item, primaryModelRef(item.mapping)));
    setNodes(nodeSummaries(item.workflowJson));
    setRawText(JSON.stringify(item.workflowJson, null, 2));
    setConfirmDeleteId(null);
  };

  useEffect(() => {
    if (!openModal) return;
    api.listComfyWorkflowTemplates().then(setTemplates).catch(() => setTemplates([]));
    const target =
      workflows.find((item) => item.name === activeWorkflowName || item.id === activeWorkflowName) ||
      workflows.find((item) => item.id === selectedId) || workflows[0];
    if (target) loadItem(target);
    else {
      setSelectedId(""); setDraftId(""); setDraftName(""); setDraftDesc("");
      setDraftJson(null); setDraftMapping({}); setDraftModel(""); setNodes([]);
    }
  }, [openModal, workflows.length]);

  useEffect(() => {
    if (!openModal) return;
    const onKey = (ev: KeyboardEvent) => {
      if (ev.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [openModal, onClose]);

  useEffect(() => {
    if (!draftJson || !catalog) return;
    const choices = primaryModelType(draftMapping) === "unet" ? catalog.unets : catalog.checkpoints;
    // 仅在加载工作流/目录且模型字段为空时自动填入首选项；保留工作流原模型名避免未安装时静默改写
    if (!draftModel && choices.length) setDraftModel(choices[0]);
  }, [draftJson, draftMapping.primaryModelType, draftMapping.primaryModel, draftMapping.checkpoint, draftMapping.unet, catalog]);

  const stringFieldOptions = useMemo(
    () => nodes.flatMap((node) => node.fields.filter((field) => field.valueType === "string").map((field) => ({
      value: `${node.nodeId}::${field.name}`, label: `#${node.nodeId} ${node.title} · ${field.name}`
    }))),
    [nodes]
  );
  const numberOptions = useMemo(
    () => nodes.flatMap((node) => node.fields.filter((field) => field.valueType === "number").map((field) => ({
      value: `${node.nodeId}::${field.name}`, label: `#${node.nodeId} ${node.title} · ${field.name} = ${field.preview}`
    }))),
    [nodes]
  );

  const applyInspect = (result: ComfyWorkflowInspectResult, newImport: boolean) => {
    setDraftJson(result.normalizedJson);
    setDraftMapping(result.detectedMapping || {});
    setNodes(result.nodes);
    setRawText(JSON.stringify(result.normalizedJson, null, 2));
    if (newImport) {
      setDraftId(""); setSelectedId("");
      setDraftName(result.suggestedName?.trim() || `ComfyUI 工作流 ${workflows.length + 1}`);
      setDraftDesc("");
      setDraftModel(readInput({ workflowJson: result.normalizedJson } as ComfyWorkflowItem, primaryModelRef(result.detectedMapping)));
    }
  };

  const inspectFile = async (file: File) => {
    setBusy(true);
    try {
      const data = await file.arrayBuffer();
      const result = await api.inspectComfyWorkflowContent(file.name, encodeBytes(new Uint8Array(data)));
      applyInspect(result, true);
      onToast(`已识别「${file.name}」中的 ComfyUI 工作流`, "ok");
    } catch (error) {
      onToast(String(error), "err");
    } finally {
      setBusy(false);
    }
  };

  const handlePickFile = async () => {
    const selected = await open({
      title: "选择 ComfyUI API JSON 或生成 PNG",
      multiple: false,
      filters: [{ name: "ComfyUI 工作流", extensions: ["json", "png"] }]
    });
    if (!selected || Array.isArray(selected)) return;
    setBusy(true);
    try {
      const result = await api.inspectComfyWorkflowFile(selected);
      applyInspect(result, true);
      onToast("已识别 ComfyUI 工作流", "ok");
    } catch (error) {
      onToast(String(error), "err");
    } finally {
      setBusy(false);
    }
  };

  const addTemplate = async (id: string) => {
    const template = templates.find((item) => item.id === id);
    if (!template) return;
    setBusy(true);
    try {
      const saved = await api.saveComfyWorkflow(template);
      onWorkflowsChanged(saved, template.name);
      loadItem(saved.find((item) => item.id === template.id) || template);
      onToast(`已添加「${template.name}」`, "ok");
    } catch (error) {
      onToast(String(error), "err");
    } finally {
      setBusy(false);
    }
  };

  const handlePasteInspect = async () => {
    setBusy(true);
    try {
      const result = await api.inspectComfyWorkflow(rawText, draftName || null);
      applyInspect(result, false);
      onToast("API JSON 已解析", "ok");
    } catch (error) {
      onToast(String(error), "err");
    } finally {
      setBusy(false);
    }
  };

  const setRef = (key: RefKey, raw: string) => {
    const separator = raw.indexOf("::");
    const ref = separator > 0 ? { nodeId: raw.slice(0, separator), field: raw.slice(separator + 2) } : null;
    setDraftMapping((previous) => ({ ...previous, [key]: ref }));
  };

  const saveDraft = async (activate: boolean) => {
    if (!draftJson || !draftName.trim()) return;
    const nextJson = JSON.parse(JSON.stringify(draftJson)) as Record<string, unknown>;
    const mainRef = primaryModelRef(draftMapping);
    if (mainRef && draftModel) {
      const node = nextJson[mainRef.nodeId] as { inputs?: Record<string, unknown> } | undefined;
      if (node?.inputs) node.inputs[mainRef.field] = draftModel;
    }
    const item: ComfyWorkflowItem = {
      id: draftId,
      name: draftName.trim(),
      description: draftDesc.trim(),
      updatedAt: new Date().toISOString(),
      workflowJson: nextJson,
      mapping: draftMapping
    };
    setBusy(true);
    try {
      const saved = await api.saveComfyWorkflow(item);
      const stored = saved.find((candidate) => candidate.id === item.id || candidate.name === item.name) || saved[0];
      onWorkflowsChanged(saved, activate ? item.name : undefined);
      if (stored) loadItem(stored);
      onToast(activate ? "已保存并设为当前工作流" : "工作流已保存", "ok");
    } catch (error) {
      onToast(String(error), "err");
    } finally {
      setBusy(false);
    }
  };

  const deleteWorkflow = async (id: string) => {
    setBusy(true);
    try {
      const saved = await api.deleteComfyWorkflow(id);
      onWorkflowsChanged(saved, saved[0]?.name || "");
      const next = saved[0];
      if (next) loadItem(next);
      else { setDraftJson(null); setDraftId(""); setDraftName(""); setNodes([]); }
      onToast("工作流已删除", "info");
    } catch (error) {
      onToast(String(error), "err");
    } finally {
      setBusy(false);
      setConfirmDeleteId(null);
    }
  };

  const mainType = primaryModelType(draftMapping);
  const mainRef = primaryModelRef(draftMapping);
  const modelChoices = mainType === "unet" ? catalog?.unets || [] : catalog?.checkpoints || [];
  const mainModelValid = !!mainRef && (!profile || !catalog || modelChoices.includes(draftModel));
  const missingParts: string[] = [];
  const loaders = draftMapping.modelLoaders?.length ? draftMapping.modelLoaders : [
    ...(draftMapping.checkpoint ? [{ nodeId: draftMapping.checkpoint.nodeId, field: draftMapping.checkpoint.field, modelType: "checkpoint" as const, modelName: "" }] : []),
    ...(draftMapping.unet ? [{ nodeId: draftMapping.unet.nodeId, field: draftMapping.unet.field, modelType: "unet" as const, modelName: "" }] : []),
    ...(draftMapping.vae ? [{ nodeId: draftMapping.vae.nodeId, field: draftMapping.vae.field, modelType: "vae" as const, modelName: "" }] : []),
    ...(draftMapping.clip1 ? [{ nodeId: draftMapping.clip1.nodeId, field: draftMapping.clip1.field, modelType: "clip" as const, modelName: "" }] : []),
    ...(draftMapping.clip2 ? [{ nodeId: draftMapping.clip2.nodeId, field: draftMapping.clip2.field, modelType: "clip" as const, modelName: "" }] : [])
  ];
  // 仅在模型目录已读取时执行缺失体检，避免离线/加载中误报缺少全部模型
  if (catalog) {
    for (const loader of loaders) {
      const ref = { nodeId: loader.nodeId, field: loader.field };
      const isPrimary = ref.nodeId === mainRef?.nodeId && ref.field === mainRef?.field;
      const value = isPrimary ? draftModel : readInput(draftJson ? { workflowJson: draftJson } as ComfyWorkflowItem : null, ref) || loader.modelName;
      const choices = loader.modelType === "checkpoint" ? catalog.checkpoints : loader.modelType === "unet" ? catalog.unets : loader.modelType === "vae" ? catalog.vaes : catalog.clips;
      const label = loader.modelType === "unet" ? "UNet" : loader.modelType === "vae" ? "VAE" : loader.modelType === "clip" ? "CLIP" : "Checkpoint";
      if (value && !choices.includes(value)) missingParts.push(`${label} · ${value}`);
    }
  }
  const autoBindingCount = Object.values(draftMapping).filter((value) => !!value).length;

  if (!openModal) return null;
  return (
    <div className="modal-overlay" onMouseDown={onClose}>
      <section className="modal-sheet modal-wide comfy-library-modal" onMouseDown={(event) => event.stopPropagation()}>
        <header className="comfy-library-header">
          <div>
            <div className="comfy-console-eyebrow">WORKFLOW LIBRARY</div>
            <h2>ComfyUI 工作流管理</h2>
            <span>导入、检查模型依赖并调整自动识别的节点</span>
          </div>
          <button type="button" className="btn btn-xs" onClick={onClose}>关闭</button>
        </header>

        <div className="comfy-library-body">
          <aside className="comfy-library-sidebar">
            <div className="comfy-library-section-head"><strong>工作流库</strong><span>{workflows.length} 套</span></div>
            <div className="comfy-library-list">
              {workflows.map((item) => {
                const active = item.id === selectedId;
                const kind = workflowMode(item.mapping);
                return (
                  <article className={`comfy-library-item ${active ? "is-selected" : ""}`} key={item.id}>
                    <button type="button" className="comfy-library-item-main" onClick={() => loadItem(item)}>
                      <strong title={item.name}>{item.name}</strong>
                      <span title={item.description || undefined}>
                        <i className={item.mapping?.inputImage ? "is-edit" : "is-create"}>{kind}</i>
                        {primaryModelRef(item.mapping) ? ` · ${primaryModelType(item.mapping) === "unet" ? "UNet" : "Checkpoint"}` : " · 未识别模型"}
                        {(item.mapping?.referenceImage || item.mapping?.supportsMultiReference) && " · 支持参考图"}
                        {item.mapping?.maskImage && " · 蒙版"}
                      </span>
                    </button>
                    <button type="button" className="comfy-library-use" onClick={() => { loadItem(item); onWorkflowsChanged(workflows, item.name); }}>使用</button>
                  </article>
                );
              })}
              {!workflows.length && <div className="comfy-library-empty">内置模板加载中…</div>}
            </div>
            {draftId && (
              <button type="button" className="btn btn-xs btn-ghost comfy-delete-button" onClick={() => setConfirmDeleteId(draftId)}>
                删除当前工作流
              </button>
            )}
            {confirmDeleteId && (
              <div className="comfy-delete-confirm"><span>确认删除「{draftName}」？</span><button type="button" className="btn btn-xs btn-danger" disabled={busy} onClick={() => deleteWorkflow(confirmDeleteId)}>删除</button><button type="button" className="btn btn-xs btn-ghost" onClick={() => setConfirmDeleteId(null)}>取消</button></div>
            )}
          </aside>

          <main className="comfy-library-editor">
            <div
              className={`comfy-dropzone ${dragging ? "is-dragging" : ""}`}
              onDragOver={(event) => { event.preventDefault(); setDragging(true); }}
              onDragLeave={() => setDragging(false)}
              onDrop={(event) => {
                event.preventDefault(); setDragging(false);
                const file = event.dataTransfer.files[0];
                if (file && /\.(json|png)$/i.test(file.name)) void inspectFile(file);
                else onToast("请拖入 ComfyUI API .json 或带工作流元数据的 .png", "err");
              }}
            >
              <div className="comfy-drop-icon">↥</div>
              <div><strong>拖入 API JSON 或 ComfyUI PNG</strong><span>也可以点击选择文件；PNG 会自动读取内嵌工作流</span></div>
              <button type="button" className="btn btn-sm btn-ghost" disabled={busy} onClick={handlePickFile}>{busy ? "读取中…" : "选择文件"}</button>
            </div>

            <div className="comfy-template-row">
              <span>一键添加模板</span>
              {["builtin-flux2-klein-edit", "builtin-flux2-klein-txt2img", "builtin-sdxl-img2img", "builtin-sdxl-txt2img", "builtin-flux-img2img"].map((id) => {
                const template = templates.find((item) => item.id === id);
                const label = id === "builtin-flux2-klein-edit" ? "FLUX.2 Klein 指令修图（中文）" : id === "builtin-flux2-klein-txt2img" ? "FLUX.2 Klein 极速文生图（中文）" : id === "builtin-sdxl-img2img" ? "SDXL 选区图生图" : id === "builtin-sdxl-txt2img" ? "SDXL 文生图" : "Flux 图生图";
                return <button key={id} type="button" className="comfy-template-button" disabled={busy || !template} onClick={() => void addTemplate(id)}>{label}</button>;
              })}
            </div>

            {!draftJson ? (
              <div className="comfy-library-empty-editor">从左侧选一套工作流，或使用上方模板与导入区开始。</div>
            ) : (
              <>
                <div className="comfy-health-card">
                  <div className="comfy-library-section-head"><strong>自动识别与本机体检</strong><span>{workflowMode(draftMapping)}</span></div>
                  <div className="comfy-health-pills">
                    <span className="is-good">✓ {draftMapping.inputImage ? "已识别图像输入" : "纯文生图工作流"}</span>
                    <span className={draftMapping.positivePrompt ? "is-good" : "is-muted"}>{draftMapping.positivePrompt ? "✓" : "·"} 正向提示词</span>
                    <span className={draftMapping.seed && draftMapping.steps && draftMapping.cfg ? "is-good" : "is-muted"}>{draftMapping.seed && draftMapping.steps && draftMapping.cfg ? "✓" : "·"} 采样参数</span>
                    {(draftMapping.referenceImage || draftMapping.supportsMultiReference) && <span className="is-good">✓ 支持参考图合成</span>}
                    <span className={mainModelValid ? "is-good" : "is-warning"}>{mainModelValid ? "✓" : "!"} {mainRef ? (mainType === "unet" ? "UNet" : "Checkpoint") : "模型节点未识别"}</span>
                    {missingParts.map((part) => <span className="is-warning" key={part} title={part}>缺少 {part}</span>)}
                  </div>
                  {mainRef && (
                    <label className="comfy-model-bind-field">
                      <span>绑定本机模型</span>
                      <select className="comfy-select" title={draftModel || "未选择模型"} value={draftModel} onChange={(event) => setDraftModel(event.target.value)}>
                        <option value="">未选择可用模型</option>
                        {draftModel && !modelChoices.includes(draftModel) && (
                          <option value={draftModel} title={draftModel}>
                            {draftModel}{catalog ? "（未安装）" : ""}
                          </option>
                        )}
                        {modelChoices.map((name) => <option key={name} value={name} title={name}>{name}</option>)}
                      </select>
                    </label>
                  )}
                  {profile && catalog && !mainModelValid && modelChoices.length === 0 && <p className="comfy-health-note is-warning">本机没有可用模型，请先安装 Checkpoint 或 UNet。</p>}
                  {profile && !catalog && <p className="comfy-health-note">尚未读取到 ComfyUI 本机模型目录，确认服务已启动后点工作台右上角 ↻ 刷新。</p>}
                  {missingParts.length > 0 && <p className="comfy-health-note is-warning">该工作流需要这些文件：{missingParts.join("、")}。安装依赖后即可使用。</p>}
                </div>

                <div className="comfy-draft-fields">
                  <label><span>工作流名称</span><input className="input" value={draftName} maxLength={48} onChange={(event) => setDraftName(event.target.value)} /></label>
                  <label><span>备注</span><input className="input" value={draftDesc} maxLength={100} placeholder="可选" onChange={(event) => setDraftDesc(event.target.value)} /></label>
                </div>

                <button type="button" className="comfy-advanced-toggle" aria-expanded={advancedOpen} onClick={() => setAdvancedOpen((open) => !open)}>
                  <span><strong>高级节点映射</strong><small>已自动绑定 {autoBindingCount} 个字段 · {advancedOpen ? "收起" : "点击展开手动微调"}</small></span><b>{advancedOpen ? "−" : "+"}</b>
                </button>
                {advancedOpen && (
                  <div className="comfy-advanced-grid">
                    {REF_FIELDS.map((field) => {
                      const options = field.valueType === "string" ? stringFieldOptions : numberOptions;
                      const selected = options.find((option) => option.value === fieldKey(draftMapping[field.key]));
                      return <label key={field.key}><span>{field.label}</span><select className="comfy-select" title={selected?.label || field.empty} value={fieldKey(draftMapping[field.key])} onChange={(event) => setRef(field.key, event.target.value)}><option value="">{field.empty}</option>{options.map((option) => <option key={option.value} value={option.value} title={option.label}>{option.label}</option>)}</select></label>;
                    })}
                    <label><span>输出节点</span><select className="comfy-select" value={draftMapping.outputNodeId || ""} onChange={(event) => setDraftMapping((prev) => ({ ...prev, outputNodeId: event.target.value || null }))}><option value="">自动收集输出</option>{nodes.filter((node) => node.isOutput).map((node) => <option key={node.nodeId} value={node.nodeId}>#{node.nodeId} {node.title}</option>)}</select></label>
                  </div>
                )}

                <details className="comfy-raw-drawer" open={rawOpen} onToggle={(event) => setRawOpen(event.currentTarget.open)}>
                  <summary>粘贴或编辑原始 API JSON</summary>
                  <textarea className="textarea" rows={8} value={rawText} onChange={(event) => setRawText(event.target.value)} spellCheck={false} />
                  <button type="button" className="btn btn-xs btn-ghost" disabled={busy || !rawText.trim()} onClick={() => void handlePasteInspect()}>解析并应用 JSON</button>
                </details>
                <footer className="comfy-editor-footer">
                  <span>{nodes.length} 个节点 · {workflowMode(draftMapping)}</span>
                  <button type="button" className="btn btn-sm btn-primary" disabled={busy || !draftName.trim()} onClick={() => void saveDraft(true)}>{busy ? "保存中…" : "保存并设为当前"}</button>
                </footer>
              </>
            )}
          </main>
        </div>
      </section>
    </div>
  );
};

import { invoke } from "@tauri-apps/api/core";
import type {
  ApiConfigImportResult,
  AppDataInfo,
  AppSettings,
  BackupCleanupResult,
  BridgePluginStatus,
  BridgeStatus,
  CapturedImage,
  ComfyWorkflowInspectResult,
  ComfyWorkflowItem,
  ComfyModelCatalog,
  FetchModelsResult,
  GenerateRequest,
  GenerationTask,
  LaunchPsResult,
  PhotoshopInstallation,
  PromptHistoryItem,
  PromptPreset,
  ProviderBalance,
  ProviderProfile,
  ProxyStatus,
  SdWebUiResources,
  SelectionBounds,
  UpdateMetadata,
  UpdateSource
} from "./types";

export const api = {
  getSettings: () => invoke<AppSettings>("get_settings"),
  saveSettings: (settings: AppSettings) => invoke<AppSettings>("save_settings", { settings }),
  exportApiConfig: (path: string) => invoke<number>("export_api_config", { path }),
  importApiConfig: (path: string) => invoke<ApiConfigImportResult>("import_api_config", { path }),
  getAppDataInfo: () => invoke<AppDataInfo>("get_app_data_info"),
  changeDataDir: (path: string) => invoke<AppDataInfo>("change_data_dir", { path }),
  openDataDir: () => invoke<void>("open_data_dir"),
  openLogsDir: () => invoke<void>("open_logs_dir"),
  openExternalUrl: (url: string) => invoke<void>("open_external_url", { url }),
  getPresets: () => invoke<PromptPreset[]>("get_presets"),
  savePresets: (presets: PromptPreset[]) => invoke<PromptPreset[]>("save_presets", { presets }),
  resetDefaultPresets: () => invoke<PromptPreset[]>("reset_default_presets"),
  getPromptHistory: () => invoke<PromptHistoryItem[]>("get_prompt_history"),
  clearPromptHistory: () => invoke<void>("clear_prompt_history"),
  deletePromptHistoryItem: (itemId: string) =>
    invoke<void>("delete_prompt_history_item", { itemId }),
  getTasks: () => invoke<GenerationTask[]>("get_tasks"),
  clearHistory: () => invoke<void>("clear_history"),
  deleteTask: (taskId: string) => invoke<void>("delete_task", { taskId }),
  setTaskFavorite: (taskId: string, favorite: boolean, group?: string | null) =>
    invoke<GenerationTask>("set_task_favorite", { taskId, favorite, group: group ?? null }),
  createFavoriteGroup: (name: string) => invoke<string[]>("create_favorite_group", { name }),
  renameFavoriteGroup: (oldName: string, newName: string) =>
    invoke<string[]>("rename_favorite_group", { oldName, newName }),
  deleteFavoriteGroup: (name: string) => invoke<string[]>("delete_favorite_group", { name }),
  openBackupDir: () => invoke<void>("open_backup_dir"),
  cleanupExpiredBackups: (days?: number) =>
    invoke<BackupCleanupResult>("cleanup_expired_backups", { days: days ?? null }),
  openTaskFolder: (taskId: string) => invoke<string>("open_task_folder", { taskId }),
  getBridgeStatus: () => invoke<BridgeStatus>("get_bridge_status"),
  resetBridgeConnection: () => invoke<BridgeStatus>("reset_bridge_connection"),
  getBridgePluginStatus: () => invoke<BridgePluginStatus>("get_bridge_plugin_status"),
  installBridgePlugin: () => invoke<BridgePluginStatus>("install_bridge_plugin"),
  resolveUxpDir: (path: string) => invoke<string>("resolve_uxp_dir", { path }),
  captureFromPs: (
    mode: "auto" | "selection" | "document",
    maxEdge?: number,
    contextPaddingPct?: number
  ) =>
    invoke<CapturedImage>("capture_from_ps", { mode, maxEdge, contextPaddingPct }),
  getCapturePreview: (captureId: string) =>
    invoke<string>("get_capture_preview", { captureId }),
  getImagePreview: (imageId: string) =>
    invoke<string>("get_image_preview", { imageId }),
  placeImageToPs: (params: {
    imageId: string;
    layerName?: string;
    fitMode?: string;
    bounds?: SelectionBounds | null;
    taskId?: string;
    expectedDocId?: number | null;
    preserveAspect?: boolean;
    replaceLayerId?: number | null;
    applyMask?: boolean;
    maskFeatherPx?: number;
    maskImageId?: string | null;
    selectionBounds?: SelectionBounds | null;
  }) =>
    invoke<{ ok: boolean; layerId?: number; layerName?: string }>("place_image_to_ps", {
      imageId: params.imageId,
      layerName: params.layerName,
      fitMode: params.fitMode,
      bounds: params.bounds ?? null,
      taskId: params.taskId,
      expectedDocId: params.expectedDocId ?? null,
      preserveAspect: params.preserveAspect ?? false,
      replaceLayerId: params.replaceLayerId ?? null,
      applyMask: params.applyMask,
      maskFeatherPx: params.maskFeatherPx,
      maskImageId: params.maskImageId ?? null,
      selectionBounds: params.selectionBounds ?? null
    }),
  getProxyStatus: () => invoke<ProxyStatus>("get_proxy_status"),
  fetchProviderModels: (profile: ProviderProfile) =>
    invoke<FetchModelsResult>("fetch_provider_models", { profile }),
  listComfyWorkflows: () => invoke<ComfyWorkflowItem[]>("list_comfy_workflows"),
  listComfyWorkflowTemplates: () => invoke<ComfyWorkflowItem[]>("list_comfy_workflow_templates"),
  fetchComfyCatalog: (profile: ProviderProfile) =>
    invoke<ComfyModelCatalog>("fetch_comfy_catalog", { profile }),
  inspectComfyWorkflow: (rawJson: string, suggestedName?: string | null) =>
    invoke<ComfyWorkflowInspectResult>("inspect_comfy_workflow", {
      rawJson,
      suggestedName: suggestedName ?? null
    }),
  inspectComfyWorkflowFile: (path: string) =>
    invoke<ComfyWorkflowInspectResult>("inspect_comfy_workflow_file", { path }),
  inspectComfyWorkflowContent: (filename: string, contentBase64: string) =>
    invoke<ComfyWorkflowInspectResult>("inspect_comfy_workflow_content", { filename, contentBase64 }),
  saveComfyWorkflow: (item: ComfyWorkflowItem) =>
    invoke<ComfyWorkflowItem[]>("save_comfy_workflow", { item }),
  deleteComfyWorkflow: (workflowId: string) =>
    invoke<ComfyWorkflowItem[]>("delete_comfy_workflow", { workflowId }),
  fetchSdWebUiResources: (profile: ProviderProfile) =>
    invoke<SdWebUiResources>("fetch_sd_webui_resources", { profile }),
  queryProviderBalance: (profile: ProviderProfile) =>
    invoke<ProviderBalance>("query_provider_balance", { profile }),
  polishPrompt: (params: {
    profileId: string;
    prompt: string;
    model: string;
    polishModel: string;
    isEdit: boolean;
    lockShape?: boolean;
  }) => invoke<string>("polish_prompt", params),
  submitGeneration: (req: GenerateRequest) =>
    invoke<GenerationTask>("submit_generation", { req }),
  cancelTask: (taskId: string) => invoke<void>("cancel_task", { taskId }),
  snapToPhotoshop: () => invoke<void>("snap_to_photoshop"),
  lockPsPosition: () => invoke<AppSettings>("lock_ps_position"),
  unlockPsPosition: () => invoke<AppSettings>("unlock_ps_position"),
  focusPhotoshop: () => invoke<boolean>("focus_photoshop"),
  listPhotoshopInstallations: () =>
    invoke<PhotoshopInstallation[]>("list_photoshop_installations"),
  launchPhotoshop: (path?: string, forceNew?: boolean) =>
    invoke<LaunchPsResult>("launch_photoshop", {
      path: path ?? null,
      forceNew: forceNew ?? false
    }),
  getAppVersion: () => invoke<string>("get_app_version"),
  checkUpdate: (source?: UpdateSource, silent = false) =>
    invoke<UpdateMetadata | null>("check_update", { source: source ?? null, silent })
};

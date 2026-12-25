import { invoke } from "@tauri-apps/api/core";
import type {
  AppDataInfo,
  AppSettings,
  BridgePluginStatus,
  BridgeStatus,
  CapturedImage,
  FetchModelsResult,
  GenerateRequest,
  GenerationTask,
  PromptHistoryItem,
  PromptPreset,
  ProviderProfile,
  SelectionBounds
} from "./types";

export const api = {
  getSettings: () => invoke<AppSettings>("get_settings"),
  saveSettings: (settings: AppSettings) => invoke<AppSettings>("save_settings", { settings }),
  getAppDataInfo: () => invoke<AppDataInfo>("get_app_data_info"),
  changeDataDir: (path: string) => invoke<AppDataInfo>("change_data_dir", { path }),
  openDataDir: () => invoke<void>("open_data_dir"),
  openLogsDir: () => invoke<void>("open_logs_dir"),
  getPresets: () => invoke<PromptPreset[]>("get_presets"),
  savePresets: (presets: PromptPreset[]) => invoke<PromptPreset[]>("save_presets", { presets }),
  getPromptHistory: () => invoke<PromptHistoryItem[]>("get_prompt_history"),
  clearPromptHistory: () => invoke<void>("clear_prompt_history"),
  getTasks: () => invoke<GenerationTask[]>("get_tasks"),
  clearHistory: () => invoke<void>("clear_history"),
  deleteTask: (taskId: string) => invoke<void>("delete_task", { taskId }),
  openBackupDir: () => invoke<void>("open_backup_dir"),
  openTaskFolder: (taskId: string) => invoke<string>("open_task_folder", { taskId }),
  getBridgeStatus: () => invoke<BridgeStatus>("get_bridge_status"),
  resetBridgeConnection: () => invoke<BridgeStatus>("reset_bridge_connection"),
  getBridgePluginStatus: () => invoke<BridgePluginStatus>("get_bridge_plugin_status"),
  installBridgePlugin: () => invoke<BridgePluginStatus>("install_bridge_plugin"),
  resolveUxpDir: (path: string) => invoke<string>("resolve_uxp_dir", { path }),
  captureFromPs: (mode: "auto" | "selection" | "document", maxEdge?: number) =>
    invoke<CapturedImage>("capture_from_ps", { mode, maxEdge }),
  getCapturePreview: (captureId: string) =>
    invoke<string>("get_capture_preview", { captureId }),
  placeImageToPs: (params: {
    imageId: string;
    layerName?: string;
    fitMode?: string;
    bounds?: SelectionBounds | null;
    taskId?: string;
  }) =>
    invoke<{ ok: boolean; layerName?: string }>("place_image_to_ps", {
      imageId: params.imageId,
      layerName: params.layerName,
      fitMode: params.fitMode,
      bounds: params.bounds ?? null,
      taskId: params.taskId
    }),
  fetchProviderModels: (profile: ProviderProfile) =>
    invoke<FetchModelsResult>("fetch_provider_models", { profile }),
  polishPrompt: (params: {
    profileId: string;
    prompt: string;
    model: string;
    polishModel: string;
    isEdit: boolean;
  }) => invoke<string>("polish_prompt", params),
  submitGeneration: (req: GenerateRequest) =>
    invoke<GenerationTask>("submit_generation", { req }),
  cancelTask: (taskId: string) => invoke<void>("cancel_task", { taskId }),
  snapToPhotoshop: () => invoke<void>("snap_to_photoshop"),
  focusPhotoshop: () => invoke<boolean>("focus_photoshop")
};

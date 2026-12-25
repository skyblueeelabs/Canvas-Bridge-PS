import { invoke } from "@tauri-apps/api/core";
import type {
  AppSettings,
  BridgeStatus,
  CapturedImage,
  FetchModelsResult,
  GenerateRequest,
  GenerationTask,
  PromptPreset,
  ProviderProfile,
  SelectionBounds
} from "./types";

export const api = {
  getSettings: () => invoke<AppSettings>("get_settings"),
  saveSettings: (settings: AppSettings) => invoke<AppSettings>("save_settings", { settings }),
  getPresets: () => invoke<PromptPreset[]>("get_presets"),
  savePresets: (presets: PromptPreset[]) => invoke<PromptPreset[]>("save_presets", { presets }),
  getTasks: () => invoke<GenerationTask[]>("get_tasks"),
  clearHistory: () => invoke<void>("clear_history"),
  getBridgeStatus: () => invoke<BridgeStatus>("get_bridge_status"),
  captureFromPs: (mode: "auto" | "selection" | "document", maxEdge?: number) =>
    invoke<CapturedImage>("capture_from_ps", { mode, maxEdge }),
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
  submitGeneration: (req: GenerateRequest) =>
    invoke<GenerationTask>("submit_generation", { req }),
  cancelTask: (taskId: string) => invoke<void>("cancel_task", { taskId }),
  snapToPhotoshop: () => invoke<void>("snap_to_photoshop"),
  focusPhotoshop: () => invoke<boolean>("focus_photoshop")
};

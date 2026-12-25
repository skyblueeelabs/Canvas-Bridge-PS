export type ProviderProtocol = "open-ai-compat" | "gemini";

export interface ProviderProfile {
  id: string;
  name: string;
  protocol: ProviderProtocol;
  presetTag: string;
  baseUrl: string;
  apiKey: string;
  defaultModel: string;
  imageModels: string[];
  allModels: string[];
}

export type DockMode = "smart-ps-top" | "always-on-top" | "normal";

export interface AppSettings {
  profiles: ProviderProfile[];
  activeProfileId: string;
  dockMode: DockMode;
  autoSnapPs: boolean;
  autoPlaceAfterGen: boolean;
  returnFocusToPs: boolean;
  captureMaxEdge: number;
  defaultFitMode: "selection" | "canvas" | "center";
  bridgePort: number;
}

export interface SelectionBounds {
  left: number;
  top: number;
  right: number;
  bottom: number;
  width: number;
  height: number;
}

export interface PsDocSnapshot {
  hasDocument: boolean;
  documentId?: number;
  title?: string;
  width?: number;
  height?: number;
  resolution?: number;
  hasSelection?: boolean;
  selectionBounds?: SelectionBounds | null;
}

export interface BridgeStatus {
  connected: boolean;
  port: number;
  lastSeenMs?: number | null;
  doc: PsDocSnapshot;
  psWindowFound: boolean;
}

export interface CapturedImage {
  id: string;
  width: number;
  height: number;
  docWidth: number;
  docHeight: number;
  bounds: SelectionBounds;
  isSelection: boolean;
  docTitle: string;
  previewDataUrl: string;
}

export interface ReferenceImageItem {
  id: string;
  name: string;
  mime: string;
  base64: string;
  previewUrl: string;
}

export interface GenerateRequest {
  profileId: string;
  model: string;
  prompt: string;
  aspectRatio: string;
  size: string;
  resolutionTier: string;
  count: number;
  captureId?: string | null;
  captureBounds?: SelectionBounds | null;
  referenceImages: Array<{ name: string; mime: string; base64: string }>;
  autoPlace: boolean;
  fitMode: string;
}

export type TaskStatus = "pending" | "running" | "succeeded" | "failed" | "cancelled";

export interface GeneratedImage {
  id: string;
  width: number;
  height: number;
  previewDataUrl: string;
}

export interface GenerationTask {
  id: string;
  createdAt: string;
  profileName: string;
  model: string;
  prompt: string;
  status: TaskStatus;
  statusText: string;
  error?: string | null;
  results: GeneratedImage[];
  captureId?: string | null;
  captureBounds?: SelectionBounds | null;
  fitMode: string;
  placed: boolean;
  durationMs?: number | null;
}

export interface PromptPreset {
  id: string;
  title: string;
  prompt: string;
}

export interface FetchModelsResult {
  imageModels: string[];
  allModels: string[];
  total: number;
}

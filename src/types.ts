export type ProviderProtocol = "open-ai-compat" | "gemini" | "running-hub" | "sd-web-ui";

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
  polishModel: string;
  supportsImage: boolean;
  supportsText: boolean;
  websiteUrl?: string;
  customModels?: string[];
  enabledImageModels?: string[];
  enabledTextModels?: string[];
  authCode?: string;
}

export type DockMode = "smart-ps-top" | "always-on-top" | "normal";

export interface FollowAnchor {
  rx: number;
  ry: number;
  rw: number;
  rh: number;
}

export type UpdateSource = "auto" | "gitee" | "github";

export interface UpdateMetadata {
  currentVersion: string;
  version: string;
  date?: string | null;
  body?: string | null;
  rawJson: Record<string, unknown>;
  rid: number;
}

export interface AppSettings {
  profiles: ProviderProfile[];
  activeProfileId: string;
  activePolishProfileId: string;
  dockMode: DockMode;
  autoSnapPs: boolean;
  followPsAnchor?: boolean;
  followAnchor?: FollowAnchor | null;
  autoPlaceAfterGen: boolean;
  returnFocusToPs: boolean;
  captureMaxEdge: number;
  captureUploadLimitMb: number;
  customUxpDir: string;
  defaultFitMode: "selection" | "canvas" | "center";
  bridgePort: number;
  backupDir: string;
  backupOriginal: boolean;
  saveAiImages: boolean;
  keepPlacedOnly: boolean;
  keepLatestOnly: boolean;
  builtinSeedVersion: number;
  autoCheckUpdate?: boolean;
  updateSource?: UpdateSource;
  skippedUpdateVersion?: string;
  lastUpdateCheckAt?: string | null;
  favoriteGroups?: string[];
  lockShapeOnEdit?: boolean;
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
  bindError?: string | null;
}

export interface BridgePluginStatus {
  installed: boolean;
  needsUpdate: boolean;
  version: string;
  installedVersion: string;
  installedPaths: string[];
  targets: string[];
  psRunning: boolean;
}

export interface AppDataInfo {
  dataDir: string;
  defaultDir: string;
  isDefault: boolean;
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
  docId?: number | null;
  previewDataUrl: string;
}

export interface ReferenceImageItem {
  id: string;
  name: string;
  mime: string;
  base64: string;
  previewUrl: string;
}

export interface GenerationSlot {
  profileId: string;
  model: string;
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
  sourceName?: string | null;
  captureDocId?: number | null;
  slots?: GenerationSlot[];
  autoPlace: boolean;
  fitMode: string;
  lockShape?: boolean;
  denoisingStrength?: number;
  negativePrompt?: string;
  steps?: number;
  cfgScale?: number;
}

export type TaskStatus = "pending" | "running" | "succeeded" | "failed" | "cancelled";

export interface GeneratedImage {
  id: string;
  width: number;
  height: number;
  previewDataUrl: string;
  model?: string;
  providerName?: string;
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
  captureDocId?: number | null;
  sourceName?: string | null;
  profileId?: string;
  slots?: GenerationSlot[];
  aspectRatio?: string;
  resolutionTier?: string;
  count?: number;
  autoPlace?: boolean;
  fitMode: string;
  placed: boolean;
  durationMs?: number | null;
  favorite?: boolean;
  favoriteGroup?: string;
}

export interface ApiConfigImportResult {
  settings: AppSettings;
  totalInFile: number;
  updatedCount: number;
  addedCount: number;
}

export interface PromptPreset {
  id: string;
  title: string;
  prompt: string;
}

export interface PromptHistoryItem {
  id: string;
  prompt: string;
  createdAt: string;
  model?: string;
}

export interface FetchModelsResult {
  imageModels: string[];
  allModels: string[];
  total: number;
}

export interface ProviderBalance {
  supported: boolean;
  summary: string;
  detail?: string;
  checkedAt?: string;
}

export type LogLevel = "info" | "ok" | "warn" | "error";

export interface LogEntry {
  id: string;
  time: string;
  level: LogLevel;
  text: string;
  detail?: string;
}

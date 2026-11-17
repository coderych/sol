// 公共契约；源码在 api 下按能力分文件维护。
export type JsonValue = null | boolean | number | string | JsonValue[] | JsonObject;
export interface JsonObject {
  [key: string]: JsonValue;
}
export type Unsubscribe = () => void;
export interface CallOptions {
  invocationId?: string;
  signal?: AbortSignal;
  timeoutMs?: number;
}
export type SolErrorCode =
  | "PERMISSION_DENIED"
  | "OS_PERMISSION_DENIED"
  | "INVALID_ARGUMENT"
  | "INVALID_CONTEXT"
  | "NOT_FOUND"
  | "CONFLICT"
  | "CANCELLED"
  | "TIMEOUT"
  | "UNSUPPORTED_PLATFORM"
  | "UNSUPPORTED_FORMAT"
  | "NETWORK_ERROR"
  | "PROVIDER_ERROR"
  | "QUOTA_EXCEEDED"
  | "IO_ERROR"
  | "TARGET_CHANGED"
  | "TARGET_UNAVAILABLE";
export interface SolError extends Error {
  code: SolErrorCode;
  details?: JsonObject; // 仅包含可展示的脱敏数据。
}
export interface Point {
  x: number;
  y: number;
}
export interface Rect extends Point {
  width: number;
  height: number;
}
export interface Color {
  r: number;
  g: number;
  b: number;
  a: number;
  hex: string;
}

export interface ImageInput {
  kind: "image";
  assetId: string;
  mimeType: string;
  width: number;
  height: number;
}
export interface PathItem {
  kind: "file" | "folder";
  pathToken: string; // 宿主句柄；不等于任意文件系统读权限。
  name: string;
  displayPath: string;
  snapshotAssetId?: string; // 历史文件副本；目录没有此字段。
  availability: "available" | "missing" | "saving" | "failed";
  error?: { code: SolErrorCode; message: string };
}
export type InputPayload =
  | { kind: "text"; text: string; html?: string; rtf?: string }
  | ImageInput
  | { kind: "paths"; items: PathItem[] };
export interface InvocationContext {
  invocationId: string;
  sessionId: string;
  commandId: string;
  commandCode: string;
  variantId?: string;
  query: string; // 未裁剪的原始查询。
  input?: InputPayload;
  args?: JsonValue; // 仅用于声明了参数 schema 的命令调用。
  trigger: "launcher" | "shortcut" | "plugin";
  signal: AbortSignal; // SDK 本地对象，不跨 IPC 序列化。
}
export interface ActionResult {
  data?: JsonValue;
}
export type ActionHandler = (
  context: InvocationContext,
) => Promise<ActionResult | void> | ActionResult | void;

export type Presentation = "embedded" | "detached" | "overlay" | "script" | "settings";
export type CommandType = "script" | "ui";
export interface ThemeSnapshot {
  appearance: "light" | "dark";
  reducedMotion: boolean;
  fontScale: number;
}
export interface HostInfo {
  apiVersion: number;
  hostVersion: string;
  platform: "windows" | "macos" | "linux";
  locale: string;
  theme: ThemeSnapshot;
  presentation: Presentation;
}
export interface CapabilityStatus {
  feature: string;
  supported: boolean;
  authorized: boolean;
  osPermission: "granted" | "denied" | "prompt" | "not-required";
  reason?: string;
}
export interface CommandCall {
  query?: string;
  input?: InputPayload;
  args?: JsonValue;
}
export interface CommandOpenResult {
  invocationId: string;
  sessionId: string;
  reused: boolean;
}
export interface SettingsSnapshot<T> {
  revision: number;
  values: T;
}
export interface SettingsWriteOptions extends CallOptions {
  expectedRevision: number;
}
export interface SubInputOptions {
  value: string;
  placeholder: string;
  disabled?: boolean;
}
export interface SubInputEvent {
  value: string;
  event: "change" | "submit";
}
export interface ToastOptions {
  message: string;
  tone?: "info" | "success" | "error";
}
export interface ConfirmOptions {
  title: string;
  message: string;
  confirmLabel?: string;
  cancelLabel?: string;
}

export interface IconRequest {
  source:
    | { kind: "application"; appId: string }
    | { kind: "default-browser" }
    | { kind: "path"; pathToken: string }
    | { kind: "process"; process: ProcessRef }
    | { kind: "plugin"; pluginId: string }
    | { kind: "system"; object: "text" | "clipboard" | "file" | "folder" };
  size: number; // CSS px；宿主按设备缩放返回相应图像。
}
export interface IconAsset {
  assetId: string;
  width: number;
  height: number;
  source: "native" | "plugin";
}
export interface AssetInfo {
  id: string;
  mimeType: string;
  byteSize: number;
  width?: number;
  height?: number;
  durationMs?: number;
}
export interface AssetUrl {
  url: string;
  release: Unsubscribe;
}
export interface ImageBytes {
  bytes: Uint8Array;
  mimeType: "image/png" | "image/jpeg" | "image/webp";
}
export type Annotation =
  | { kind: "pen"; points: Point[]; color: string; width: number }
  | { kind: "arrow" | "line"; from: Point; to: Point; color: string; width: number }
  | { kind: "rectangle" | "ellipse"; rect: Rect; color: string; width: number }
  | { kind: "text"; point: Point; text: string; color: string; fontSize: number };
export interface ImageEdit {
  crop?: Rect;
  annotations?: Annotation[];
  redactions?: { rect: Rect; mode: "mosaic" | "solid"; blockSize?: number }[];
}
export interface ExportOptions {
  suggestedName: string;
  format?: "png" | "jpeg" | "webp" | "mp4" | "gif";
}
export interface ExportResult {
  saved: boolean;
  displayPath?: string;
}

export interface ClipboardContent {
  primary: InputPayload;
  alternatives: InputPayload[]; // 同一次复制的其他语义格式；不把文件格式退化为路径文本。
}
export interface ClipboardHistoryItem {
  id: string;
  content: ClipboardContent;
  preview: string;
  createdAt: number;
  lastUsedAt?: number;
  pinned: boolean;
  snapshotState: "ready" | "saving" | "partial" | "failed";
  snapshotError?: { code: SolErrorCode; message: string };
}
export interface HistoryQuery {
  query?: string;
  kinds?: ("text" | "image" | "file" | "folder")[];
  pinnedOnly?: boolean;
  cursor?: string;
  limit?: number;
}
export interface HistoryPage {
  items: ClipboardHistoryItem[];
  nextCursor?: string;
}
export interface PasteResult {
  pasted: boolean;
  clipboardRestored: boolean;
  reason?: string;
}

export interface NetworkInterface {
  id: string;
  name: string;
  up: boolean;
  loopback: boolean;
  addresses: {
    address: string;
    family: "ipv4" | "ipv6";
    scope: "global" | "private" | "link-local" | "loopback";
  }[];
}
export interface LocalIpOptions {
  interfaceId?: string;
  family?: "ipv4" | "ipv6";
}
export interface HttpAuth {
  secretField: string;
  placement: "header" | "query" | "form";
  name: string;
  prefix?: string;
}
export interface HttpRequest {
  url: string;
  method?: "GET" | "POST" | "PUT" | "PATCH" | "DELETE";
  headers?: Record<string, string>;
  body?: string | JsonValue;
  auth?: HttpAuth[]; // 宿主凭据注入；请求/错误/日志不回显凭据。
  responseType?: "text" | "json";
  maxResponseBytes?: number;
}
export interface HttpResponse {
  status: number;
  headers: Record<string, string>;
  body: string | JsonValue;
}
export interface ProcessRef {
  pid: number;
  startedAt: string;
}
export interface ProcessEntry extends ProcessRef {
  name: string;
  executableName?: string;
  ports: { port: number; protocol: "tcp" | "udp"; address: string }[];
  portsAvailable: boolean;
  terminationAllowed: boolean;
}
export interface ProcessQuery {
  name?: string;
  port?: number;
}
export type TerminateResult =
  | { terminated: true }
  | { terminated: false; reason: string; manualCommand: string; shell: "powershell" | "posix" };

export interface CaptureSource {
  id: string;
  kind: "display" | "window";
  name: string;
  bounds: Rect; // 物理像素；默认桌面坐标，门户来源使用图像自身坐标。
  scaleFactor: number;
  coordinateSpace?: "source";
  cursorIncluded?: boolean;
}
export interface CaptureSelectionRequest {
  sourceId: string;
  mode: "region" | "window" | "display";
  rect: Rect; // 在来源 coordinateSpace 中的物理像素，由宿主校验后签发 targetId。
}
export interface CaptureSelection {
  targetId: string;
  sourceId: string;
  mode: "region" | "window" | "display";
  rect: Rect;
}
export interface CaptureOptions {
  selection: CaptureSelection;
  includeCursor?: boolean;
}
export interface ScrollCaptureOptions {
  selection: CaptureSelection;
  mode: "auto" | "manual";
  maxHeight?: number;
}
export interface ScrollCaptureState {
  taskId: string;
  state: "capturing" | "stitching" | "completed" | "failed" | "cancelled";
  capturedFrames: number;
  height: number;
  error?: SolErrorCode;
}
export interface AudioDevice {
  id: string;
  name: string;
  kind: "system" | "microphone";
}
export interface AudioTrackOptions {
  enabled: boolean;
  deviceId?: string;
  volume?: number;
}
export interface RecordingOptions {
  selection: CaptureSelection;
  format: "mp4" | "gif";
  fps: number;
  systemAudio: AudioTrackOptions;
  microphone: AudioTrackOptions;
  includeCursor: boolean;
}
export interface RecordingSnapshot {
  taskId: string;
  state: "starting" | "recording" | "paused" | "finalizing" | "completed" | "failed" | "cancelled";
  elapsedMs: number;
  byteSize: number;
  format: "mp4" | "gif";
  systemAudio: AudioTrackOptions;
  microphone: AudioTrackOptions;
  /** completed 时 QUOTA_EXCEEDED 表示容量停止，已生成的结果资产仍可用。 */
  error?: { code: SolErrorCode; message: string };
  resultAssetId?: string;
}
export interface RecordingResult {
  taskId: string;
  asset: AssetInfo;
}

export interface OcrBlock {
  id: string;
  text: string;
  bounds: Rect;
  confidence?: number;
}
export interface OcrResult {
  text: string;
  blocks: OcrBlock[];
  language?: string;
}
export interface OcrOptions {
  language?: string;
  region?: Rect;
}

export interface FileSelectOptions {
  mode: "file" | "directory";
  multiple?: boolean;
  access: "read" | "read-write";
}
export interface PluginProjectOptions {
  rootToken: string;
  template: "script" | "ui" | "mixed";
  id: string;
  name: string;
}
export interface ManifestDiagnostic {
  path: string;
  message: string;
  severity: "error" | "warning";
}

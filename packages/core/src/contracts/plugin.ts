/**
 * 插件清单、SDK 与宿主共享的公共类型。
 * 这些类型是 04 文档的唯一 TS 事实源，SDK 与 Rust 通过同一组 JSON 结构通信。
 */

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

export interface Point {
  x: number;
  y: number;
}

export interface Rect extends Point {
  width: number;
  height: number;
}

export interface ImageInput {
  kind: "image";
  assetId: string;
  mimeType: string;
  width: number;
  height: number;
}

export type PathAvailability = "available" | "missing" | "saving" | "failed";

export interface PathItem {
  kind: "file" | "folder";
  pathToken: string;
  name: string;
  displayPath: string;
  snapshotAssetId?: string;
  availability: PathAvailability;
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
  query: string;
  input?: InputPayload;
  args?: JsonValue;
  trigger: "launcher" | "shortcut" | "plugin";
  signal: AbortSignal;
}

export interface ActionResult {
  data?: JsonValue;
}

export type ActionHandler = (
  context: InvocationContext,
) => Promise<ActionResult | void> | ActionResult | void;

export type Presentation = "embedded" | "detached" | "overlay" | "script" | "settings";
export type PluginType = "script" | "ui";

export interface ThemeSnapshot {
  appearance: "light" | "dark";
  reducedMotion: boolean;
  fontScale: number;
}

export interface HostInfo {
  apiVersion?: number;
  hostVersion?: string;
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

export interface SettingsSnapshot<T = JsonObject> {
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

/** 插件清单中声明的关键词匹配方式。 */
export type PluginKeywordType = "exact" | "prefix" | "fuzzy" | "regexp";

export interface PluginKeyword {
  name: string;
  type: PluginKeywordType;
}

/** 内容规则只筛选候选，不承担语言识别或最终参数校验。 */
export type PluginMatchRule =
  | {
      type: "text";
      minLength?: number;
      maxLength?: number;
      regexp?: string;
      format?: "ip";
    }
  | {
      type: "image";
      mimeTypes?: string[];
      minWidth?: number;
      minHeight?: number;
      maxWidth?: number;
      maxHeight?: number;
    }
  | { type: "file"; extensions?: string[]; maxCount?: number }
  | { type: "folder"; maxCount?: number };

export type PluginPermission =
  | "secrets:read"
  | "icons:read"
  | "assets:export"
  | "clipboard:read"
  | "clipboard:write"
  | "clipboard:history"
  | "clipboard:paste"
  | "network:interfaces"
  | "browser:open"
  | "http"
  | "process:list"
  | "process:terminate"
  | "system:lock"
  | "system:sleep"
  | "system:empty-recycle-bin"
  | "screen:capture"
  | "screen:record"
  | "ocr:recognize"
  | "commands:call";

export type PluginAfterSuccess = "hide" | "keep";
export type PluginPresentation = "embedded" | "detached" | "overlay";
export type PluginInstanceMode = "single" | "multiple";

export interface PluginCommandManifest {
  code: string;
  name: string;
  handler?: string;
  entry?: string;
  presentation?: PluginPresentation;
  /** 清单同时兼容 instance 与 multiple 两种写法。 */
  instance?: PluginInstanceMode;
  multiple?: boolean;
  detachable?: boolean;
  keywords?: PluginKeyword[];
  matches?: PluginMatchRule[];
  argsSchema?: JsonObject | string;
  resultSchema?: JsonObject | string;
  icon?: string;
  afterSuccess?: PluginAfterSuccess;
  role?: "text-search";
}

export interface PluginCommandTemplate {
  code: string;
  handler?: string;
  entry?: string;
  presentation?: PluginPresentation;
  instance?: PluginInstanceMode;
  multiple?: boolean;
  detachable?: boolean;
  itemsSetting: string;
  keywords?: PluginKeyword[];
  matches?: PluginMatchRule[];
  afterSuccess?: PluginAfterSuccess;
  role?: "text-search";
}

export interface PluginManifest {
  schemaVersion: number;
  apiVersion: number;
  type: PluginType;
  minHostVersion?: string;
  id: string;
  name: string;
  version: string;
  description?: string;
  icon?: string;
  runtime?: string;
  settingsSchema: JsonObject | string;
  settingsVersion: number;
  settingsDefaults: JsonObject | string;
  settingsEntry?: string;
  commands?: PluginCommandManifest[];
  commandTemplates?: PluginCommandTemplate[];
  permissions?: PluginPermission[];
}

/** 宿主投影出的有效命令元数据；不含插件业务配置。 */
export interface PluginCommandInfo {
  id: string;
  pluginId: string;
  code: string;
  name: string;
  type: PluginType;
  presentation: PluginPresentation | "script";
  detachable: boolean;
  multiple: boolean;
  keywords: PluginKeyword[];
  matches: PluginMatchRule[];
  afterSuccess: PluginAfterSuccess;
  enabled: boolean;
  role: "text-search" | null;
  variantId: string | null;
  iconUrl: string | null;
  entryUrl: string | null;
}

export interface PluginFormField {
  key: string;
  title: string;
  kind: string;
  secret: boolean;
  options: JsonValue[];
  minimum?: number | null;
  maximum?: number | null;
}

export interface PluginSettingsDetails {
  revision: number;
  schema: JsonObject;
  defaults: JsonObject;
  values: JsonObject;
  secrets: string[];
  schemaVersion: number;
  entryUrl: string | null;
  fields: PluginFormField[];
}

export interface InstalledPluginInfo {
  id: string;
  name: string;
  type: PluginType;
  version: string;
  description: string | null;
  iconUrl: string | null;
  enabled: boolean;
  installedAt: number;
  source: string | null;
  permissions: PluginPermission[];
  commands: PluginCommandInfo[];
  settings: PluginSettingsDetails;
  diagnostics: string[];
}

export interface PluginInstallRequest {
  path: string;
}

export interface PluginEnableRequest {
  pluginId: string;
  enabled: boolean;
}

export interface PluginUninstallRequest {
  pluginId: string;
  removeData: boolean;
}

export interface PluginSettingsSaveRequest {
  pluginId: string;
  values: JsonObject;
  expectedRevision: number;
}

export interface PluginSettingsResetRequest {
  pluginId: string;
  expectedRevision: number;
}

export interface PluginSecretRequest {
  pluginId: string;
  field: string;
  value?: string;
}

export interface PluginRunRequest {
  commandId: string;
  query: string;
  input?: InputPayload;
  trigger?: "launcher" | "shortcut" | "plugin";
}

/** 顶层插件命令执行结果；ui 返回已建立的会话。 */
export interface PluginRunResult {
  commandId: string;
  pluginId: string;
  type: PluginType;
  invocationId: string;
  sessionId: string;
  afterSuccess: PluginAfterSuccess;
  durationMs: number;
}

export interface PluginSessionInfo {
  sessionId: string;
  pluginId: string;
  commandId: string;
  name: string;
  commandName: string;
  iconUrl: string | null;
  presentation: PluginPresentation | "script";
  detached: boolean;
  detachable: boolean;
  subInput: SubInputOptions | null;
}

export interface PluginMatchRequest {
  query: string;
  inputKinds: Array<"text" | "image" | "files">;
  hasInput: boolean;
  text?: string;
  image?: { mimeType: string; width: number; height: number };
  files?: Array<{ kind: "file" | "folder"; name: string }>;
}

export interface PluginMatchHit {
  commandId: string;
  score: number;
}

export interface PluginBridgeRequest {
  requestId: string;
  invocationId?: string;
  method: string;
  params?: JsonObject;
}

export interface PluginBridgeError {
  code: SolErrorCode;
  message: string;
  details?: JsonObject;
}

export interface PluginBridgeResponse {
  requestId: string;
  ok: boolean;
  result?: JsonValue;
  error?: PluginBridgeError;
}

export interface Color {
  r: number;
  g: number;
  b: number;
  a: number;
  hex: string;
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
  alternatives: InputPayload[];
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
  auth?: HttpAuth[];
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
  bounds: Rect;
  scaleFactor: number;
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

export interface IconRequest {
  source:
    | { kind: "application"; appId: string }
    | { kind: "default-browser" }
    | { kind: "path"; pathToken: string }
    | { kind: "process"; process: { pid: number; startedAt: string } }
    | { kind: "plugin"; pluginId: string }
    | { kind: "system"; object: "text" | "clipboard" | "file" | "folder" };
  size: number;
}

export interface IconAsset {
  assetId: string;
  width: number;
  height: number;
  source: "native" | "plugin";
}

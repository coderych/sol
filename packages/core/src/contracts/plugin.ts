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
  | "INCOMPATIBLE_SDK"
  | "UNSUPPORTED_PLATFORM"
  | "UNSUPPORTED_FORMAT"
  | "NETWORK_ERROR"
  | "PROVIDER_ERROR"
  | "QUOTA_EXCEEDED"
  | "IO_ERROR"
  | "TARGET_CHANGED"
  | "CONFIRM_REQUIRED"
  | "EDITOR_NOT_FOUND"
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
  /** 剪贴板历史等宿主来源可提供编码后的字节数。 */
  byteSize?: number;
  /** 图片来源文件名；原始位图或无法确定单一文件时省略。 */
  name?: string;
}
export interface FileEntry {
  name: string;
  kind: "file" | "directory";
  size?: number;
}

export interface PathItem {
  kind: "file" | "folder";
  pathToken: string; // 宿主句柄；不等于任意文件系统读权限。
  name: string;
  displayPath: string;
  snapshotAssetId?: string; // 历史文件副本；目录没有此字段。
  availability: "available" | "missing" | "saving" | "failed";
  error?: { code: SolErrorCode; message: string };
  /** 文件字节数；目录或来源不可用时省略。 */
  byteSize?: number;
  /** 抓取时的原文件修改时间，Unix 毫秒。 */
  modifiedAt?: number;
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
  locale: string; // 调用时宿主语言，如 "zh-CN"。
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
export type HeaderMode = "host" | "none";
export type ChromeMode = "host" | "system" | "none";
export interface WindowOptions {
  width?: number;
  height?: number;
  minWidth?: number;
  minHeight?: number;
  center?: boolean;
  resizable?: boolean;
  alwaysOnTop?: boolean;
  header?: HeaderMode;
  chrome?: ChromeMode;
  title?: string;
}
export interface WindowInsets {
  top: number;
  left: number;
  right: number;
  bottom: number;
}
export interface PluginWindowState {
  presentation: Presentation;
  title: string;
  header: HeaderMode;
  chrome: ChromeMode;
  visible: boolean;
  focused: boolean;
  minimized: boolean;
  maximized: boolean;
  fullscreen: boolean;
  alwaysOnTop: boolean;
  resizable: boolean;
  escapeEnabled: boolean;
  bounds: Rect; // 逻辑像素；跨屏 DPI 以 scaleFactor 换算。
  scaleFactor: number;
  insets: WindowInsets;
}
export interface ThemeSnapshot {
  appearance: "light" | "dark";
  reducedMotion: boolean;
  fontScale: number;
}
export interface HostInfo {
  sdkVersion: string;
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
  focus?: boolean;
  focusHeader?: boolean;
}
export interface SubInputEvent {
  value: string;
  event: "change" | "submit" | "navigate";
  direction?: "up" | "down" | "left" | "right";
}
export interface HeaderKeyEvent {
  key: string;
  code: string;
  altKey: boolean;
  ctrlKey: boolean;
  metaKey: boolean;
  shiftKey: boolean;
  repeat: boolean;
  isComposing: boolean;
  defaultPrevented: boolean;
  keyCode: number;
  value: string;
  selectionStart: number | null;
  selectionEnd: number | null;
}
export interface DefaultActionEvent {
  readonly action: "escape" | "toggleDetached";
  readonly source: "header" | "content";
  readonly defaultPrevented: boolean;
  /** 只取消本次宿主默认动作；必须在回调内同步调用。 */
  preventDefault(): void;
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
    /** 按文件名或扩展名查询系统关联图标，不要求目标存在。 */
    | { kind: "file-type"; name: string }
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
  /**
   * 以 SSE 增量方式消费响应；为 true 时 responseType 固定按 text 处理。
   * 增量事件只能通过 `sol.http.stream(request, { onEvent })` 获取；直接调用
   * `sol.http.request` 时不会收到增量，Promise 仍以完整原始 SSE 文本作为 body resolve。
   * 流式期限为 `timeoutMs ?? 120000`（夹在 1000..300000），不使用非流式的 30s 默认值。
   */
  stream?: boolean;
  /** 流式块间空闲超时，毫秒，1000..60000；宿主默认 30000。 */
  idleTimeoutMs?: number;
  /** 流式总超时，毫秒，1000..300000；宿主默认 120000。 */
  timeoutMs?: number;
}
/** 宿主通过 http-stream 会话事件推送的 SSE 增量。 */
export interface HttpStreamEvent {
  requestId: string;
  events: string[]; // 每个元素是一个 SSE 事件的 data 内容，不含 "data: " 前缀。
}
export interface HttpResponse {
  status: number;
  headers: Record<string, string>;
  body: string | JsonValue;
}
export interface HttpScope {
  origin: string;
  originSetting?: string;
  paths: string[];
}
export interface HttpAuthStatus {
  scopes: HttpScope[];
  authorized: boolean;
  error: string | null;
}
export interface ProcessRef {
  pid: number;
  startedAt: string;
}
export interface ProcessEntry extends ProcessRef {
  name: string;
  executableName?: string;
  memoryBytes?: number | null; // 工作集字节数；无法读取时为 null。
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

export type PluginProjectKind = "ui" | "script" | "mixed";
export type PluginProjectLanguage = "ts" | "js";
export type PluginProjectFramework = "vue" | "react" | "preact" | "svelte" | "solid" | "vanilla";

export interface PluginProjectOptions {
  /** 保存位置（父目录）：工程创建在 `<parent>/<id>`，父目录无需为空。 */
  parent: string;
  id: string;
  name: string;
  description?: string;
  kind: PluginProjectKind;
  language: PluginProjectLanguage;
  /** script 类型没有界面框架，固定为 base。 */
  framework: PluginProjectFramework | "base";
  /** 内置图标预设键；与 iconToken 同时提供时优先使用图片。 */
  icon?: string;
  /** 用户选择的图片文件令牌。 */
  iconToken?: string;
}

export interface PluginProjectPatch {
  id?: string;
  name?: string;
  description?: string | null;
  version?: string;
  icon?: string;
  iconToken?: string;
}

export interface PluginProjectInfo {
  root: string;
  id: string;
  name: string;
  description: string | null;
  version: string;
  iconUrl: string;
  kind: PluginProjectKind;
  language: PluginProjectLanguage;
  framework: string | null;
  /** dist 构建产物是否就绪。 */
  built: boolean;
  /** 当前开发注册信息；未预览时为空。 */
  development: { origin: string | null } | null;
}

/** `process.exec` 在已授权项目目录内执行一条 shell 命令的结果。 */
export interface ProcessExecResult {
  stdout: string;
  stderr: string;
  code: number;
  durationMs: number;
  /** 输出超过宿主上限，已截断。 */
  truncated: boolean;
  /** 相对项目根目录的执行目录；根目录为空字符串。 */
  cwd: string;
  root: string;
}

export interface ManifestDiagnostic {
  path: string;
  message: string;
  severity: "error" | "warning";
}

export interface PluginPackageResult {
  path: string;
  name: string;
}

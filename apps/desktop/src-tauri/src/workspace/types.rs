use crate::error::HostError;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// 剪贴板文本/图片/文件的单条/单文件同步上限（严格 1 MiB）。
pub const MAX_CLIPBOARD_BLOB_BYTES: usize = 1024 * 1024;
/// 插件安装包上限（128 MiB）。
pub const MAX_PLUGIN_PACKAGE_BYTES: usize = 128 * 1024 * 1024;
/// 插件文本数据（如 Markdown 笔记）的最大原文长度（8 MiB，与本地插件私有文件区上限一致）。
pub const MAX_SYNC_TEXT_BYTES: usize = 8 * 1024 * 1024;
/// 插件文本超过此阈值（64 KiB）时自动 gzip 压缩后再同步。
pub const GZIP_COMPRESS_THRESHOLD: usize = 64 * 1024;

pub const GLOBAL_SCOPE: &str = "global";

pub fn device_scope(device_id: &str) -> String {
    format!("device:{device_id}")
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Area {
    Preferences,
    Installations,
    Options,
    Entries,
    Clipboard,
}

impl Area {
    pub const DEFAULT_SCOPES: [Self; 4] = [
        Self::Preferences,
        Self::Installations,
        Self::Options,
        Self::Entries,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Preferences => "preferences",
            Self::Installations => "installations",
            Self::Options => "options",
            Self::Entries => "entries",
            Self::Clipboard => "clipboard",
        }
    }

    pub fn from_str(s: &str) -> Option<Self> {
        match s {
            "preferences" => Some(Self::Preferences),
            "installations" => Some(Self::Installations),
            "options" => Some(Self::Options),
            "entries" => Some(Self::Entries),
            "clipboard" => Some(Self::Clipboard),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthUser {
    pub id: String,
    pub login: String,
    pub email: Option<String>,
    pub avatar_url: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthSession {
    pub access_token: String,
    pub refresh_token: String,
    pub expires_at: u64,
    pub user: AuthUser,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountSummary {
    pub id: String,
    pub email: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceDecision {
    pub area: Area,
    pub key: Vec<String>,
    #[serde(default)]
    pub scope: Option<String>,
    pub revision: i64,
    pub device_stamp: String,
    pub choice: String, // "device" | "cloud"
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceIssue {
    pub scope: String,
    pub area: Area,
    pub key: Vec<String>,
    pub revision: i64,
    pub device_stamp: String,
    pub kind: String,
    pub device_summary: String,
    pub cloud_summary: String,
    pub has_package: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceStatus {
    pub configured: bool,
    pub account: Option<AccountSummary>,
    pub enabled: bool,
    pub auto: bool,
    pub clipboard_files: bool,
    pub scopes: Vec<Area>,
    pub running: bool,
    pub last_sync_at: Option<i64>,
    pub issues: Vec<WorkspaceIssue>,
    pub issue_count: usize,
    pub pending: bool,
    pub pending_areas: Vec<Area>,
    pub error: Option<HostError>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceOverview {
    pub id: String,
    pub name: String,
    pub platform: String,
    pub version: String,
    pub current: bool,
    pub last_seen_at: i64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageOverview {
    pub payload_bytes: u64,
    pub image_bytes: u64,
    pub file_bytes: u64,
    pub attachment_quota: u64,
    pub package_bytes: u64,
    pub record_count: u64,
    pub clipboard_items: u64,
    pub device_record_count: u64,
    pub image_limit: Option<u64>,
    pub package_limit: Option<u64>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceOverview {
    pub devices: Vec<DeviceOverview>,
    pub usage: UsageOverview,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceChange {
    pub enabled: Option<bool>,
    pub auto: Option<bool>,
    pub clipboard_files: Option<bool>,
    pub scope: Option<ScopeChange>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScopeChange {
    pub area: Area,
    pub enabled: bool,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "method", rename_all = "lowercase")]
pub enum WorkspaceLogin {
    Github { attempt: String },
}

fn default_scope() -> String {
    GLOBAL_SCOPE.to_string()
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncRecord {
    #[serde(default = "default_scope")]
    pub scope: String,
    pub area: Area,
    pub key: String,
    pub seq: i64,
    pub deleted: bool,
    pub value: Option<Value>,
    #[serde(default)]
    pub client_updated_at: i64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PullResponse {
    pub seq: i64,
    #[serde(default)]
    pub min_seq: i64,
    #[serde(default)]
    pub full_resync_required: bool,
    pub records: Vec<SyncRecord>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncChangePayload {
    pub scope: String,
    pub area: Area,
    pub key: String,
    pub base_seq: i64,
    pub deleted: bool,
    pub value: Option<Value>,
    pub client_updated_at: i64,
    pub mode: &'static str, // "lww" | "optimistic"
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppliedEntry {
    #[serde(default = "default_scope")]
    pub scope: String,
    pub area: Area,
    pub key: String,
    pub seq: i64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncConflictPayload {
    #[serde(default = "default_scope")]
    pub scope: String,
    pub area: Area,
    pub key: String,
    pub remote_seq: i64,
    pub remote_deleted: bool,
    pub remote_value: Option<Value>,
    #[serde(default)]
    pub remote_updated_at: i64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PushResponse {
    pub seq: i64,
    #[serde(default)]
    pub applied: Vec<AppliedEntry>,
    #[serde(default)]
    pub conflicts: Vec<SyncConflictPayload>,
    #[serde(default)]
    pub superseded: Vec<SyncConflictPayload>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerDeviceInfo {
    pub id: String,
    pub name: String,
    pub platform: String,
    pub version: String,
    pub last_seen_at: i64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerUsageInfo {
    #[serde(default)]
    pub payload_bytes: u64,
    #[serde(default)]
    pub image_bytes: u64,
    #[serde(default)]
    pub file_bytes: u64,
    #[serde(default = "default_attachment_quota")]
    pub attachment_quota: u64,
    #[serde(default)]
    pub package_bytes: u64,
    #[serde(default)]
    pub record_count: u64,
    #[serde(default)]
    pub clipboard_items: u64,
    #[serde(default)]
    pub device_record_count: u64,
    #[serde(default)]
    pub image_limit: Option<u64>,
    #[serde(default)]
    pub package_limit: Option<u64>,
}

fn default_attachment_quota() -> u64 {
    1073741824
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerOverview {
    pub devices: Vec<ServerDeviceInfo>,
    pub usage: ServerUsageInfo,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AdoptDeviceResult {
    pub ok: bool,
    pub seq: i64,
    pub copied_count: u64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MissingHashesResponse {
    pub missing: Vec<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RegisterPackageResponse {
    pub ok: bool,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuotaEvictionResponse {
    pub ok: bool,
    #[serde(default)]
    pub evicted_keys: Vec<String>,
    #[serde(default)]
    pub evicted_blobs: Vec<String>,
    #[serde(default)]
    pub freed_bytes: u64,
}

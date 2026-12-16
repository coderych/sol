use crate::error::HostError;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// 插件数据、剪贴板历史、剪贴板文件的单条/单文件同步上限（严格 1 MiB）。
pub const MAX_SYNC_DATA_BYTES: usize = 1024 * 1024;
/// 插件安装包上限（128 MiB）。
pub const MAX_PLUGIN_PACKAGE_BYTES: usize = 128 * 1024 * 1024;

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
    pub revision: i64,
    pub device_stamp: String,
    pub choice: String, // "device" | "cloud"
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceIssue {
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
    pub clipboard_items: u64,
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

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncRecord {
    pub area: Area,
    pub key: String,
    pub seq: i64,
    pub deleted: bool,
    pub value: Option<Value>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SyncPolicy {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub auto: bool,
    #[serde(default)]
    pub clipboard_files: bool,
    #[serde(default)]
    pub scopes: Vec<Area>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PullResponse {
    pub seq: i64,
    pub records: Vec<SyncRecord>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncChangePayload {
    pub area: Area,
    pub key: String,
    pub base_seq: i64,
    pub deleted: bool,
    pub value: Option<Value>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppliedEntry {
    pub area: Area,
    pub key: String,
    pub seq: i64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncConflictPayload {
    pub area: Area,
    pub key: String,
    pub remote_seq: i64,
    pub remote_deleted: bool,
    pub remote_value: Option<Value>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PushResponse {
    pub seq: i64,
    pub applied: Vec<AppliedEntry>,
    pub conflicts: Vec<SyncConflictPayload>,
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
    pub payload_bytes: u64,
    pub image_bytes: u64,
    pub file_bytes: u64,
    pub attachment_quota: u64,
    pub package_bytes: u64,
    pub clipboard_items: u64,
    pub image_limit: Option<u64>,
    pub package_limit: Option<u64>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerOverview {
    pub devices: Vec<ServerDeviceInfo>,
    #[serde(default)]
    pub policy: Option<SyncPolicy>,
    pub usage: ServerUsageInfo,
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
    pub deduplicated: bool,
    pub byte_size: u64,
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

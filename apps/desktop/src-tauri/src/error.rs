use std::fmt;

use serde::Serialize;
use serde_json::Value;

pub const SETTINGS_CONFLICT: &str = "settings_conflict";
pub const SETTINGS_INVALID: &str = "settings_invalid";
pub const SETTINGS_IO: &str = "settings_io";
pub const HOTKEY_CONFLICT: &str = "hotkey_conflict";
pub const AUTOSTART_FAILED: &str = "autostart_failed";
pub const APP_NOT_FOUND: &str = "app_not_found";
pub const APP_LAUNCH_FAILED: &str = "app_launch_failed";
pub const WINDOW_FAILED: &str = "window_failed";
pub const DIAGNOSTICS_FAILED: &str = "diagnostics_failed";
pub const EDITOR_NOT_FOUND: &str = "EDITOR_NOT_FOUND";

/// 返回给前端的宿主错误；code 用于分支，detail 只放诊断信息。
/// data 是随错误返回给插件的可展示结构化数据（如编辑器安装指引），
/// 由 bridge 序列化为 `SolError.details`，不用于宿主内部诊断。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostError {
    pub code: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

impl HostError {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            detail: None,
            data: None,
        }
    }

    pub fn with_detail(
        code: impl Into<String>,
        message: impl Into<String>,
        detail: impl fmt::Display,
    ) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            detail: Some(detail.to_string()),
            data: None,
        }
    }

    pub fn io(
        code: impl Into<String>,
        message: impl Into<String>,
        error: impl fmt::Display,
    ) -> Self {
        Self::with_detail(code, message, error)
    }

    /// 附带可展示的结构化数据；插件通过 `SolError.details` 读取。
    pub fn with_data(code: impl Into<String>, message: impl Into<String>, data: Value) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            detail: None,
            data: Some(data),
        }
    }
}

impl fmt::Display for HostError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for HostError {}

pub type HostResult<T> = Result<T, HostError>;

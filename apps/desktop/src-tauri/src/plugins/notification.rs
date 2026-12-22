use super::{bridge, sessions::Session};
use crate::{
    error::{HostError, HostResult},
    state::AppState,
};
use serde::Deserialize;
use serde_json::Value;
use std::{
    collections::{HashMap, VecDeque},
    time::{Duration, Instant},
};
use tauri::{AppHandle, Manager};
#[cfg(all(not(target_os = "macos"), not(windows)))]
use tauri_plugin_notification::NotificationExt;

#[cfg(target_os = "macos")]
#[path = "notification/macos.rs"]
mod macos;

/// 系统通知统一入口：macOS 在主线程调用原生 AppKit 接口，
/// Windows 在开发构建下使用默认应用标识，其余平台继续使用 tauri-plugin-notification。
pub(crate) fn show_system(app: &AppHandle, title: &str, body: &str) -> HostResult<()> {
    #[cfg(target_os = "macos")]
    {
        macos::show(app, title.to_owned(), body.to_owned())
    }
    #[cfg(windows)]
    {
        let mut notification = notify_rust::Notification::new();
        notification.summary(title).body(body);
        let in_target = std::env::current_exe().ok().is_some_and(|path| {
            let mut parts = path.components().rev();
            let _exe = parts.next();
            let profile = parts
                .next()
                .map(|part| part.as_os_str().to_string_lossy().into_owned());
            let target = parts
                .next()
                .map(|part| part.as_os_str().to_string_lossy().into_owned());
            target
                .as_deref()
                .is_some_and(|name| name.eq_ignore_ascii_case("target"))
                && profile.as_deref().is_some_and(|name| {
                    ["debug", "release", "e2e"]
                        .iter()
                        .any(|candidate| name.eq_ignore_ascii_case(candidate))
                })
        });
        if !in_target {
            notification.app_id(&app.config().identifier);
        }
        notification
            .show()
            .map_err(|_| HostError::new("IO_ERROR", "系统通知发送失败"))?;
        Ok(())
    }
    #[cfg(all(not(target_os = "macos"), not(windows)))]
    {
        app.notification()
            .builder()
            .title(title)
            .body(body)
            .show()
            .map_err(|_| HostError::new("IO_ERROR", "系统通知发送失败"))
    }
}

/// 启动后安装原生通知委托；仅 macOS 需要提前设置。
pub(crate) fn prepare(app: &AppHandle) {
    #[cfg(target_os = "macos")]
    macos::prepare(app);
    #[cfg(not(target_os = "macos"))]
    let _ = app;
}

#[derive(Default)]
pub struct Quota {
    plugins: HashMap<String, VecDeque<Instant>>,
    total: VecDeque<Instant>,
}
impl Quota {
    pub(crate) fn reserve(&mut self, plugin: &str, now: Instant) -> HostResult<()> {
        let prune = |queue: &mut VecDeque<Instant>| {
            while queue
                .front()
                .is_some_and(|time| now.duration_since(*time) >= Duration::from_secs(60))
            {
                queue.pop_front();
            }
        };
        prune(&mut self.total);
        self.plugins.retain(|_, queue| {
            prune(queue);
            !queue.is_empty()
        });
        let queue = self.plugins.entry(plugin.into()).or_default();
        if queue.len() >= 10 || self.total.len() >= 30 {
            return Err(HostError::new(
                "QUOTA_EXCEEDED",
                "系统通知过于频繁，请一分钟后重试",
            ));
        }
        queue.push_back(now);
        self.total.push_back(now);
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Notification {
    title: String,
    body: String,
}
impl Notification {
    fn check(value: &Value) -> HostResult<Self> {
        let notification: Self = serde_json::from_value(value.clone()).map_err(|_| invalid())?;
        if notification.title.trim().is_empty()
            || notification.title.chars().count() > 80
            || notification.body.chars().count() > 1024
            || notification.title.contains('\0')
            || notification.body.contains('\0')
        {
            return Err(invalid());
        }
        Ok(notification)
    }
}
fn invalid() -> HostError {
    HostError::new(
        "INVALID_ARGUMENT",
        "通知标题须为 1–80 字符，正文最多 1024 字符，且不得含 NUL 或额外字段",
    )
}
pub fn execute(app: &AppHandle, session: &Session, request: &bridge::Request) -> HostResult<Value> {
    let notification = Notification::check(&request.params["notification"])?;
    let state = app.state::<AppState>();
    let _mutation = state
        .plugins
        .mutation
        .try_lock()
        .map_err(|_| HostError::new("CONFLICT", "正在更改插件，请稍后发送通知"))?;
    bridge::ensure_active(app, &session.id, request)?;
    state
        .plugins
        .notifications
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .reserve(&session.plugin_id, Instant::now())?;
    show_system(app, &notification.title, &notification.body)?;
    Ok(Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn notification_limits_are_shared_across_sessions_and_expire_after_a_minute() {
        let mut quota = Quota::default();
        let now = Instant::now();
        for plugin in ["one", "two", "three"] {
            for _ in 0..10 {
                quota.reserve(plugin, now).unwrap();
            }
            assert_eq!(
                quota.reserve(plugin, now).unwrap_err().code,
                "QUOTA_EXCEEDED"
            );
        }
        assert!(quota.reserve("four", now).is_err());
        quota.reserve("one", now + Duration::from_secs(60)).unwrap();
        assert_eq!(quota.total.len(), 1);
        assert_eq!(quota.plugins.len(), 1);
    }
    #[test]
    fn invalid_or_oversized_notifications_are_rejected_without_echoing_content() {
        for value in [
            serde_json::json!({"title":" ","body":"private"}),
            serde_json::json!({"title":"x","body":"private","secret":"private"}),
            serde_json::json!({"title":"x","body":"x".repeat(1025)}),
            serde_json::json!({"title":"x","body":"\0"}),
        ] {
            let error = Notification::check(&value).err().unwrap();
            assert_eq!(error.code, "INVALID_ARGUMENT");
            assert!(!error.message.contains("private"));
        }
        Notification::check(&serde_json::json!({"title":"测试通知","body":""})).unwrap();
    }
}

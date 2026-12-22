use super::sessions::{self, Session};
use crate::state::AppState;
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Listener, Manager};

#[derive(Clone, Debug, Default)]
pub struct Idle {
    since: Option<Instant>,
    visible: Option<bool>,
    pub disposing: bool,
}

impl Idle {
    pub fn reset(&mut self) {
        self.since = None;
    }

    fn expired(&mut self, now: Instant, visible: bool, busy: bool, policy: IdlePolicy) -> bool {
        if visible || busy {
            self.reset();
            return false;
        }
        let since = *self.since.get_or_insert(now);
        match policy {
            IdlePolicy::Never => false,
            IdlePolicy::Immediate => true,
            IdlePolicy::Minutes(minutes) => {
                now.duration_since(since) >= Duration::from_secs(minutes as u64 * 60)
            }
        }
    }
}

fn ordinary(session: &Session) -> bool {
    matches!(
        session.presentation.as_str(),
        "embedded" | "detached" | "overlay"
    )
}

pub(super) fn counts_as_visible(session: &Session, window_visible: bool) -> bool {
    session.minimized || (session.visible && window_visible)
}

/// 只有 script 会话需要等待 terminal 提交；UI 会话的空闲只受对话框阻塞影响。
fn waiting_on_script(has_webview: bool, terminal: Option<&Value>) -> bool {
    !has_webview && terminal.is_none()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum IdlePolicy {
    Never,
    Immediate,
    Minutes(i64),
}

fn minutes_policy(minutes: i64) -> IdlePolicy {
    if minutes <= 0 {
        IdlePolicy::Never
    } else {
        IdlePolicy::Minutes(minutes)
    }
}

fn idle_policy(preference: &Value, global: i64) -> IdlePolicy {
    match preference.as_str() {
        Some("immediate") => IdlePolicy::Immediate,
        Some(_) => minutes_policy(global),
        None => preference
            .as_i64()
            .map_or_else(|| minutes_policy(global), minutes_policy),
    }
}

pub fn start(app: &AppHandle) {
    let notify = std::sync::Arc::new(tokio::sync::Notify::new());
    for event in ["window:hidden", "settings:changed"] {
        let notify = notify.clone();
        app.listen(event, move |_| notify.notify_one());
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(1));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! { _ = interval.tick() => {}, _ = notify.notified() => {} }
            collect(&app).await;
        }
    });
}

async fn collect(app: &AppHandle) {
    let state = app.state::<AppState>();
    let settings = state
        .settings
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .value
        .clone();
    let entries: Vec<_> = state
        .plugins
        .sessions
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .entries
        .values()
        .filter(|session| {
            ordinary(session)
                && !session.idle.disposing
                && ((!session.precreated && session.shown)
                    || (session.precreated && session.presentation == "overlay"))
        })
        .cloned()
        .collect();
    if entries.is_empty() {
        return;
    }
    let mut detaching = Vec::new();
    let mut expiring = Vec::new();
    let mut visibility = Vec::new();
    for session in entries {
        let preference = settings
            .plugin_preferences
            .get(&session.plugin_id)
            .cloned()
            .unwrap_or_default();
        let policy = idle_policy(
            &preference.session_idle_minutes,
            settings.plugin_session_idle_minutes,
        );
        // 原生窗口查询不持有设置或会话锁，避免阻塞消息泵。
        // 最小化仍视为用户保留的窗口，不计入空闲。
        let window_visible = app.get_window(&session.window).is_none_or(|window| {
            window.is_visible().unwrap_or(true) || window.is_minimized().unwrap_or(false)
        });
        let visible = counts_as_visible(&session, window_visible);
        let dialog_open = state
            .plugins
            .sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .dialogs
            .get(&session.window)
            .is_some_and(|count| *count > 0);
        if visible
            && !dialog_open
            && preference.auto_detach
            && session.presentation == "embedded"
            && super::command(app, session.command_id.as_deref().unwrap_or_default())
                .is_ok_and(|(_, command)| command.command.detachable == Some(true))
        {
            detaching.push(session);
            continue;
        }
        let has_pending_calls = state
            .plugins
            .calls
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_active(&session.id);
        let changed = {
            let mut sessions = state
                .plugins
                .sessions
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let blocked = sessions
                .dialogs
                .get(&session.window)
                .is_some_and(|count| *count > 0);
            let Some(current) = sessions.entries.get_mut(&session.id) else {
                continue;
            };
            if current.window != session.window
                || current.context != session.context
                || current.visible != session.visible
            {
                continue;
            }
            let changed = current.idle.visible != Some(visible);
            current.idle.visible = Some(visible);
            let busy = blocked
                || has_pending_calls
                || waiting_on_script(current.webview.is_some(), current.terminal.as_ref());
            let expire = if current.precreated {
                // 启动预热的 overlay 若未手动开启 launch_at_startup，在达到空闲分钟数后自动回收释放内存。
                if preference.launch_at_startup {
                    false
                } else if matches!(policy, IdlePolicy::Minutes(_)) {
                    current.idle.expired(Instant::now(), visible, busy, policy)
                } else {
                    false
                }
            } else {
                current.idle.expired(Instant::now(), visible, busy, policy)
            };
            if expire {
                expiring.push(current.clone());
            }
            changed
        };
        if changed {
            visibility.push((session, visible));
        }
    }
    for (session, visible) in visibility {
        sessions::event(app, &session, "visibility", &json!(visible));
    }
    if detaching.is_empty() && expiring.is_empty() {
        return;
    }
    let _mutation = state.plugins.mutation.lock().await;
    for session in detaching {
        let still_active = state
            .plugins
            .sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entries
            .get(&session.id)
            .is_some_and(|current| {
                current.window == session.window
                    && current.context == session.context
                    && current.visible == session.visible
                    && !current.idle.disposing
            });
        if !still_active {
            continue;
        }
        if let Err(error) = sessions::detach(app, &session) {
            log::warn!("自动分离失败：{}", error.code);
        }
    }
    let expired = {
        let mut sessions = state
            .plugins
            .sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mut expired = Vec::new();
        for candidate in expiring {
            let Some(current) = sessions.entries.get_mut(&candidate.id) else {
                continue;
            };
            if current.window != candidate.window
                || current.context != candidate.context
                || current.visible != candidate.visible
                || current.idle.disposing
                || current.idle.since != candidate.idle.since
            {
                continue;
            }
            current.idle.disposing = true;
            expired.push(current.clone());
        }
        expired
    };
    drop(_mutation);
    for session in &expired {
        sessions::event(app, session, "leave", &json!("closed"));
        sessions::event(app, session, "dispose", &Value::Null);
    }
    if !expired.is_empty() {
        tokio::time::sleep(Duration::from_millis(200)).await;
        for session in expired {
            sessions::remove(app, &session.id, "closed");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visible_or_busy_time_is_not_idle_and_each_return_resets_the_clock() {
        let now = Instant::now();
        let mut idle = Idle::default();
        assert!(!idle.expired(now, false, false, IdlePolicy::Minutes(1)));
        assert!(!idle.expired(
            now + Duration::from_secs(60),
            true,
            false,
            IdlePolicy::Minutes(1)
        ));
        assert!(!idle.expired(
            now + Duration::from_secs(61),
            false,
            false,
            IdlePolicy::Minutes(1)
        ));
        assert!(!idle.expired(
            now + Duration::from_secs(121),
            false,
            true,
            IdlePolicy::Minutes(1)
        ));
        assert!(!idle.expired(
            now + Duration::from_secs(122),
            false,
            false,
            IdlePolicy::Minutes(1)
        ));
        assert!(!idle.expired(
            now + Duration::from_secs(181),
            false,
            false,
            IdlePolicy::Minutes(1)
        ));
        assert!(idle.expired(
            now + Duration::from_secs(182),
            false,
            false,
            IdlePolicy::Minutes(1)
        ));
    }

    #[test]
    fn idle_policy_handles_inherit_immediate_never_and_minutes() {
        assert!(matches!(
            idle_policy(&json!("inherit"), 10),
            IdlePolicy::Minutes(10)
        ));
        assert!(matches!(
            idle_policy(&json!("inherit"), 0),
            IdlePolicy::Never
        ));
        assert!(matches!(
            idle_policy(&json!("immediate"), 10),
            IdlePolicy::Immediate
        ));
        assert!(matches!(idle_policy(&json!(0), 10), IdlePolicy::Never));
        assert!(matches!(idle_policy(&json!(5), 10), IdlePolicy::Minutes(5)));
    }

    #[test]
    fn ui_sessions_are_not_busy_while_scripts_wait_for_completion() {
        assert!(!waiting_on_script(true, None));
        assert!(waiting_on_script(false, None));
        assert!(!waiting_on_script(false, Some(&json!({}))));
    }

    #[test]
    fn polling_does_not_extend_idle_and_changed_limits_apply_to_existing_time() {
        let now = Instant::now();
        let mut idle = Idle::default();
        for second in 0..=70 {
            assert!(!idle.expired(
                now + Duration::from_secs(second),
                false,
                false,
                IdlePolicy::Never
            ));
        }
        assert!(!idle.expired(
            now + Duration::from_secs(71),
            false,
            false,
            IdlePolicy::Minutes(2)
        ));
        assert!(idle.expired(
            now + Duration::from_secs(72),
            false,
            false,
            IdlePolicy::Minutes(1)
        ));
        idle.reset();
        assert!(!idle.expired(
            now + Duration::from_secs(73),
            false,
            false,
            IdlePolicy::Minutes(1)
        ));
    }
}

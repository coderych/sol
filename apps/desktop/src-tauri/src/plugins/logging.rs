use super::{bridge, sessions::Session};
use crate::{
    error::{HostError, HostResult},
    state::AppState,
};
use regex::Regex;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    sync::LazyLock,
    time::{Duration, Instant},
};
use tauri::{AppHandle, Manager};

const REDACTED: &str = "[REDACTED]";
const MAX_BYTES: usize = 4096;
const WINDOW: Duration = Duration::from_secs(60);
static PRIVATE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?i)(?:["']?\b(?:authorization|proxy[-_]?authorization|cookie|set[-_]?cookie)\b["']?\s*[:=]\s*[^\r\n]+|["']?\b(?:api[-_]?key|access[-_]?token|refresh[-_]?token|token|credential|secret|password|passwd)\b["']?\s*[:=]\s*(?:"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|[^\r\n]+)|\b(?:bearer|basic)\s+[A-Za-z0-9+/_.=~-]+|\b(?:sk|ghp|gho|github_pat)[_-][A-Za-z0-9_-]{8,})"#,
    )
    .expect("constant plugin log redaction pattern")
});
static PRIVATE_PATH: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)(?:^|[\s"'(=:,;])(?:[a-z][a-z0-9+.-]*://|[a-z]:[\\/]|\\\\|/)[^\s"'<>]+"#)
        .expect("constant plugin log path pattern")
});

#[derive(Default)]
pub(super) struct Quota {
    entries: VecDeque<(Instant, String)>,
    dropped: u64,
    summarized: Option<Instant>,
}
impl Quota {
    fn reserve(&mut self, plugin: &str, now: Instant, fits: bool) -> (bool, Option<u64>) {
        while self
            .entries
            .front()
            .is_some_and(|(time, _)| now.duration_since(*time) >= WINDOW)
        {
            self.entries.pop_front();
        }
        let accepted = fits
            && self.entries.len() < 300
            && self.entries.iter().filter(|(_, id)| id == plugin).count() < 60;
        if accepted {
            self.entries.push_back((now, plugin.into()));
        } else {
            self.dropped = self.dropped.saturating_add(1);
        }
        let summary = if self.dropped > 0
            && self
                .summarized
                .is_none_or(|time| now.duration_since(time) >= WINDOW)
        {
            self.summarized = Some(now);
            Some(std::mem::take(&mut self.dropped))
        } else {
            None
        };
        (accepted, summary)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    level: String,
    message: String,
    fields: Option<serde_json::Map<String, Value>>,
}
fn invalid() -> HostError {
    HostError::new(
        "INVALID_ARGUMENT",
        "日志须包含有效等级、文本和可选 JSON 对象",
    )
}
fn text(value: &str, context: &Value) -> String {
    let input = &context["input"];
    if PRIVATE_PATH.is_match(value)
        || [
            &context["query"],
            &input["text"],
            &input["html"],
            &input["rtf"],
        ]
        .iter()
        .filter_map(|value| value.as_str())
        .any(|private| !private.is_empty() && value.contains(private))
    {
        return REDACTED.into();
    }
    PRIVATE.replace_all(value, REDACTED).into_owned()
}
fn fields(value: &mut Value, context: &Value) {
    match value {
        Value::String(string) => *string = text(string, context),
        Value::Array(items) => {
            for item in items {
                fields(item, context);
            }
        }
        Value::Object(items) => {
            for (key, mut value) in std::mem::take(items) {
                let normalized: String = key
                    .chars()
                    .filter(char::is_ascii_alphanumeric)
                    .flat_map(char::to_lowercase)
                    .collect();
                if normalized.ends_with("key")
                    || [
                        "secret",
                        "password",
                        "passwd",
                        "token",
                        "credential",
                        "authorization",
                        "cookie",
                        "clipboard",
                        "path",
                    ]
                    .iter()
                    .any(|private| normalized.contains(private))
                    || matches!(
                        normalized.as_str(),
                        "text" | "html" | "rtf" | "body" | "input" | "headers" | "args" | "query"
                    )
                {
                    value = json!(REDACTED);
                } else {
                    fields(&mut value, context);
                }
                items.insert(text(&key, context), value);
            }
        }
        _ => {}
    }
}
fn prepare(
    params: &Value,
    context: &Value,
    plugin: &str,
    session: &str,
) -> HostResult<Option<(log::Level, String)>> {
    if serde_json::to_vec(params).map_err(|_| invalid())?.len() > MAX_BYTES {
        return Ok(None);
    }
    let entry: Entry = serde_json::from_value(params.clone()).map_err(|_| invalid())?;
    let level = match entry.level.as_str() {
        "debug" => log::Level::Debug,
        "info" => log::Level::Info,
        "warn" => log::Level::Warn,
        "error" => log::Level::Error,
        _ => return Err(invalid()),
    };
    let mut metadata = json!(entry.fields);
    fields(&mut metadata, context);
    let output = json!({
        "pluginId": plugin,
        "sessionId": session,
        "message": text(&entry.message, context),
        "fields": metadata,
    })
    .to_string();
    Ok((output.len() <= MAX_BYTES).then_some((level, output)))
}
pub(super) fn write(
    app: &AppHandle,
    session: &Session,
    request: &bridge::Request,
) -> HostResult<Value> {
    let entry = prepare(
        &request.params,
        &session.context,
        &session.plugin_id,
        &session.id,
    )?;
    bridge::ensure_active(app, &session.id, request)?;
    if entry
        .as_ref()
        .is_some_and(|(level, _)| !log::log_enabled!(target: "sol::plugin", *level))
    {
        return Ok(Value::Null);
    }
    let (accepted, summary) = app
        .state::<AppState>()
        .plugins
        .logs
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .reserve(&session.plugin_id, Instant::now(), entry.is_some());
    if let Some(count) = summary {
        log::warn!(target: "sol::plugin", "插件日志超出容量或频率限制，已丢弃 {count} 条；后续丢弃按分钟汇总");
    }
    if accepted && let Some((level, output)) = entry {
        log::log!(target: "sol::plugin", level, "{output}");
    }
    Ok(Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_levels_and_sources_are_preserved_and_newlines_cannot_forge_entries() {
        for (name, level) in [
            ("debug", log::Level::Debug),
            ("info", log::Level::Info),
            ("warn", log::Level::Warn),
            ("error", log::Level::Error),
        ] {
            let (actual, output) = prepare(
                &json!({"level":name,"message":"first\nforged","fields":{"count":2}}),
                &Value::Null,
                "plugin",
                "session",
            )
            .unwrap()
            .unwrap();
            assert_eq!(actual, level);
            assert!(!output.contains('\n'));
            let value: Value = serde_json::from_str(&output).unwrap();
            assert_eq!(value["pluginId"], "plugin");
            assert_eq!(value["sessionId"], "session");
            assert_eq!(value["message"], "first\nforged");
            assert_eq!(value["fields"]["count"], 2);
        }
    }

    #[test]
    fn nested_credentials_clipboard_input_and_machine_paths_are_redacted() {
        let (_, output) = prepare(
            &json!({
                "level":"info",
                "message":"Authorization: Bearer private-credential",
                "fields":{
                    "nested":[{"API_key":"private-key","clipboardText":"private-input","filePath":"private-path"}],
                    "windows":"C:\\Users\\private\\file.txt",
                    "unix":"/home/private/file.txt",
                    "url":"https://user:private@example.test/file",
                    "files":{"/home/private/file.txt":1},
                    "known":"prefix private-input suffix",
                    "event":"completed",
                    "count":3
                }
            }),
            &json!({"input":{"text":"private-input"}}),
            "plugin",
            "session",
        )
        .unwrap()
        .unwrap();
        assert!(!output.contains("private"));
        let value: Value = serde_json::from_str(&output).unwrap();
        assert_eq!(value["message"], REDACTED);
        assert_eq!(value["fields"]["known"], REDACTED);
        assert_eq!(value["fields"]["event"], "completed");
        assert_eq!(value["fields"]["count"], 3);
        for private in [
            "Bearer private-credential",
            "apiKey=private-key",
            "password: private-password",
            "sk-privatecredential",
            "\\\\server\\private\\file",
            "file:///private/file",
        ] {
            assert_eq!(text(private, &Value::Null), REDACTED);
        }
    }

    #[test]
    fn quoted_credentials_cookie_headers_and_paths_with_spaces_do_not_leak_suffixes() {
        for message in [
            r#"password="left,private-right"; status=ok"#,
            r#"token='left;private-right'; status=ok"#,
            r#"{"password":"left,\"private-right","event":"ok"}"#,
            "Cookie: first=left; session=private-right",
            "Bearer left~private-right",
            r#"opened "C:\Users\owner private-user\file.txt""#,
            "opened /home/owner private-user/file.txt",
        ] {
            let (_, output) = prepare(
                &json!({"level":"info","message":message}),
                &Value::Null,
                "plugin",
                "session",
            )
            .unwrap()
            .unwrap();
            assert!(!output.contains("private"), "{output}");
        }
        assert_eq!(text("completed 1/2", &Value::Null), "completed 1/2");
    }

    #[test]
    fn invalid_payloads_do_not_echo_data_and_oversized_entries_are_dropped() {
        for params in [
            json!({"level":"trace","message":"private"}),
            json!({"level":"info","message":2}),
            json!({"level":"info","message":"private","fields":[]}),
            json!({"level":"info","message":"private","pluginId":"forged"}),
        ] {
            let error = prepare(&params, &Value::Null, "plugin", "session").unwrap_err();
            assert_eq!(error.code, "INVALID_ARGUMENT");
            assert!(!error.message.contains("private"));
        }
        assert!(
            prepare(
                &json!({"level":"info","message":"测".repeat(MAX_BYTES)}),
                &Value::Null,
                "plugin",
                "session",
            )
            .unwrap()
            .is_none()
        );
        assert!(
            prepare(
                &json!({"level":"info","message":"x".repeat(MAX_BYTES - 50)}),
                &Value::Null,
                &"p".repeat(128),
                "session",
            )
            .unwrap()
            .is_none()
        );
    }

    #[test]
    fn quotas_span_sessions_and_plugins_with_bounded_suppression_summaries() {
        let mut quota = Quota::default();
        let now = Instant::now();
        for _ in 0..60 {
            assert_eq!(quota.reserve("one", now, true), (true, None));
        }
        assert_eq!(quota.reserve("one", now, true), (false, Some(1)));
        assert_eq!(quota.reserve("one", now, true), (false, None));
        for plugin in ["two", "three", "four", "five"] {
            for _ in 0..60 {
                assert_eq!(quota.reserve(plugin, now, true), (true, None));
            }
        }
        assert_eq!(quota.reserve("six", now, true), (false, None));
        assert_eq!(quota.entries.len(), 300);
        assert_eq!(
            quota.reserve("one", now + WINDOW - Duration::from_millis(1), true),
            (false, None)
        );
        assert_eq!(quota.reserve("one", now + WINDOW, true), (true, Some(3)));
        assert_eq!(quota.entries.len(), 1);
        assert_eq!(quota.reserve("one", now + WINDOW, false), (false, None));
        assert_eq!(quota.entries.len(), 1);
    }
}

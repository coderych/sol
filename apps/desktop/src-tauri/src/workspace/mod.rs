mod checkpoint;
mod clipboard;
mod github;
mod local;
mod remote;
mod replica;

use crate::{
    error::{HostError, HostResult},
    plugins::secrets,
    state::AppState,
};
use checkpoint::{Checkpoint, Home};
use remote::{Cloud, Member, Session};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    time::Duration,
};
use tauri::{AppHandle, Emitter, Manager, Webview};
use tokio::sync::oneshot;

pub type Key = Vec<String>;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Area {
    Preferences,
    Installations,
    Options,
    Entries,
    Clipboard,
}

impl Area {
    fn name(self) -> &'static str {
        match self {
            Self::Preferences => "preferences",
            Self::Installations => "installations",
            Self::Options => "options",
            Self::Entries => "entries",
            Self::Clipboard => "clipboard",
        }
    }

    fn valid_key(self, key: &Key) -> bool {
        if key.len() != if self == Self::Entries { 2 } else { 1 } {
            return false;
        }
        match self {
            Self::Preferences => local::preference(&key[0]).is_some(),
            Self::Clipboard => clipboard::id_valid(&key[0]),
            Self::Installations | Self::Options | Self::Entries => {
                let id = key[0].as_bytes();
                (1..=128).contains(&id.len())
                    && id[0].is_ascii_alphanumeric()
                    && id.iter().all(|c| {
                        c.is_ascii_lowercase()
                            || c.is_ascii_digit()
                            || matches!(c, b'.' | b'-' | b'_')
                    })
                    && (self != Self::Entries || key[1].len() <= 128 && !key[1].contains('\0'))
            }
        }
    }
}

#[derive(Deserialize)]
pub struct Row {
    key: Key,
    revision: i64,
    body: Option<Value>,
}

#[derive(Serialize)]
pub struct Edit {
    key: Key,
    expected: i64,
    body: Option<Value>,
}

#[derive(Default)]
pub struct Snapshot {
    values: BTreeMap<Key, Value>,
    files: BTreeMap<Key, PathBuf>,
    clip_sources: BTreeMap<Key, Vec<PathBuf>>,
    ignored: BTreeSet<Key>,
    unavailable: BTreeSet<Key>,
    removed: BTreeSet<Key>,
    plugins: BTreeSet<String>,
}

impl Snapshot {
    fn add(&mut self, key: Key, value: Value) {
        // PostgreSQL cannot store NUL within JSONB strings. Leave such values device-only.
        fn portable(value: &Value) -> bool {
            match value {
                Value::String(text) => !text.contains('\0'),
                Value::Array(values) => values.iter().all(portable),
                Value::Object(values) => values
                    .iter()
                    .all(|(key, value)| !key.contains('\0') && portable(value)),
                _ => true,
            }
        }
        if portable(&value) {
            self.values.insert(key, value);
        } else {
            self.ignored.insert(key);
        }
    }
}

fn invalid(_: impl std::fmt::Display) -> HostError {
    HostError::new("WORKSPACE_INVALID", "同步数据格式或大小不符合要求")
}

pub(crate) fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}
pub(crate) fn is_digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
fn seconds() -> u64 {
    crate::plugins::now() / 1000
}

#[derive(Default)]
pub struct State {
    runtime: tokio::sync::Mutex<Runtime>,
    sync_requested: tokio::sync::Notify,
}

#[derive(Default)]
struct Runtime {
    loaded: bool,
    github: Option<(uuid::Uuid, oneshot::Sender<()>)>,
    session: Option<Session>,
    notes: replica::Notes,
    last_sync_at: Option<u64>,
    device_report: Option<std::time::Instant>,
    error: Option<HostError>,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OverviewSection {
    Devices,
    Usage,
}

#[derive(Serialize, Deserialize)]
pub struct Overview {
    #[serde(skip_serializing_if = "Option::is_none")]
    devices: Option<Vec<Device>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    usage: Option<Usage>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Device {
    id: String,
    name: String,
    platform: String,
    version: String,
    last_seen_at: u64,
    current: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Usage {
    payload_bytes: u64,
    image_bytes: u64,
    file_bytes: u64,
    attachment_quota: u64,
    package_bytes: u64,
    clipboard_items: u64,
    image_limit: Option<u64>,
    package_limit: Option<u64>,
}

#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    configured: bool,
    account: Option<Member>,
    enabled: bool,
    auto: bool,
    clipboard_files: bool,
    scopes: BTreeSet<Area>,
    running: bool,
    last_sync_at: Option<u64>,
    issues: Vec<replica::Issue>,
    issue_count: usize,
    pending: bool,
    pending_areas: Vec<Area>,
    error: Option<HostError>,
}

fn checkpoint(cloud: &Cloud, session: &Session) -> HostResult<Checkpoint> {
    let root = crate::paths::root();
    std::fs::create_dir_all(&root)
        .map_err(|_| HostError::new("WORKSPACE_DISK", "无法创建本机同步目录"))?;
    Checkpoint::open(
        &root.join(checkpoint::FILE_NAME),
        &cloud.origin,
        &session.user.id,
    )
}

pub(crate) fn pause_after_restore(root: &Path) -> HostResult<()> {
    let path = root.join(checkpoint::FILE_NAME);
    if path
        .try_exists()
        .map_err(|_| HostError::new("WORKSPACE_DISK", "无法检查本机同步状态"))?
    {
        Checkpoint::reset_after_restore(&path)?;
    }
    Ok(())
}

fn credentials(cloud: &Cloud) -> String {
    let local = crate::paths::root();
    format!(
        "workspace/member/{}",
        digest(format!("{}\n{}", cloud.origin, local.display()).as_bytes())
    )
}

fn signed_out() -> HostError {
    HostError::new("WORKSPACE_SESSION", "请先登录同步账号")
}
fn missing_config() -> HostError {
    HostError::new("WORKSPACE_SETUP", "此版本未配置同步服务")
}

fn emit_status(app: &AppHandle, status: &Status) {
    for label in ["main", "settings"] {
        let _ = app.emit_to(label, "workspace:status", status);
    }
}

impl Runtime {
    fn load(&mut self, cloud: &Cloud) -> HostResult<()> {
        if !self.loaded {
            self.session = secrets::vault_read(&credentials(cloud))?
                .map(|value| serde_json::from_str(&value))
                .transpose()
                .map_err(invalid)?;
            self.loaded = true;
        }
        Ok(())
    }

    fn save_session(&mut self, cloud: &Cloud, session: Session) -> HostResult<()> {
        secrets::vault_write(
            &credentials(cloud),
            &serde_json::to_string(&session).map_err(invalid)?,
        )?;
        self.session = Some(session);
        Ok(())
    }

    async fn fresh_session(&mut self, cloud: &Cloud) -> HostResult<&Session> {
        let session = self.session.as_ref().ok_or_else(signed_out)?;
        if session.expires_at <= seconds() + 120 {
            let fresh = cloud.refresh(session).await?;
            self.save_session(cloud, fresh)?;
        }
        self.session.as_ref().ok_or_else(signed_out)
    }

    fn status(&self, home: Home, running: bool) -> Status {
        let Some(session) = &self.session else {
            return Status {
                configured: true,
                error: self.error.clone(),
                ..Default::default()
            };
        };
        Status {
            configured: true,
            account: Some(session.user.clone()),
            running,
            enabled: home.enabled,
            auto: home.auto,
            clipboard_files: home.clipboard_files,
            scopes: home.scopes,
            last_sync_at: self.last_sync_at,
            issues: self.notes.issues.clone(),
            issue_count: self.notes.counts.values().sum(),
            pending: !self.notes.pending.is_empty(),
            pending_areas: self.notes.pending.iter().copied().collect(),
            error: self.error.clone(),
        }
    }

    async fn exchange(
        &mut self,
        app: &AppHandle,
        cloud: &Cloud,
        decision: Option<replica::Decision>,
        scheduled: bool,
    ) -> HostResult<Status> {
        let db = checkpoint(cloud, self.session.as_ref().ok_or_else(signed_out)?)?;
        let home = db.home()?;
        if decision
            .as_ref()
            .is_some_and(|d| !home.scopes.contains(&d.area))
        {
            return Err(HostError::new("WORKSPACE_PAUSED", "此同步项已关闭"));
        }
        if home.scopes.is_empty() || (scheduled && !(home.enabled && home.auto)) {
            return Ok(self.status(home, false));
        }
        emit_status(app, &self.status(home.clone(), true));
        self.error = None;
        let result = async {
            self.fresh_session(cloud).await?;
            let session = self.session.as_ref().ok_or_else(signed_out)?;
            replica::exchange(
                app,
                cloud,
                session,
                &db,
                &home,
                decision.as_ref(),
                &mut self.notes,
            )
            .await
        }
        .await;
        if let Err(error) = &result {
            if error.code == "WORKSPACE_SESSION" {
                // A failed refresh is not the same as being offline.
                self.session = None;
                let _ = secrets::vault_remove(&credentials(cloud));
                self.notes = replica::Notes::default();
                self.last_sync_at = None;
            }
            self.error = Some(error.clone());
        } else {
            self.last_sync_at = Some(crate::plugins::now());
            if self
                .device_report
                .is_none_or(|last| last.elapsed() >= Duration::from_secs(600))
                && let Some(session) = self.session.clone()
                && let Ok(id) = db.device_id()
            {
                let cloud = cloud.clone();
                let version = app.package_info().version.to_string();
                self.device_report = Some(std::time::Instant::now());
                // Presence is not part of data sync; an unavailable dashboard must not fail the exchange.
                tauri::async_runtime::spawn(async move {
                    let _ = cloud.overview(&session, &id, &version, None).await;
                });
            }
        }
        let status = self.status(home, false);
        emit_status(app, &status);
        result.map(|()| status)
    }
}

pub fn start(app: &AppHandle) {
    let Some(cloud) = Cloud::configured() else {
        return;
    };
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        loop {
            {
                let mut runtime = state.workspace.runtime.lock().await;
                if runtime.load(&cloud).is_ok() && runtime.session.is_some() {
                    let _ = runtime.exchange(&app, &cloud, None, true).await;
                }
            }
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_secs(90)) => {},
                _ = state.workspace.sync_requested.notified() => {
                    // A burst of scope changes should start one exchange with the final selection.
                    while tokio::time::timeout(Duration::from_millis(300), state.workspace.sync_requested.notified()).await.is_ok() {}
                }
            }
        }
    });
}

#[tauri::command]
pub async fn workspace_status(app: AppHandle, webview: Webview) -> HostResult<Status> {
    crate::plugins::host_only(&webview)?;
    let state = app.state::<AppState>();
    let mut runtime = state.workspace.runtime.lock().await;
    let Some(cloud) = Cloud::configured() else {
        return Ok(Status::default());
    };
    runtime.load(&cloud)?;
    let home = match &runtime.session {
        Some(session) => checkpoint(&cloud, session)?.home()?,
        None => Home::default(),
    };
    Ok(runtime.status(home, false))
}

#[tauri::command]
pub async fn workspace_overview(
    app: AppHandle,
    webview: Webview,
    account_id: String,
    section: OverviewSection,
) -> HostResult<Overview> {
    crate::plugins::host_only(&webview)?;
    let cloud = Cloud::configured().ok_or_else(missing_config)?;
    let state = app.state::<AppState>();
    let mut runtime = state.workspace.runtime.lock().await;
    runtime.load(&cloud)?;
    if runtime
        .session
        .as_ref()
        .is_none_or(|s| s.user.id != account_id)
    {
        return Err(signed_out());
    }
    let session = runtime.fresh_session(&cloud).await?.clone();
    let id = checkpoint(&cloud, &session)?.device_id()?;
    drop(runtime);
    cloud
        .overview(
            &session,
            &id,
            &app.package_info().version.to_string(),
            Some(section),
        )
        .await?
        .ok_or_else(|| invalid("missing overview"))
}

#[derive(Deserialize)]
#[serde(tag = "method", rename_all = "lowercase", deny_unknown_fields)]
pub enum Login {
    Email {
        email: String,
        password: String,
        register: bool,
    },
    Github {
        attempt: String,
    },
}

#[tauri::command]
pub async fn workspace_authenticate(
    app: AppHandle,
    webview: Webview,
    request: Login,
) -> HostResult<Option<Status>> {
    crate::plugins::host_only(&webview)?;
    let cloud = Cloud::configured().ok_or_else(missing_config)?;
    let state = app.state::<AppState>();
    let mut runtime = state.workspace.runtime.lock().await;
    runtime.load(&cloud)?;
    if runtime.github.is_some() || runtime.session.is_some() {
        return Err(HostError::new(
            "WORKSPACE_AUTH_BUSY",
            "已有账号登录或正在授权，请返回账号设置",
        ));
    }
    let session = match request {
        Login::Email {
            email,
            password,
            register,
        } => {
            let email = email.trim();
            if email.len() > 254
                || !email.contains('@')
                || password.is_empty()
                || password.len() > 1024
            {
                return Err(invalid("credentials"));
            }
            let Some(session) = cloud.authenticate(register, email, &password).await? else {
                return Ok(None); // Registration still needs email confirmation.
            };
            session
        }
        Login::Github { attempt } => {
            let id = uuid::Uuid::parse_str(&attempt).map_err(invalid)?;
            let (stop, cancelled) = oneshot::channel();
            runtime.github = Some((id, stop));
            drop(runtime);
            let _dialog = crate::plugins::bridge::DialogGuard::new(&app, webview.window().label());
            let result = tokio::select! {
                biased;
                _ = cancelled => Err(github::cancelled()),
                result = github::sign_in(&cloud) => result,
            };
            runtime = state.workspace.runtime.lock().await;
            if runtime
                .github
                .as_ref()
                .is_none_or(|(current, _)| *current != id)
            {
                if let Ok(session) = result {
                    cloud.revoke(&session).await;
                }
                return Err(github::cancelled());
            }
            runtime.github = None;
            result?
        }
    };
    let home = checkpoint(&cloud, &session)?.home()?;
    runtime.save_session(&cloud, session)?;
    runtime.device_report = None;
    runtime.error = None;
    let status = runtime.status(home, false);
    emit_status(&app, &status);
    Ok(Some(status))
}

#[tauri::command]
pub async fn workspace_cancel_github(
    app: AppHandle,
    webview: Webview,
    attempt: String,
) -> HostResult<()> {
    crate::plugins::host_only(&webview)?;
    let id = uuid::Uuid::parse_str(&attempt).map_err(invalid)?;
    let state = app.state::<AppState>();
    let mut runtime = state.workspace.runtime.lock().await;
    if let Some((_, stop)) = runtime.github.take_if(|(current, _)| *current == id) {
        let _ = stop.send(());
    }
    Ok(())
}

#[tauri::command]
pub async fn workspace_sign_out(app: AppHandle, webview: Webview) -> HostResult<()> {
    crate::plugins::host_only(&webview)?;
    let cloud = Cloud::configured().ok_or_else(missing_config)?;
    let state = app.state::<AppState>();
    let mut runtime = state.workspace.runtime.lock().await;
    runtime.load(&cloud)?;
    secrets::vault_remove(&credentials(&cloud))?;
    let active = runtime.session.take();
    *runtime = Runtime {
        loaded: true,
        ..Default::default()
    };
    emit_status(&app, &runtime.status(Home::default(), false));
    if let Some(session) = active {
        cloud.revoke(&session).await;
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Change {
    enabled: Option<bool>,
    auto: Option<bool>,
    clipboard_files: Option<bool>,
    scope: Option<ScopeChange>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ScopeChange {
    area: Area,
    enabled: bool,
}

#[tauri::command]
pub async fn workspace_update(
    app: AppHandle,
    webview: Webview,
    account_id: String,
    change: Change,
) -> HostResult<Status> {
    crate::plugins::host_only(&webview)?;
    let cloud = Cloud::configured().ok_or_else(missing_config)?;
    let state = app.state::<AppState>();
    let mut runtime = state.workspace.runtime.lock().await;
    runtime.load(&cloud)?;
    let session = runtime
        .session
        .as_ref()
        .filter(|s| s.user.id == account_id)
        .ok_or_else(signed_out)?;
    let db = checkpoint(&cloud, session)?;
    let mut home = db.home()?;
    if let Some(enabled) = change.enabled {
        home.enabled = enabled;
    }
    if let Some(auto) = change.auto {
        home.auto = auto;
    }
    if let Some(files) = change.clipboard_files {
        home.clipboard_files = files;
    }
    if let Some(scope) = change.scope {
        if scope.enabled {
            home.scopes.insert(scope.area);
        } else {
            home.scopes.remove(&scope.area);
        }
    }
    db.save_home(&home)?;
    if home.enabled && home.auto && !home.scopes.is_empty() {
        state.workspace.sync_requested.notify_one();
    }
    if !home.scopes.is_empty() {
        runtime.notes.retain(&home.scopes);
    } else {
        runtime.notes = replica::Notes::default();
        runtime.error = None;
    }
    let status = runtime.status(home, false);
    emit_status(&app, &status);
    Ok(status)
}

#[tauri::command]
pub async fn workspace_run(
    app: AppHandle,
    webview: Webview,
    decision: Option<replica::Decision>,
) -> HostResult<Status> {
    crate::plugins::host_only(&webview)?;
    let cloud = Cloud::configured().ok_or_else(missing_config)?;
    let state = app.state::<AppState>();
    let mut runtime = state.workspace.runtime.lock().await;
    runtime.load(&cloud)?;
    runtime.exchange(&app, &cloud, decision, false).await
}

#[tauri::command]
pub async fn workspace_prepare_plugin(
    app: AppHandle,
    webview: Webview,
    id: String,
    revision: i64,
) -> HostResult<Value> {
    crate::plugins::host_only(&webview)?;
    let key = vec![id.clone()];
    if !Area::Installations.valid_key(&key) || revision <= 0 {
        return Err(invalid("installation"));
    }
    let cloud = Cloud::configured().ok_or_else(missing_config)?;
    let state = app.state::<AppState>();
    let mut runtime = state.workspace.runtime.lock().await;
    runtime.load(&cloud)?;
    let current = runtime.session.as_ref().ok_or_else(signed_out)?;
    let home = checkpoint(&cloud, current)?.home()?;
    if !home.scopes.contains(&Area::Installations) {
        return Err(HostError::new("WORKSPACE_PAUSED", "请先开启插件安装包同步"));
    }
    let session = runtime.fresh_session(&cloud).await?;
    let row = cloud
        .page(session, Area::Installations, revision - 1)
        .await?
        .into_iter()
        .find(|r| r.key == key && r.revision == revision)
        .and_then(|r| r.body)
        .ok_or_else(|| HostError::new("WORKSPACE_STALE", "云端安装记录已变更，请重新同步"))?;
    let hash = row["sha256"]
        .as_str()
        .filter(|s| is_digest(s))
        .ok_or_else(|| invalid("missing archive"))?
        .to_owned();
    let version = row["version"]
        .as_str()
        .ok_or_else(|| invalid("version"))?
        .to_owned();
    let enabled = row["enabled"].as_bool().ok_or_else(|| invalid("enabled"))?;
    let bytes = cloud.download_package(session, &hash).await?;
    drop(runtime);
    tauri::async_runtime::spawn_blocking(move || {
        crate::plugins::distribution::prepare_synced(&app, &bytes, &id, &version, &hash, enabled)
    })
    .await
    .map_err(invalid)?
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn signed_out_status_does_not_publish_previous_sync_details() {
        let home = || Home {
            enabled: true,
            auto: true,
            clipboard_files: false,
            scopes: BTreeSet::from([Area::Clipboard]),
        };
        let user = json!({"id": "owner", "email": null});
        let session = json!({"user": user, "access_token": "test", "refresh_token": "test"});
        let mut runtime = Runtime {
            session: Some(serde_json::from_value(session).unwrap()),
            error: Some(HostError::new("WORKSPACE_NETWORK", "private sync error")),
            last_sync_at: Some(123),
            ..Default::default()
        };
        runtime.notes.pending.insert(Area::Clipboard);
        runtime.notes.counts.insert(Area::Clipboard, 5);
        let owner = runtime.status(home(), true);
        assert!(owner.enabled && owner.scopes.contains(&Area::Clipboard));

        runtime.session = None;
        runtime.error = Some(HostError::new("WORKSPACE_SESSION", "expired"));
        let expired = runtime.status(home(), false);
        assert_eq!(expired.error.unwrap().code, "WORKSPACE_SESSION");
        assert!(expired.account.is_none() && expired.last_sync_at.is_none());
        assert!(expired.scopes.is_empty() && !expired.pending && expired.issue_count == 0);
    }
}

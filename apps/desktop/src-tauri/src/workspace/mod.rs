mod client;
mod oauth;
mod realtime;
mod store;
mod sync_engine;
pub mod types;

use self::client::{PLUGIN_PACKAGES_BUCKET, SupabaseClient};
use self::oauth::{OAuthCancelMap, run_github_oauth};
use self::store::{LocalStore, clear_session, load_session, save_session};
use self::sync_engine::{adopt_device_sync, resolve_decision, run_sync};
use self::types::{
    AccountSummary, AdoptDeviceResult, Area, DeviceOverview, GLOBAL_SCOPE, UsageOverview,
    WorkspaceChange, WorkspaceDecision, WorkspaceLogin, WorkspaceOverview, WorkspaceStatus,
};
use crate::error::{HostError, HostResult};
use crate::state::AppState;
use serde_json::Value;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager, State as TauriState};
use tokio::sync::Notify;

pub(crate) struct RunningGuard<'a>(&'a AtomicBool);

impl Drop for RunningGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

pub struct State {
    running: AtomicBool,
    last_error: Mutex<Option<HostError>>,
    oauth_cancel: Arc<OAuthCancelMap>,
    pub(crate) local_notify: Arc<Notify>,
    pub(crate) disconnect_notify: Arc<Notify>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            running: AtomicBool::new(false),
            last_error: Mutex::new(None),
            oauth_cancel: Arc::new(OAuthCancelMap::default()),
            local_notify: Arc::new(Notify::new()),
            disconnect_notify: Arc::new(Notify::new()),
        }
    }
}

impl State {
    pub(crate) fn try_acquire_running(&self) -> Option<RunningGuard<'_>> {
        self.running
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .ok()
            .map(|_| RunningGuard(&self.running))
    }
}

pub fn start(app: &AppHandle) {
    realtime::spawn_realtime_loop(app.clone());
}

/// 通知后台同步循环：本机发生可同步变更（剪贴板/设置/插件数据等），开启自动同步时立即推送。
pub fn notify_local_change(app: &AppHandle) {
    if let Some(state) = app.try_state::<AppState>() {
        state.workspace.local_notify.notify_one();
    }
}

pub fn is_digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

pub fn digest(bytes: &[u8]) -> String {
    crate::util::sha256_hex(bytes)
}

pub fn pause_after_restore(root: &Path) -> HostResult<()> {
    let store = LocalStore::open(root)?;
    store.reset_after_restore()
}

pub(crate) fn build_status(root: &Path, ws_state: &State) -> HostResult<WorkspaceStatus> {
    status_for_session(root, ws_state, load_session(root).ok().flatten())
}

fn status_for_session(
    root: &Path,
    ws_state: &State,
    session: Option<types::AuthSession>,
) -> HostResult<WorkspaceStatus> {
    let configured = SupabaseClient::configured().is_some();
    let running = ws_state.running.load(Ordering::Relaxed);
    let error = ws_state
        .last_error
        .lock()
        .ok()
        .and_then(|guard| guard.clone());

    let Some(session) = session else {
        return Ok(WorkspaceStatus {
            configured,
            account: None,
            enabled: false,
            auto: false,
            clipboard_files: false,
            scopes: Area::DEFAULT_SCOPES.to_vec(),
            running,
            last_sync_at: None,
            issues: Vec::new(),
            issue_count: 0,
            pending: false,
            pending_areas: Vec::new(),
            error,
        });
    };

    let store = LocalStore::open(root)?;
    let prefs = store.get_or_create_prefs(&session.user.id)?;
    let issues = store.issues_for_ui(&session.user.id)?;
    let issue_count = issues.len();
    let mut pending_areas: Vec<Area> = issues.iter().map(|i| i.area).collect();
    pending_areas.sort();
    pending_areas.dedup();

    Ok(WorkspaceStatus {
        configured,
        account: Some(AccountSummary {
            id: session.user.id,
            email: session.user.email.or(Some(session.user.login)),
        }),
        enabled: prefs.enabled,
        auto: prefs.auto,
        clipboard_files: prefs.clipboard_files,
        scopes: prefs.scopes,
        running,
        last_sync_at: prefs.last_sync_at,
        issues,
        issue_count,
        pending: issue_count > 0,
        pending_areas,
        error,
    })
}

fn emit_status(app: &AppHandle, root: &Path, ws_state: &State) {
    if let Ok(status) = build_status(root, ws_state) {
        let _ = app.emit("workspace:status", status);
    }
}

#[tauri::command]
pub async fn workspace_status(state: TauriState<'_, AppState>) -> HostResult<WorkspaceStatus> {
    build_status(&crate::paths::root(), &state.workspace)
}

#[tauri::command]
pub async fn workspace_authenticate(
    app: AppHandle,
    state: TauriState<'_, AppState>,
    request: WorkspaceLogin,
) -> HostResult<Option<WorkspaceStatus>> {
    let client = SupabaseClient::configured()
        .ok_or_else(|| HostError::new("SYNC_NOT_CONFIGURED", "未配置 Supabase 同步服务"))?;
    let root = crate::paths::root();

    let english = state
        .settings
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .value
        .language
        .starts_with("en");

    let session = match request {
        WorkspaceLogin::Github { attempt } => {
            run_github_oauth(
                &client,
                state.workspace.oauth_cancel.clone(),
                attempt,
                english,
            )
            .await?
        }
    };

    save_session(&root, &session)?;
    // 同步开关严格与当前设备绑定，登录时只确保本机偏好记录存在，不从云端覆盖开关。
    let store = LocalStore::open(&root)?;
    let prefs = store.get_or_create_prefs(&session.user.id)?;
    if prefs.enabled && prefs.auto && !prefs.scopes.is_empty() {
        state.workspace.local_notify.notify_one();
    }

    if let Ok(mut err) = state.workspace.last_error.lock() {
        *err = None;
    }

    let status = build_status(&root, &state.workspace)?;
    let _ = app.emit("workspace:status", status.clone());
    Ok(Some(status))
}

#[tauri::command]
pub async fn workspace_cancel_github(
    state: TauriState<'_, AppState>,
    attempt: String,
) -> HostResult<()> {
    state.workspace.oauth_cancel.cancel(&attempt).await;
    Ok(())
}

#[tauri::command]
pub async fn workspace_sign_out(app: AppHandle, state: TauriState<'_, AppState>) -> HostResult<()> {
    let root = crate::paths::root();
    let guard = loop {
        if let Some(guard) = state.workspace.try_acquire_running() {
            break guard;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    };
    if let (Some(client), Ok(Some(session))) = (SupabaseClient::configured(), load_session(&root)) {
        client.sign_out(&session.access_token).await;
    }
    clear_session(&root)?;
    state.workspace.disconnect_notify.notify_waiters();
    if let Ok(mut err) = state.workspace.last_error.lock() {
        *err = None;
    }
    emit_status(&app, &root, &state.workspace);
    drop(guard);
    Ok(())
}

#[tauri::command]
pub async fn workspace_update(
    app: AppHandle,
    state: TauriState<'_, AppState>,
    account_id: String,
    change: WorkspaceChange,
) -> HostResult<WorkspaceStatus> {
    let root = crate::paths::root();
    let store = LocalStore::open(&root)?;
    let mut prefs = store.get_or_create_prefs(&account_id)?;

    if let Some(enabled) = change.enabled {
        prefs.enabled = enabled;
    }
    if let Some(auto) = change.auto {
        prefs.auto = auto;
    }
    if let Some(clipboard_files) = change.clipboard_files {
        prefs.clipboard_files = clipboard_files;
    }
    if let Some(scope) = change.scope {
        if scope.enabled {
            if !prefs.scopes.contains(&scope.area) {
                prefs.scopes.push(scope.area);
            }
        } else {
            prefs.scopes.retain(|&a| a != scope.area);
        }
    }

    // 同步开关完全归属当前设备，仅保存在本机，不写入云端覆盖其他设备。
    store.save_prefs(&prefs)?;
    if prefs.enabled && prefs.auto && !prefs.scopes.is_empty() {
        state.workspace.local_notify.notify_one();
    } else {
        state.workspace.disconnect_notify.notify_waiters();
    }
    let status = build_status(&root, &state.workspace)?;
    let _ = app.emit("workspace:status", status.clone());
    Ok(status)
}

#[tauri::command]
pub async fn workspace_run(
    app: AppHandle,
    state: TauriState<'_, AppState>,
    decision: Option<WorkspaceDecision>,
) -> HostResult<WorkspaceStatus> {
    let client = SupabaseClient::configured()
        .ok_or_else(|| HostError::new("SYNC_NOT_CONFIGURED", "未配置 Supabase 同步服务"))?;
    let root = crate::paths::root();
    let Some(running_guard) = state.workspace.try_acquire_running() else {
        return build_status(&root, &state.workspace);
    };
    let session = load_session(&root)?
        .ok_or_else(|| HostError::new("SYNC_UNAUTHORIZED", "请先登录同步账号"))?;

    emit_status(&app, &root, &state.workspace);

    let result = async {
        let fresh = client.ensure_fresh_session(session).await?;
        save_session(&root, &fresh)?;
        let store = LocalStore::open(&root)?;
        let mut prefs = store.get_or_create_prefs(&fresh.user.id)?;

        let outcome = if let Some(dec) = decision {
            resolve_decision(&app, &root, &client, &fresh, &mut prefs, &store, &dec).await?
        } else {
            run_sync(&app, &root, &client, &fresh, &mut prefs, &store).await?
        };
        if outcome.clipboard_updated {
            crate::clipboard::history::changed(&app);
            let _ = app.emit("clipboard:changed", crate::clipboard::latest(&app));
        }
        Ok::<(), HostError>(())
    }
    .await;

    drop(running_guard);
    if let Ok(mut err) = state.workspace.last_error.lock() {
        *err = result.err();
    }

    let status = build_status(&root, &state.workspace)?;
    let _ = app.emit("workspace:status", status.clone());
    Ok(status)
}

#[tauri::command]
pub async fn workspace_overview(
    _state: TauriState<'_, AppState>,
    account_id: String,
    _section: Option<String>,
) -> HostResult<WorkspaceOverview> {
    let client = SupabaseClient::configured()
        .ok_or_else(|| HostError::new("SYNC_NOT_CONFIGURED", "未配置 Supabase 同步服务"))?;
    let root = crate::paths::root();
    let session = load_session(&root)?
        .ok_or_else(|| HostError::new("SYNC_UNAUTHORIZED", "请先登录同步账号"))?;
    let fresh = client.ensure_fresh_session(session).await?;
    save_session(&root, &fresh)?;
    if account_id != fresh.user.id {
        return Err(HostError::new(
            "SYNC_UNAUTHORIZED",
            "同步账号与当前登录会话不匹配",
        ));
    }

    let store = LocalStore::open(&root)?;
    let prefs = store.get_or_create_prefs(&fresh.user.id)?;
    let device_name = crate::util::hostname();

    let remote = client
        .overview(
            &fresh.access_token,
            &prefs.device_id,
            &device_name,
            std::env::consts::OS,
            env!("CARGO_PKG_VERSION"),
        )
        .await?;

    Ok(WorkspaceOverview {
        devices: remote
            .devices
            .into_iter()
            .map(|d| DeviceOverview {
                current: d.id == prefs.device_id,
                id: d.id,
                name: d.name,
                platform: d.platform,
                version: d.version,
                last_seen_at: d.last_seen_at,
            })
            .collect(),
        usage: UsageOverview {
            payload_bytes: remote.usage.payload_bytes,
            image_bytes: remote.usage.image_bytes,
            file_bytes: remote.usage.file_bytes,
            attachment_quota: remote.usage.attachment_quota,
            package_bytes: remote.usage.package_bytes,
            record_count: remote.usage.record_count,
            clipboard_items: remote.usage.clipboard_items,
            device_record_count: remote.usage.device_record_count,
            image_limit: remote.usage.image_limit,
            package_limit: remote.usage.package_limit,
        },
    })
}

/// 从历史设备导入/接管其设备专属配置（快捷键、快捷动作、搜索目录、项目目录等）到当前设备。
#[tauri::command]
pub async fn workspace_adopt_device(
    app: AppHandle,
    state: TauriState<'_, AppState>,
    source_device_id: String,
    remove_source: bool,
) -> HostResult<AdoptDeviceResult> {
    let client = SupabaseClient::configured()
        .ok_or_else(|| HostError::new("SYNC_NOT_CONFIGURED", "未配置 Supabase 同步服务"))?;
    let root = crate::paths::root();
    let Some(running_guard) = state.workspace.try_acquire_running() else {
        return Err(HostError::new("CONFLICT", "同步正在进行中，请稍后再试"));
    };
    let session = load_session(&root)?
        .ok_or_else(|| HostError::new("SYNC_UNAUTHORIZED", "请先登录同步账号"))?;

    emit_status(&app, &root, &state.workspace);

    let result = async {
        let fresh = client.ensure_fresh_session(session).await?;
        save_session(&root, &fresh)?;
        let store = LocalStore::open(&root)?;
        let mut prefs = store.get_or_create_prefs(&fresh.user.id)?;
        if source_device_id == prefs.device_id {
            return Err(HostError::new("INVALID_ARGUMENT", "不能从当前设备导入配置"));
        }
        let adopted = adopt_device_sync(
            &app,
            &root,
            &client,
            &fresh,
            &mut prefs,
            &store,
            &source_device_id,
            remove_source,
        )
        .await?;
        Ok::<AdoptDeviceResult, HostError>(adopted)
    }
    .await;

    drop(running_guard);
    emit_status(&app, &root, &state.workspace);
    result
}

/// 移除离线旧设备并清理该设备名下的云端设备专属数据。
#[tauri::command]
pub async fn workspace_remove_device(
    _state: TauriState<'_, AppState>,
    device_id: String,
) -> HostResult<()> {
    let client = SupabaseClient::configured()
        .ok_or_else(|| HostError::new("SYNC_NOT_CONFIGURED", "未配置 Supabase 同步服务"))?;
    let root = crate::paths::root();
    let session = load_session(&root)?
        .ok_or_else(|| HostError::new("SYNC_UNAUTHORIZED", "请先登录同步账号"))?;
    let fresh = client.ensure_fresh_session(session).await?;
    save_session(&root, &fresh)?;
    let store = LocalStore::open(&root)?;
    let prefs = store.get_or_create_prefs(&fresh.user.id)?;
    if device_id == prefs.device_id {
        return Err(HostError::new(
            "INVALID_ARGUMENT",
            "不能移除当前正在使用的设备",
        ));
    }
    client.remove_device(&fresh.access_token, &device_id).await
}

#[tauri::command]
pub async fn workspace_prepare_plugin(
    app: AppHandle,
    _state: TauriState<'_, AppState>,
    id: String,
    revision: i64,
) -> HostResult<Value> {
    let client = SupabaseClient::configured()
        .ok_or_else(|| HostError::new("SYNC_NOT_CONFIGURED", "未配置 Supabase 同步服务"))?;
    let root = crate::paths::root();
    let session = load_session(&root)?
        .ok_or_else(|| HostError::new("SYNC_UNAUTHORIZED", "请先登录同步账号"))?;
    let fresh = client.ensure_fresh_session(session).await?;
    save_session(&root, &fresh)?;

    let store = LocalStore::open(&root)?;
    let issue = store
        .get_issue(&fresh.user.id, GLOBAL_SCOPE, Area::Installations, &id)?
        .ok_or_else(|| HostError::new("NOT_FOUND", "未找到待恢复的云端插件记录"))?;
    if issue.revision != revision {
        return Err(HostError::new(
            "CONFLICT",
            "云端插件版本已变更，请先重新同步",
        ));
    }
    let remote_val: Value = issue
        .remote_value_json
        .as_deref()
        .and_then(|s| serde_json::from_str(s).ok())
        .ok_or_else(|| HostError::new("NOT_FOUND", "云端插件记录缺少安装包元数据"))?;

    let version = remote_val
        .get("version")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| HostError::new("INVALID_ARGUMENT", "云端插件版本无效"))?
        .to_string();
    let sha256 = remote_val
        .get("packageSha256")
        .and_then(Value::as_str)
        .filter(|s| is_digest(s))
        .ok_or_else(|| HostError::new("INVALID_ARGUMENT", "云端插件安装包摘要无效"))?
        .to_string();
    let enabled = remote_val
        .get("enabled")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let remote_source = remote_val
        .get("sourceId")
        .and_then(Value::as_str)
        .map(str::to_owned);

    let object_path = format!("{}/{sha256}.zip", fresh.user.id);
    let bytes = client
        .download_storage_object(&fresh.access_token, PLUGIN_PACKAGES_BUCKET, &object_path)
        .await?;
    if digest(&bytes) != sha256 {
        return Err(HostError::new("CONFLICT", "云端插件安装包校验失败"));
    }

    let app_clone = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        crate::plugins::distribution::prepare_synced(
            &app_clone,
            &bytes,
            &id,
            &version,
            &sha256,
            enabled,
            remote_source,
        )
    })
    .await
    .map_err(|e| HostError::with_detail("IO_ERROR", "准备插件安装预览失败", e))?
}

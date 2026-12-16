use super::{
    Format, invalid, io, store,
    worker::{self, Action, Command, Options, Status, Track, Tracks},
};
use crate::{
    error::{HostError, HostResult},
    plugins::{
        assets, bridge, images, screen,
        sessions::{self, Session},
    },
    state::AppState,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};
use tauri::{AppHandle, Manager};

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Failure {
    code: String,
    message: String,
}
#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Snapshot {
    pub task_id: String,
    pub state: String,
    pub elapsed_ms: u64,
    pub byte_size: u64,
    pub format: Format,
    system_audio: Track,
    microphone: Track,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<Failure>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result_asset_id: Option<String>,
}
impl Snapshot {
    pub fn tracks(&self) -> Tracks {
        Tracks {
            system_audio: self.system_audio.clone(),
            microphone: self.microphone.clone(),
        }
    }
    pub fn mime(&self) -> &'static str {
        if self.format == Format::Mp4 {
            "video/mp4"
        } else {
            "image/gif"
        }
    }
}
pub(super) struct Task {
    pub owner: String,
    snapshot: Mutex<Snapshot>,
    result: Mutex<Option<assets::Info>>,
    pub lifecycle: Mutex<()>,
    saved: AtomicBool,
    pub cancelled: AtomicBool,
    committed: AtomicBool,
    stopping: AtomicBool,
    pub creator: Option<(Session, bridge::Request)>,
    commands: Mutex<Option<mpsc::Sender<Command>>>,
    first: tokio::sync::watch::Sender<Option<HostResult<()>>>,
    done: tokio::sync::watch::Sender<bool>,
}
#[derive(Default)]
pub(crate) struct Tasks {
    loaded: bool,
    last_failure: HashMap<String, String>,
    pub(super) entries: HashMap<String, Arc<Task>>,
}
pub(super) fn snapshot(task: &Task) -> Snapshot {
    task.snapshot
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone()
}
fn entry(
    owner: String,
    snapshot: Snapshot,
    result: Option<assets::Info>,
    saved: bool,
    creator: Option<(Session, bridge::Request)>,
) -> Arc<Task> {
    let recovered = creator.is_none();
    Arc::new(Task {
        owner,
        snapshot: Mutex::new(snapshot),
        result: Mutex::new(result),
        lifecycle: Mutex::new(()),
        saved: AtomicBool::new(saved),
        cancelled: AtomicBool::new(false),
        committed: AtomicBool::new(recovered),
        stopping: AtomicBool::new(recovered),
        creator,
        commands: Mutex::new(None),
        first: tokio::sync::watch::channel(None).0,
        done: tokio::sync::watch::channel(recovered).0,
    })
}
pub(crate) fn recover_startup(app: &AppHandle) -> HostResult<()> {
    let state = app.state::<AppState>();
    let mut tasks = state
        .plugins
        .record
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if tasks.loaded {
        return Ok(());
    }
    let rows = store::recover(app)?;
    for (owner, snapshot, saved) in rows {
        if snapshot.state == "failed" {
            tasks
                .last_failure
                .insert(owner.clone(), snapshot.task_id.clone());
        } else {
            tasks.last_failure.remove(&owner);
        }
        let result = snapshot
            .result_asset_id
            .as_deref()
            .map(|id| assets::with_store(app, |store| store.asset(id).map(|(info, _)| info)))
            .transpose()?;
        tasks.entries.insert(
            snapshot.task_id.clone(),
            entry(owner, snapshot, result, saved, None),
        );
    }
    tasks.loaded = true;
    Ok(())
}
pub(super) fn task(app: &AppHandle, owner: &str, id: &str) -> HostResult<Arc<Task>> {
    recover_startup(app)?;
    let state = app.state::<AppState>();
    let tasks = state
        .plugins
        .record
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let task = tasks
        .entries
        .get(id)
        .ok_or_else(|| HostError::new("NOT_FOUND", "录制任务不存在"))?;
    if task.owner != owner {
        return Err(HostError::new("PERMISSION_DENIED", "录制任务不属于此插件"));
    }
    Ok(task.clone())
}
pub(super) fn active(app: &AppHandle, task: &Task) -> HostResult<()> {
    if task.cancelled.load(Ordering::Acquire) {
        return Err(HostError::new("CANCELLED", "录制已取消"));
    }
    if !task.committed.load(Ordering::Acquire)
        && let Some((session, request)) = &task.creator
    {
        bridge::ensure_active(app, &session.id, request)?;
    }
    let plugin = crate::plugins::installed(app, &task.owner)?;
    if !plugin.enabled {
        return Err(HostError::new("PERMISSION_DENIED", "录制授权已撤销"));
    }
    record_permission(task, &plugin.permissions)
}
fn record_permission(task: &Task, permissions: &[String]) -> HostResult<()> {
    let current = task
        .snapshot
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    // 备份不恢复授权。宿主仍可保存已封装结果；插件桥在进入此服务前独立校验权限。
    if (current.state == "completed" && current.result_asset_id.is_some())
        || permissions
            .iter()
            .any(|permission| permission == "screen:record")
    {
        Ok(())
    } else {
        Err(HostError::new("PERMISSION_DENIED", "录制授权已撤销"))
    }
}
fn event(app: &AppHandle, task: &Task, snapshot: &Snapshot) {
    let entries: Vec<_> = app
        .state::<AppState>()
        .plugins
        .sessions
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .entries
        .values()
        .filter(|session| session.plugin_id == task.owner)
        .cloned()
        .collect();
    for session in entries {
        sessions::event(app, &session, "record-progress", &json!(snapshot));
    }
    if matches!(
        snapshot.state.as_str(),
        "starting" | "finalizing" | "completed" | "failed" | "cancelled"
    ) {
        crate::tray::refresh(app);
    }
}
fn update(app: &AppHandle, task: &Task, status: Status) -> HostResult<()> {
    let _lifecycle = task
        .lifecycle
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    active(app, task)?;
    let mut next = snapshot(task);
    let state = if status.limit_reached || next.state == "finalizing" {
        "finalizing"
    } else if status.paused {
        "paused"
    } else {
        "recording"
    };
    let persist = next.state != state || next.tracks() != status.tracks;
    next.state = state.into();
    next.elapsed_ms = status.elapsed_ms;
    next.byte_size = status.byte_size;
    next.system_audio = status.tracks.system_audio;
    next.microphone = status.tracks.microphone;
    if status.limit_reached {
        task.stopping.store(true, Ordering::Release);
        next.error = Some(capacity_reason());
    }
    if persist {
        store::save(app, &task.owner, &next, task.saved.load(Ordering::Acquire))?;
    }
    *task
        .snapshot
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = next.clone();
    drop(_lifecycle);
    event(app, task, &next);
    Ok(())
}
fn capacity_reason() -> Failure {
    Failure {
        code: "QUOTA_EXCEEDED".into(),
        message: "录制达到容量上限，已停止并保留此前内容".into(),
    }
}
fn failed(app: &AppHandle, task: &Task, error: HostError) {
    task.first.send_if_modified(|first| {
        if first.is_none() {
            *first = Some(Err(error.clone()));
            true
        } else {
            false
        }
    });
    let _lifecycle = task
        .lifecycle
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if task.cancelled.load(Ordering::Acquire) {
        return;
    }
    let mut next = snapshot(task);
    next.state = "failed".into();
    next.error = Some(Failure {
        code: error.code,
        message: error.message,
    });
    if let Err(error) = store::save(app, &task.owner, &next, false) {
        log::warn!("录制失败状态未落盘：{}", error.code);
    }
    *task
        .snapshot
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = next.clone();
    app.state::<AppState>()
        .plugins
        .record
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .last_failure
        .insert(task.owner.clone(), next.task_id.clone());
    drop(_lifecycle);
    event(app, task, &next);
}
pub(super) fn cancel(app: &AppHandle, task: &Task) -> HostResult<()> {
    let _lifecycle = task
        .lifecycle
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let mut next = snapshot(task);
    store::remove(app, &task.owner, &next.task_id)?;
    task.cancelled.store(true, Ordering::Release);
    next.state = "cancelled".into();
    next.result_asset_id = None;
    next.error = None;
    *task
        .snapshot
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = next.clone();
    let discarded = task
        .result
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .take();
    assets::revoke(app, &next.task_id);
    if let Some(info) = discarded {
        assets::collect(app, &info.id);
    }
    let state = app.state::<AppState>();
    let mut tasks = state
        .plugins
        .record
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if tasks.last_failure.get(&task.owner) == Some(&next.task_id) {
        tasks.last_failure.remove(&task.owner);
    }
    drop(tasks);
    drop(_lifecycle);
    event(app, task, &next);
    Ok(())
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Recording {
    selection: screen::Selection,
    format: Format,
    fps: u32,
    system_audio: Track,
    microphone: Track,
    include_cursor: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Start {
    recording: Recording,
}
struct Creating {
    app: AppHandle,
    task: Arc<Task>,
    committed: bool,
}
impl Drop for Creating {
    fn drop(&mut self) {
        if !self.committed {
            self.task.cancelled.store(true, Ordering::Release);
            if let Err(error) = cancel(&self.app, &self.task) {
                log::warn!("录制创建清理失败：{}", error.code);
            }
        }
    }
}
async fn start(app: &AppHandle, session: &Session, request: &bridge::Request) -> HostResult<Value> {
    if session.webview.is_none() {
        return Err(HostError::new(
            "INVALID_CONTEXT",
            "录制目标选择需要 UI 会话",
        ));
    }
    let input: Start = serde_json::from_value(request.params.clone()).map_err(|_| invalid())?;
    let input = input.recording;
    let tracks = Tracks {
        system_audio: input.system_audio,
        microphone: input.microphone,
    };
    tracks.validate(input.format)?;
    if !(1..=60).contains(&input.fps) {
        return Err(invalid());
    }
    if input.format == Format::Gif && input.fps > 50 {
        return Err(HostError::new(
            "UNSUPPORTED_FEATURE",
            "GIF 厘秒时间轴支持最高 50 fps，请降低帧率",
        ));
    }
    recover_startup(app)?;
    let job = images::job()?;
    let state = app.state::<AppState>();
    let mutation = state.plugins.mutation.lock().await;
    let selected = screen::selected(app, session, request, &input.selection)?;
    let stale_completed: Vec<Arc<Task>> = {
        let mut tasks = state
            .plugins
            .record
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        tasks
            .entries
            .retain(|_, task| !(*task.done.borrow() && snapshot(task).state == "cancelled"));
        if tasks
            .entries
            .values()
            .any(|task| task.owner == session.plugin_id && !*task.done.borrow())
        {
            return Err(HostError::new("CONFLICT", "请先停止并保存或放弃当前录制"));
        }
        tasks
            .entries
            .values()
            .filter(|task| task.owner == session.plugin_id && *task.done.borrow())
            .cloned()
            .collect()
    };
    for old in stale_completed {
        let snap = snapshot(&old);
        if snap.state == "completed" && snap.result_asset_id.is_some() {
            if !old.saved.swap(true, Ordering::AcqRel) {
                let _ = store::save(app, &old.owner, &snap, true);
            }
        } else {
            let _ = cancel(app, &old);
        }
    }
    let initial = Snapshot {
        task_id: crate::plugins::id("record-task"),
        state: "starting".into(),
        elapsed_ms: 0,
        byte_size: 0,
        format: input.format,
        system_audio: tracks.system_audio.clone(),
        microphone: tracks.microphone.clone(),
        error: None,
        result_asset_id: None,
    };
    store::insert(app, &session.plugin_id, &initial)?;
    state
        .plugins
        .record
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .last_failure
        .remove(&session.plugin_id);
    let task = entry(
        session.plugin_id.clone(),
        initial.clone(),
        None,
        false,
        Some((session.clone(), request.clone())),
    );
    let (sender, receiver) = mpsc::channel();
    *task
        .commands
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = Some(sender);
    let mut readiness = task.first.subscribe();
    state
        .plugins
        .record
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .entries
        .insert(initial.task_id.clone(), task.clone());
    let mut creating = Creating {
        app: app.clone(),
        task: task.clone(),
        committed: false,
    };
    let worker_app = app.clone();
    let worker_task = task.clone();
    let size = (selected.rect.width, selected.rect.height);
    tauri::async_runtime::spawn_blocking(move || {
        let _job = job;
        let path = assets::directory()
            .join(crate::plugins::id(".record"))
            .with_extension(if input.format == Format::Mp4 {
                "mp4"
            } else {
                "gif"
            });
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            std::fs::create_dir_all(assets::directory()).map_err(io)?;
            worker::run(
                selected,
                &path,
                Options {
                    format: input.format,
                    fps: input.fps,
                    include_cursor: input.include_cursor,
                    tracks,
                },
                receiver,
                || active(&worker_app, &worker_task),
                || {
                    worker_task.first.send_replace(Some(Ok(())));
                    while !worker_task.committed.load(Ordering::Acquire) {
                        active(&worker_app, &worker_task)?;
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Ok(())
                },
                |status| update(&worker_app, &worker_task, status),
            )
            .and_then(|status| {
                let _lifecycle = worker_task
                    .lifecycle
                    .lock()
                    .unwrap_or_else(|error| error.into_inner());
                active(&worker_app, &worker_task)?;
                let mut next = snapshot(&worker_task);
                next.state = "completed".into();
                next.elapsed_ms = status.elapsed_ms;
                if status.limit_reached {
                    next.error = Some(capacity_reason());
                }
                let info = assets::with_store(&worker_app, |store| {
                    assets::import_file_with(
                        store,
                        &assets::directory(),
                        &worker_task.owner,
                        &path,
                        next.mime(),
                        Some(size),
                        |connection, info| {
                            next.result_asset_id = Some(info.id.clone());
                            next.byte_size = info.byte_size;
                            store::write(connection, &worker_task.owner, &next, false)
                        },
                    )
                })?;
                *worker_task
                    .result
                    .lock()
                    .unwrap_or_else(|error| error.into_inner()) = Some(info);
                *worker_task
                    .snapshot
                    .lock()
                    .unwrap_or_else(|error| error.into_inner()) = next.clone();
                // 预览协议处理器也持有生命周期锁；先提交再通知，避免阻塞原生主线程。
                drop(_lifecycle);
                event(&worker_app, &worker_task, &next);
                Ok(())
            })
        }))
        .unwrap_or_else(|_| Err(io("record worker")));
        let _ = std::fs::remove_file(path);
        if let Err(error) = result {
            failed(&worker_app, &worker_task, error);
        }
        worker_task
            .commands
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take();
        worker_task.done.send_replace(true);
    });
    drop(mutation);
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Some(result) = readiness.borrow().clone() {
                return result;
            }
            readiness.changed().await.map_err(io)?;
        }
    })
    .await
    .map_err(|_| HostError::new("TIMEOUT", "录制初始化超时"))??;
    let _mutation = state.plugins.mutation.lock().await;
    let _lifecycle = task
        .lifecycle
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    bridge::ensure_active(app, &session.id, request)?;
    active(app, &task)?;
    let plugin = crate::plugins::installed(app, &task.owner)?;
    let sessions = state
        .plugins
        .sessions
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let current = sessions
        .entries
        .get(&session.id)
        .ok_or_else(|| HostError::new("INVALID_CONTEXT", "录制创建页面已关闭"))?;
    bridge::authorize(current, &plugin.permissions, request)?;
    state
        .plugins
        .calls
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .check(&session.id, &request.request_id)?;
    task.committed.store(true, Ordering::Release);
    creating.committed = true;
    drop(sessions);
    drop(_lifecycle);
    crate::tray::refresh(app);
    Ok(json!(snapshot(&task)))
}
pub(super) async fn native_stop(app: &AppHandle, task: &Task) -> HostResult<Snapshot> {
    begin_stop(app, task, || active(app, task))?;
    let mut done = task.done.subscribe();
    tokio::time::timeout(Duration::from_secs(30), async {
        while !*done.borrow() {
            done.changed().await.map_err(io)?;
        }
        Ok::<_, HostError>(())
    })
    .await
    .map_err(|_| HostError::new("TIMEOUT", "录制封装超时，结果仍被保留"))??;
    let next = snapshot(task);
    if next.state != "completed"
        && let Some(error) = &next.error
    {
        return Err(HostError::new(&error.code, &error.message));
    }
    if next.state != "completed" {
        return Err(HostError::new("NOT_FOUND", "录制没有完整结果"));
    }
    Ok(next)
}
pub(super) async fn native_cancel(app: &AppHandle, task: &Task) -> HostResult<()> {
    cancel(app, task)?;
    let mut done = task.done.subscribe();
    tokio::time::timeout(Duration::from_secs(30), async {
        while !*done.borrow() {
            done.changed().await.map_err(io)?;
        }
        Ok::<_, HostError>(())
    })
    .await
    .map_err(|_| HostError::new("TIMEOUT", "录制已取消，原生资源仍在释放，请稍后重试"))??;
    Ok(())
}
fn begin_stop(
    app: &AppHandle,
    task: &Task,
    authorize: impl Fn() -> HostResult<()>,
) -> HostResult<()> {
    let _lifecycle = task
        .lifecycle
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    authorize()?;
    active(app, task)?;
    if !*task.done.borrow() && !task.stopping.load(Ordering::Acquire) {
        let mut next = snapshot(task);
        next.state = "finalizing".into();
        store::save(app, &task.owner, &next, false)?;
        task.stopping.store(true, Ordering::Release);
        *task
            .snapshot
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = next.clone();
        let (reply, _) = tokio::sync::oneshot::channel();
        task.commands
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .as_ref()
            .ok_or_else(|| HostError::new("NOT_FOUND", "录制线程已结束"))?
            .send(Command {
                action: Action::Stop,
                reply,
                authorize: None,
            })
            .map_err(io)?;
        drop(_lifecycle);
        event(app, task, &next);
    }
    Ok(())
}
async fn command(
    app: &AppHandle,
    session: &Session,
    request: &bridge::Request,
    task: &Task,
    action: Action,
) -> HostResult<Value> {
    bridge::ensure_active(app, &session.id, request)?;
    active(app, task)?;
    if task.stopping.load(Ordering::Acquire) || *task.done.borrow() {
        return Err(HostError::new("CONFLICT", "录制正在封装或已经结束"));
    }
    let (reply, response) = tokio::sync::oneshot::channel();
    let control_app = app.clone();
    let control_session = session.id.clone();
    let control_request = request.clone();
    task.commands
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .as_ref()
        .ok_or_else(|| HostError::new("NOT_FOUND", "录制线程已结束"))?
        .send(Command {
            action,
            reply,
            authorize: Some(Box::new(move || {
                bridge::ensure_active(&control_app, &control_session, &control_request)
            })),
        })
        .map_err(io)?;
    tokio::time::timeout(Duration::from_secs(5), response)
        .await
        .map_err(|_| HostError::new("TIMEOUT", "录制控制超时，请重新读取快照"))?
        .map_err(io)??;
    bridge::ensure_active(app, &session.id, request)?;
    Ok(json!(snapshot(task)))
}
async fn stop(
    app: &AppHandle,
    session: &Session,
    request: &bridge::Request,
    task: &Task,
) -> HostResult<Value> {
    bridge::ensure_active(app, &session.id, request)?;
    active(app, task)?;
    begin_stop(app, task, || {
        bridge::ensure_active(app, &session.id, request)
    })?;
    let mut done = task.done.subscribe();
    tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            bridge::ensure_active(app, &session.id, request)?;
            if *done.borrow() {
                return Ok(());
            }
            done.changed().await.map_err(io)?;
        }
    })
    .await
    .map_err(|_| HostError::new("TIMEOUT", "录制封装超时，任务与结果继续保留"))??;
    let _lifecycle = task
        .lifecycle
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    bridge::ensure_active(app, &session.id, request)?;
    active(app, task)?;
    let next = snapshot(task);
    if next.state != "completed"
        && let Some(error) = next.error
    {
        return Err(HostError::new(error.code, error.message));
    }
    let result = task
        .result
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let info = result
        .as_ref()
        .ok_or_else(|| HostError::new("NOT_FOUND", "录制没有完整结果"))?;
    app.state::<AppState>()
        .plugins
        .assets
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .observe(&task.owner, &session.id, &info.id)?;
    Ok(json!({"taskId":next.task_id,"asset":info}))
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Identifier {
    task_id: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AudioInput {
    task_id: String,
    tracks: Tracks,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AnnotationInput {
    task_id: String,
    annotations: Value,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct TrimSegmentInput {
    start_ms: u64,
    end_ms: u64,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct TrimInput {
    asset_id: String,
    segments: Vec<TrimSegmentInput>,
}
pub(crate) async fn execute(
    app: &AppHandle,
    session: &Session,
    request: &bridge::Request,
) -> HostResult<Value> {
    if request.method == "screen.record.start" {
        return start(app, session, request).await;
    }
    if request.method == "screen.record.trim" {
        let input: TrimInput =
            serde_json::from_value(request.params.clone()).map_err(|_| invalid())?;
        let mut segments: Vec<(u64, u64)> = input
            .segments
            .into_iter()
            .map(|seg| (seg.start_ms, seg.end_ms))
            .collect();
        if segments.is_empty() {
            return Err(HostError::new("INVALID_ARGUMENT", "至少需要保留一段视频"));
        }
        segments.sort_by_key(|seg| seg.0);
        for pair in segments.windows(2) {
            if pair[1].0 < pair[0].1 {
                return Err(HostError::new("INVALID_ARGUMENT", "裁剪片段不能重叠"));
            }
        }
        if segments.iter().any(|&(s, e)| e <= s) {
            return Err(HostError::new(
                "INVALID_ARGUMENT",
                "剪辑结束时间必须大于开始时间",
            ));
        }
        let info = assets::info(app, session, &input.asset_id)?;
        if info.mime_type != "video/mp4" {
            return Err(HostError::new("UNSUPPORTED_FEATURE", "仅支持裁剪 MP4 视频"));
        }
        let job = images::job()?;
        let app_clone = app.clone();
        let session_clone = session.clone();
        let request_clone = request.clone();
        let asset_id = info.id.clone();
        let dims = info.width.zip(info.height);
        let published = tokio::task::spawn_blocking(move || {
            let _job = job;
            let active = || bridge::ensure_active(&app_clone, &session_clone.id, &request_clone);
            active()?;
            let dir = assets::directory();
            let src_asset_path = super::super::files::checked(&dir.join(&asset_id))?;
            std::fs::create_dir_all(&dir).map_err(io)?;
            let temp_in = dir.join(format!("{}.mp4", super::super::id(".trim-in")));
            let temp_out = dir.join(format!("{}.mp4", super::super::id(".trim-out")));
            let copy_res = std::fs::copy(&src_asset_path, &temp_in).map_err(io);
            if let Err(error) = copy_res {
                let _ = std::fs::remove_file(&temp_in);
                return Err(error);
            }
            let trim_res = super::native::trim_mp4(&temp_in, &temp_out, &segments, &active);
            let _ = std::fs::remove_file(&temp_in);
            if let Err(error) = trim_res {
                let _ = std::fs::remove_file(&temp_out);
                return Err(error);
            }
            let published = assets::publish(
                &app_clone,
                &session_clone,
                &request_clone,
                &temp_out,
                "video/mp4",
                dims,
            );
            let _ = std::fs::remove_file(&temp_out);
            published
        })
        .await
        .map_err(io)??;
        return Ok(json!({ "asset": published }));
    }
    recover_startup(app)?;
    if request.method == "screen.record.history" {
        if request
            .params
            .as_object()
            .is_none_or(|value| !value.is_empty())
        {
            return Err(invalid());
        }
        let state = app.state::<AppState>();
        let entries: Vec<_> = {
            let tasks = state
                .plugins
                .record
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            tasks
                .entries
                .values()
                .filter(|task| task.owner == session.plugin_id)
                .cloned()
                .collect()
        };
        let timestamps = store::history_timestamps(app, &session.plugin_id);
        let mut items = Vec::new();
        for task in entries {
            let snap = snapshot(&task);
            if snap.state != "completed" {
                continue;
            }
            let Some(asset_id) = snap.result_asset_id.as_ref() else {
                continue;
            };
            if state
                .plugins
                .assets
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .observe_history(&task.owner, &session.id, asset_id)
                .is_err()
            {
                continue;
            }
            let info = assets::info(app, session, asset_id).ok();
            let created_at = timestamps.get(&snap.task_id).copied().unwrap_or(0);
            items.push((
                created_at,
                json!({
                    "taskId": snap.task_id,
                    "assetId": asset_id,
                    "format": snap.format,
                    "byteSize": info.as_ref().map_or(snap.byte_size, |i| i.byte_size),
                    "elapsedMs": snap.elapsed_ms,
                    "width": info.as_ref().and_then(|i| i.width),
                    "height": info.as_ref().and_then(|i| i.height),
                    "createdAt": created_at,
                }),
            ));
        }
        items.sort_by_key(|item| std::cmp::Reverse(item.0));
        let items: Vec<Value> = items.into_iter().map(|(_, item)| item).collect();
        return Ok(json!({ "items": items }));
    }
    if request.method == "screen.record.deleteHistory" {
        let input: Identifier =
            serde_json::from_value(request.params.clone()).map_err(|_| invalid())?;
        if input.task_id.is_empty() || input.task_id.len() > 128 {
            return Err(invalid());
        }
        if let Ok(found) = task(app, &session.plugin_id, &input.task_id) {
            let snap = snapshot(&found);
            if snap.state != "completed" {
                return Err(HostError::new("CONFLICT", "只能删除已完成的录屏记录"));
            }
            let _ = cancel(app, &found);
        }
        return Ok(Value::Null);
    }
    if request.method == "screen.record.getCurrent" {
        if request
            .params
            .as_object()
            .is_none_or(|value| !value.is_empty())
        {
            return Err(invalid());
        }
        let state = app.state::<AppState>();
        let tasks = state
            .plugins
            .record
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let current = tasks
            .entries
            .values()
            .find(|task| {
                task.owner == session.plugin_id
                    && !task.saved.load(Ordering::Acquire)
                    && !matches!(snapshot(task).state.as_str(), "failed" | "cancelled")
            })
            .or_else(|| {
                tasks
                    .last_failure
                    .get(&session.plugin_id)
                    .and_then(|id| tasks.entries.get(id))
            })
            .cloned();
        drop(tasks);
        if let Some(task) = current {
            let _lifecycle = task
                .lifecycle
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            if let Some(info) = task
                .result
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .as_ref()
            {
                state
                    .plugins
                    .assets
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .observe(&task.owner, &session.id, &info.id)?;
            }
            return Ok(json!(snapshot(&task)));
        }
        return Ok(Value::Null);
    }
    let (id, action) = match request.method.as_str() {
        "screen.record.setAudio" => {
            let input: AudioInput =
                serde_json::from_value(request.params.clone()).map_err(|_| invalid())?;
            (input.task_id, Some(Action::Audio(input.tracks)))
        }
        "screen.record.setAnnotations" => {
            let input: AnnotationInput =
                serde_json::from_value(request.params.clone()).map_err(|_| invalid())?;
            (input.task_id, Some(Action::Annotations(input.annotations)))
        }
        "screen.record.setSelection" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase", deny_unknown_fields)]
            struct SelectionInput {
                task_id: String,
                selection: crate::plugins::screen::Selection,
            }
            let input: SelectionInput =
                serde_json::from_value(request.params.clone()).map_err(|_| invalid())?;
            let selected =
                crate::plugins::screen::selected(app, session, request, &input.selection)?;
            (input.task_id, Some(Action::Selection(selected)))
        }
        _ => {
            let input: Identifier =
                serde_json::from_value(request.params.clone()).map_err(|_| invalid())?;
            (input.task_id, None)
        }
    };
    if id.is_empty() || id.len() > 128 {
        return Err(invalid());
    }
    let found = task(app, &session.plugin_id, &id);
    if request.method == "screen.record.cancel"
        && found.as_ref().is_err_and(|error| error.code == "NOT_FOUND")
    {
        return Ok(Value::Null);
    }
    let task = found?;
    match request.method.as_str() {
        "screen.record.get" => {
            let _lifecycle = task
                .lifecycle
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            active(app, &task)?;
            if let Some(info) = task
                .result
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .as_ref()
            {
                app.state::<AppState>()
                    .plugins
                    .assets
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .observe(&task.owner, &session.id, &info.id)?;
            }
            Ok(json!(snapshot(&task)))
        }
        "screen.record.cancel" => {
            native_cancel(app, &task).await?;
            bridge::ensure_active(app, &session.id, request)?;
            Ok(Value::Null)
        }
        "screen.record.pause" => command(app, session, request, &task, Action::Pause).await,
        "screen.record.resume" => command(app, session, request, &task, Action::Resume).await,
        "screen.record.setAudio" => command(app, session, request, &task, action.unwrap()).await,
        "screen.record.setAnnotations" | "screen.record.setSelection" => {
            command(app, session, request, &task, action.unwrap()).await?;
            Ok(Value::Null)
        }
        "screen.record.stop" => stop(app, session, request, &task).await,
        _ => Err(invalid()),
    }
}
pub(crate) fn exported(app: &AppHandle, owner: &str, asset: &str) -> HostResult<()> {
    let tasks: Vec<_> = app
        .state::<AppState>()
        .plugins
        .record
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .entries
        .values()
        .filter(|task| task.owner == owner)
        .cloned()
        .collect();
    for task in tasks {
        let _lifecycle = task
            .lifecycle
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let next = snapshot(&task);
        if next.result_asset_id.as_deref() == Some(asset) {
            store::save(app, owner, &next, true)?;
            task.saved.store(true, Ordering::Release);
        }
    }
    crate::tray::refresh(app);
    Ok(())
}
fn blocks_quiescence(done: bool) -> bool {
    // 录制停止后结果已提交为持久资产并出现在历史中，不再依赖手动导出解除管理阻挡。
    !done
}
pub(crate) fn ensure_quiescent(app: &AppHandle, owner: Option<&str>) -> HostResult<()> {
    if owner.is_some() {
        recover_startup(app)?;
    }
    let state = app.state::<AppState>();
    let tasks = state
        .plugins
        .record
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if tasks.entries.values().any(|task| {
        owner.is_none_or(|owner| task.owner == owner) && blocks_quiescence(*task.done.borrow())
    }) {
        return Err(HostError::new(
            "CONFLICT",
            "请先结束当前录制，再管理插件或退出",
        ));
    }
    Ok(())
}
pub(crate) async fn force_clear_plugin(app: &AppHandle, owner: &str) {
    let tasks: Vec<_> = app
        .state::<AppState>()
        .plugins
        .record
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .entries
        .values()
        .filter(|task| task.owner == owner)
        .cloned()
        .collect();
    for task in tasks {
        if !*task.done.borrow() {
            let _ = native_cancel(app, &task).await;
        }
    }
    remove_data(app, owner);
}
pub(crate) fn remove_data(app: &AppHandle, owner: &str) {
    let state = app.state::<AppState>();
    let mut tasks = state
        .plugins
        .record
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let assets: Vec<_> = tasks
        .entries
        .values()
        .filter(|task| task.owner == owner)
        .filter_map(|task| snapshot(task).result_asset_id)
        .collect();
    tasks.entries.retain(|_, task| task.owner != owner);
    drop(tasks);
    store::remove_owner(app, owner);
    for id in assets {
        assets::collect(app, &id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn completed_history_result_does_not_block_plugin_stop_or_exit() {
        assert!(blocks_quiescence(false));
        assert!(!blocks_quiescence(true));
    }
    #[test]
    fn restored_result_remains_available_to_host_without_authorizing_new_capture() {
        let make = |state: &str, result: Option<&str>| {
            let snapshot: Snapshot = serde_json::from_value(json!({"taskId":"record-task-test","state":state,"elapsedMs":100,"byteSize":100,"format":"gif","systemAudio":{"enabled":false},"microphone":{"enabled":false},"resultAssetId":result})).unwrap();
            entry("org.sol.test".into(), snapshot, None, false, None)
        };
        record_permission(&make("completed", Some("asset-test")), &[]).unwrap();
        for state in [
            "starting",
            "recording",
            "paused",
            "finalizing",
            "failed",
            "cancelled",
        ] {
            let task = make(state, Some("asset-test"));
            assert_eq!(
                record_permission(&task, &[]).unwrap_err().code,
                "PERMISSION_DENIED"
            );
            record_permission(&task, &["screen:record".into()]).unwrap();
        }
        assert_eq!(
            record_permission(&make("completed", None), &[])
                .unwrap_err()
                .code,
            "PERMISSION_DENIED"
        );
    }
}

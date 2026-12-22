use super::{
    assets, bridge, images, screen,
    sessions::{self, Session},
};
use crate::{
    error::{HostError, HostResult},
    state::AppState,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tauri::{AppHandle, Manager};

mod stitch;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Snapshot {
    task_id: String,
    state: &'static str,
    captured_frames: u32,
    height: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    preview_data_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}
struct Task {
    owner: String,
    id: String,
    origin: Session,
    snapshot: Mutex<Snapshot>,
    cancelled: AtomicBool,
    stop: AtomicBool,
    running: AtomicBool,
    saved: AtomicBool,
    creator: bridge::Request,
    lifecycle: Mutex<()>,
    first: tokio::sync::watch::Sender<Option<HostResult<()>>>,
    changed: tokio::sync::watch::Sender<u64>,
    done: tokio::sync::watch::Sender<bool>,
    result: Mutex<Option<assets::Info>>,
}
#[derive(Default)]
pub(crate) struct Tasks {
    entries: HashMap<String, Arc<Task>>,
}

fn invalid() -> HostError {
    HostError::new("INVALID_ARGUMENT", "长图参数无效")
}
fn io(_: impl std::fmt::Display) -> HostError {
    HostError::new("IO_ERROR", "长图采集或保存失败")
}
fn task(app: &AppHandle, owner: &str, id: &str) -> HostResult<Arc<Task>> {
    let state = app.state::<AppState>();
    let tasks = state
        .plugins
        .scroll
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let task = tasks
        .entries
        .get(id)
        .ok_or_else(|| HostError::new("NOT_FOUND", "长图任务已结束或不存在"))?;
    if task.owner != owner {
        return Err(HostError::new("PERMISSION_DENIED", "长图任务不属于此插件"));
    }
    Ok(task.clone())
}
fn active(app: &AppHandle, task: &Task) -> HostResult<()> {
    if task.cancelled.load(Ordering::Acquire) {
        return Err(HostError::new("CANCELLED", "长图已取消"));
    }
    if !task.running.load(Ordering::Acquire) {
        bridge::ensure_active(app, &task.origin.id, &task.creator)?;
    }
    let plugin = super::installed(app, &task.owner)?;
    if !plugin.enabled
        || !plugin
            .permissions
            .iter()
            .any(|permission| permission == "screen:capture")
    {
        return Err(HostError::new("PERMISSION_DENIED", "长图授权已撤销"));
    }
    Ok(())
}
fn encode_preview(image: &image::RgbaImage) -> Option<String> {
    use base64::Engine as _;
    let (w, h) = image.dimensions();
    if w == 0 || h == 0 {
        return None;
    }
    let max_w = 480u32;
    let rgb = if w > max_w {
        let target_h = ((u64::from(h) * u64::from(max_w)) / u64::from(w)).max(1) as u32;
        let resized = image::imageops::resize(
            image,
            max_w,
            target_h,
            image::imageops::FilterType::Triangle,
        );
        image::DynamicImage::ImageRgba8(resized).to_rgb8()
    } else {
        image::DynamicImage::ImageRgba8(image.clone()).to_rgb8()
    };
    let mut buf = Vec::new();
    let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, 75);
    encoder.encode_image(&rgb).ok()?;
    let b64 = base64::engine::general_purpose::STANDARD.encode(&buf);
    Some(format!("data:image/jpeg;base64,{b64}"))
}

fn update(
    app: &AppHandle,
    task: &Task,
    state: &'static str,
    frames: u32,
    height: u32,
    preview: Option<String>,
    error: Option<String>,
) {
    let snapshot = {
        let mut snapshot = task
            .snapshot
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if task.cancelled.load(Ordering::Acquire) && state != "cancelled" {
            return;
        }
        snapshot.state = state;
        snapshot.captured_frames = frames;
        snapshot.height = height;
        if preview.is_some() {
            snapshot.preview_data_url = preview;
        }
        snapshot.error = error;
        snapshot.clone()
    };
    task.changed.send_modify(|revision| *revision += 1);
    let sessions: Vec<_> = app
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
    for session in sessions {
        sessions::event(app, &session, "scroll-progress", &json!(snapshot));
    }
}
fn cancel(app: &AppHandle, task: &Task) {
    let _lifecycle = task
        .lifecycle
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if !task.cancelled.swap(true, Ordering::AcqRel) {
        let snapshot = task
            .snapshot
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        update(
            app,
            task,
            "cancelled",
            snapshot.captured_frames,
            snapshot.height,
            None,
            None,
        );
        task.stop.store(true, Ordering::Release);
        task.running.store(true, Ordering::Release);
        task.result
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take();
        assets::revoke(app, &task.id);
    }
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Capture {
    selection: screen::Selection,
    mode: Mode,
    max_height: Option<u32>,
}
#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Mode {
    Auto,
    Manual,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Start {
    capture: Capture,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Identifier {
    task_id: String,
}

struct Creating {
    app: AppHandle,
    task: Arc<Task>,
    committed: bool,
}
impl Drop for Creating {
    fn drop(&mut self) {
        if !self.committed {
            cancel(&self.app, &self.task);
            self.app
                .state::<AppState>()
                .plugins
                .scroll
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .entries
                .remove(&self.task.id);
        }
    }
}

async fn start(app: &AppHandle, session: &Session, request: &bridge::Request) -> HostResult<Value> {
    if session.webview.is_none() {
        return Err(HostError::new("INVALID_CONTEXT", "长图采集需要 UI 会话"));
    }
    let input: Start = serde_json::from_value(request.params.clone()).map_err(|_| invalid())?;
    let job = images::job()?;
    let state = app.state::<AppState>();
    let mutation = state.plugins.mutation.lock().await;
    let selected = screen::selected(app, session, request, &input.capture.selection)?;
    let max_height = input
        .capture
        .max_height
        .unwrap_or(20000.min((32 * 1024 * 1024) / selected.rect.width));
    if max_height < selected.rect.height
        || selected.rect.height < 64
        || u64::from(max_height) * u64::from(selected.rect.width) > 32 * 1024 * 1024
    {
        return Err(HostError::new(
            "QUOTA_EXCEEDED",
            "长图高度或像素总量超出限制",
        ));
    }
    let id = super::id("scroll-task");
    let (first, mut readiness) = tokio::sync::watch::channel(None);
    let (changed, _) = tokio::sync::watch::channel(0);
    let (done, _) = tokio::sync::watch::channel(false);
    let task = Arc::new(Task {
        owner: session.plugin_id.clone(),
        id: id.clone(),
        origin: session.clone(),
        snapshot: Mutex::new(Snapshot {
            task_id: id,
            state: "capturing",
            captured_frames: 0,
            height: 0,
            preview_data_url: None,
            error: None,
        }),
        cancelled: AtomicBool::new(false),
        stop: AtomicBool::new(false),
        running: AtomicBool::new(false),
        saved: AtomicBool::new(false),
        creator: request.clone(),
        lifecycle: Mutex::new(()),
        first,
        changed,
        done,
        result: Mutex::new(None),
    });
    {
        let mut tasks = state
            .plugins
            .scroll
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        tasks.entries.retain(|_, entry| {
            entry.owner != session.plugin_id
                || !entry.done.borrow().to_owned()
                || !matches!(
                    entry
                        .snapshot
                        .lock()
                        .unwrap_or_else(|error| error.into_inner())
                        .state,
                    "cancelled" | "failed"
                )
        });
        if tasks
            .entries
            .values()
            .filter(|entry| entry.owner == session.plugin_id)
            .count()
            >= 32
        {
            return Err(HostError::new(
                "QUOTA_EXCEEDED",
                "插件长图任务超过 32 项，请先导出或取消结果",
            ));
        }
        tasks.entries.insert(task.id.clone(), task.clone());
    }
    let mut creating = Creating {
        app: app.clone(),
        task: task.clone(),
        committed: false,
    };
    let worker_app = app.clone();
    let worker_task = task.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let _job = job;
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            collect(
                &worker_app,
                &worker_task,
                selected,
                input.capture.mode,
                max_height,
            )
        }))
        .unwrap_or_else(|_| Err(io("worker")));
        if let Err(error) = result {
            worker_task.first.send_if_modified(|first| {
                if first.is_none() {
                    *first = Some(Err(error.clone()));
                    true
                } else {
                    false
                }
            });
            let snapshot = worker_task
                .snapshot
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .clone();
            if error.code == "CANCELLED" {
                cancel(&worker_app, &worker_task);
            } else {
                update(
                    &worker_app,
                    &worker_task,
                    "failed",
                    snapshot.captured_frames,
                    snapshot.height,
                    None,
                    Some(error.code),
                );
            }
        }
        worker_task.done.send_replace(true);
        worker_task.changed.send_modify(|revision| *revision += 1);
    });
    drop(mutation);
    let initial = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let result = readiness.borrow().clone();
            if let Some(result) = result {
                return result;
            }
            readiness.changed().await.map_err(io)?;
        }
    })
    .await
    .map_err(|_| HostError::new("TIMEOUT", "长图初始帧超时"))?;
    initial?;
    bridge::ensure_active(app, &session.id, request)?;
    let _mutation = state.plugins.mutation.lock().await;
    let _lifecycle = task
        .lifecycle
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    bridge::ensure_active(app, &session.id, request)?;
    active(app, &task)?;
    let plugin = super::installed(app, &session.plugin_id)?;
    {
        let sessions = state
            .plugins
            .sessions
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let current = sessions
            .entries
            .get(&session.id)
            .ok_or_else(|| HostError::new("INVALID_CONTEXT", "长图创建页面已关闭"))?;
        bridge::authorize(current, &plugin.permissions, request)?;
        let calls = state
            .plugins
            .calls
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        calls.check(&session.id, &request.request_id)?;
        task.running.store(true, Ordering::Release);
    }
    creating.committed = true;
    Ok(json!(
        task.snapshot
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    ))
}

fn hide_for_scroll(app: &AppHandle, task: &Task) -> HostResult<Option<screen::Hidden>> {
    // 透明 overlay 窗口自身已留空选区内部并启用鼠标穿透，长截图期间不隐藏主窗口或其它插件窗口。
    if task.origin.presentation == "overlay" {
        Ok(None)
    } else {
        Ok(Some(screen::Hidden::new(app, &task.origin)?))
    }
}

fn collect(
    app: &AppHandle,
    task: &Task,
    selected: screen::Selected,
    mode: Mode,
    max_height: u32,
) -> HostResult<()> {
    let (automatic, events, image) = {
        let _hidden = hide_for_scroll(app, task)?;
        let automatic = if matches!(mode, Mode::Auto) {
            Some(selected.automatic()?)
        } else {
            None
        };
        (
            automatic,
            selected.manual()?,
            selected.capture(|| active(app, task))?,
        )
    };
    let mut stitch = stitch::Stitcher::new(image, max_height)?;
    let initial_preview = encode_preview(&stitch.image);
    update(
        app,
        task,
        "capturing",
        1,
        stitch.image.height(),
        initial_preview,
        None,
    );
    task.first.send_replace(Some(Ok(())));
    while !task.running.load(Ordering::Acquire) {
        active(app, task)?;
        std::thread::sleep(Duration::from_millis(10));
    }
    let mut unchanged = 0;
    let mut limit = None;
    while !task.stop.load(Ordering::Acquire) {
        active(app, task)?;
        let changed = events.pending()?;
        if matches!(mode, Mode::Manual) && !changed {
            std::thread::sleep(Duration::from_millis(10));
            continue;
        }
        let _hidden = hide_for_scroll(app, task)?;
        if let Some(target) = &automatic {
            target.scroll()?;
        }
        let settle = Instant::now() + Duration::from_millis(250);
        while Instant::now() < settle {
            active(app, task)?;
            if task.stop.load(Ordering::Acquire) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        if task.stop.load(Ordering::Acquire) {
            break;
        }
        match stitch.append_tolerant(selected.capture(|| active(app, task))?) {
            Ok(true) => {
                unchanged = 0;
                let preview = encode_preview(&stitch.image);
                update(
                    app,
                    task,
                    "capturing",
                    stitch.frames,
                    stitch.image.height(),
                    preview,
                    None,
                );
            }
            Ok(false) => {
                unchanged += 1;
                if automatic.is_some() && unchanged >= 4 {
                    if stitch.frames == 1 {
                        return Err(HostError::new(
                            "TARGET_UNAVAILABLE",
                            "目标没有可滚动内容，请改用手动模式或普通截图",
                        ));
                    }
                    break;
                }
            }
            Err(error) if error.code == "QUOTA_EXCEEDED" => {
                limit = Some(error.code);
                break;
            }
            Err(error) if error.code == "PROVIDER_ERROR" => {
                // Skip transient unaligned frames (e.g. mid-smooth-scroll or fast wheel jump)
                // instead of aborting the user's entire long screenshot.
                unchanged += 1;
                if automatic.is_some() && unchanged >= 6 {
                    break;
                }
            }
            Err(error) => return Err(error),
        }
    }
    active(app, task)?;
    events.pending()?;
    update(
        app,
        task,
        "stitching",
        stitch.frames,
        stitch.image.height(),
        None,
        limit.clone(),
    );
    let bytes = images::encode(
        &image::DynamicImage::ImageRgba8(stitch.image.clone()),
        image::ImageFormat::Png,
    )?;
    std::fs::create_dir_all(assets::directory()).map_err(io)?;
    let temporary = assets::directory().join(super::id(".upload"));
    let result = (|| {
        std::fs::write(&temporary, bytes).map_err(io)?;
        let mut result = task
            .result
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        active(app, task)?;
        let info = assets::with_store(app, |store| {
            assets::import_file(
                store,
                &assets::directory(),
                &task.owner,
                &temporary,
                "image/png",
                Some(stitch.image.dimensions()),
            )
        })?;
        let granted = app
            .state::<AppState>()
            .plugins
            .assets
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .grant(&task.owner, &task.id, &info.id);
        if let Err(error) = granted {
            assets::collect(app, &info.id);
            return Err(error);
        }
        if let Err(error) = active(app, task) {
            assets::revoke(app, &task.id);
            return Err(error);
        }
        if let Err(error) = events.pending() {
            assets::revoke(app, &task.id);
            return Err(error);
        }
        *result = Some(info);
        Ok(())
    })();
    let _ = std::fs::remove_file(temporary);
    result?;
    update(
        app,
        task,
        "completed",
        stitch.frames,
        stitch.image.height(),
        None,
        limit,
    );
    Ok(())
}

async fn finish(
    app: &AppHandle,
    session: &Session,
    request: &bridge::Request,
    task: &Task,
) -> HostResult<Value> {
    active(app, task)?;
    task.stop.store(true, Ordering::Release);
    let mut changed = task.changed.subscribe();
    tokio::time::timeout(Duration::from_secs(30),async {
        loop {
            bridge::ensure_active(app,&session.id,request)?;
            let snapshot = task.snapshot.lock().unwrap_or_else(|error| error.into_inner()).clone();
            match snapshot.state {
                "completed" => return Ok(()),
                "cancelled" => return Err(HostError::new("CANCELLED","长图已取消")),
                "failed" => return Err(HostError::new(snapshot.error.unwrap_or_else(|| "IO_ERROR".into()),"长图采集失败，请重新选择目标")),
                _ => {}
            }
            tokio::select! { result = changed.changed() => { result.map_err(io)?; }, _ = tokio::time::sleep(Duration::from_millis(25)) => {} }
        }
    }).await.map_err(|_|HostError::new("TIMEOUT","长图封装超时，任务结果仍被保留"))??;
    let state = app.state::<AppState>();
    let _mutation = state.plugins.mutation.lock().await;
    bridge::ensure_active(app, &session.id, request)?;
    let _lifecycle = task
        .lifecycle
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    active(app, task)?;
    let result = task
        .result
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let info = result
        .as_ref()
        .ok_or_else(|| HostError::new("NOT_FOUND", "长图结果已释放"))?;
    state
        .plugins
        .assets
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .observe(&task.owner, &session.id, &info.id)?;
    Ok(
        json!({"kind":"image","assetId":info.id,"mimeType":info.mime_type,"width":info.width,"height":info.height}),
    )
}

pub(super) async fn execute(
    app: &AppHandle,
    session: &Session,
    request: &bridge::Request,
) -> HostResult<Value> {
    if request.method == "screen.scroll.start" {
        return start(app, session, request).await;
    }
    let input: Identifier =
        serde_json::from_value(request.params.clone()).map_err(|_| invalid())?;
    if input.task_id.is_empty() || input.task_id.len() > 128 {
        return Err(invalid());
    }
    let found = task(app, &session.plugin_id, &input.task_id);
    if request.method == "screen.scroll.cancel"
        && found.as_ref().is_err_and(|error| error.code == "NOT_FOUND")
    {
        return Ok(Value::Null);
    }
    let task = found?;
    match request.method.as_str() {
        "screen.scroll.get" => Ok(json!(
            task.snapshot
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .clone()
        )),
        "screen.scroll.cancel" => {
            cancel(app, &task);
            Ok(Value::Null)
        }
        "screen.scroll.finish" => finish(app, session, request, &task).await,
        _ => Err(invalid()),
    }
}

pub(super) fn exported(app: &AppHandle, owner: &str, asset: &str) {
    let tasks: Vec<_> = app
        .state::<AppState>()
        .plugins
        .scroll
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
        if task
            .result
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .as_ref()
            .is_some_and(|info| info.id == asset)
        {
            task.saved.store(true, Ordering::Release);
        }
    }
}
pub(crate) fn ensure_quiescent(app: &AppHandle, owner: Option<&str>) -> HostResult<()> {
    let state = app.state::<AppState>();
    let tasks: Vec<_> = state
        .plugins
        .scroll
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .entries
        .values()
        .filter(|task| owner.is_none_or(|owner| task.owner == owner))
        .cloned()
        .collect();
    if tasks.iter().any(|task| {
        !*task.done.borrow()
            || (!task.saved.load(Ordering::Acquire)
                && !matches!(
                    task.snapshot
                        .lock()
                        .unwrap_or_else(|error| error.into_inner())
                        .state,
                    "failed" | "cancelled"
                ))
    }) {
        return Err(HostError::new(
            "CONFLICT",
            "请先停止并保存或取消长图任务，再管理插件或退出",
        ));
    }
    Ok(())
}
pub(super) fn remove_plugin(app: &AppHandle, owner: &str) {
    let state = app.state::<AppState>();
    let tasks: Vec<_> = state
        .plugins
        .scroll
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .entries
        .values()
        .filter(|task| task.owner == owner)
        .cloned()
        .collect();
    for task in tasks {
        cancel(app, &task);
        state
            .plugins
            .scroll
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .entries
            .remove(&task.id);
    }
}

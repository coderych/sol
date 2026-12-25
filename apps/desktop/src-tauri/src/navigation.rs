//! 主窗口导航状态机。
//!
//! 前端只负责渲染当前帧；视图栈、隐藏来源与返回目标都由这里决定，避免多处
//! 各自维护 `resume`/`origin` 造成时序不一致。
//!
//! - 页面内打开保留来路；快捷键切换工具只保留设置来路；重复页面不入栈。
//! - 内嵌插件的 ESC 和标题栏返回：无来路时隐藏，有来路时按停留时长决定退栈或隐藏。
//! - 主快捷键/失焦隐藏为“暂存”，再次主快捷键恢复当前帧；ESC、插件快捷键和
//!   显式关闭为“丢弃”，再次主快捷键回到搜索。

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use tauri::{AppHandle, Emitter, Manager};

use crate::error::{HostError, HostResult, WINDOW_FAILED};
use crate::plugins::sessions::{self, Session};
use crate::state::AppState;
use crate::window;

const MAIN: &str = window::MAIN_LABEL;
const SETTINGS: &str = window::SETTINGS_LABEL;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Frame {
    Search,
    Settings,
    Plugin(String),
}

impl Frame {
    fn plugin_id(&self) -> Option<&str> {
        match self {
            Self::Plugin(id) => Some(id),
            _ => None,
        }
    }
}

/// 主窗口隐藏后，下一次主快捷键应该如何恢复。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HideKind {
    /// ESC、插件快捷键、显式关闭：丢弃上下文，下次唤起回到搜索。
    Dismissed,
    /// 主快捷键、失焦：暂存当前帧，下次唤起恢复；自动返回计时到后仍回搜索。
    Stashed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenTrigger {
    Launcher,
    Shortcut,
    Programmatic,
}

impl OpenTrigger {
    fn from_trigger(value: Option<&str>) -> Self {
        match value {
            Some("launcher") => Self::Launcher,
            Some("shortcut") => Self::Shortcut,
            _ => Self::Programmatic,
        }
    }
}

#[derive(Debug)]
pub struct NavState {
    frames: Vec<Frame>,
    hidden: Option<HideKind>,
    /// 直接唤起的插件若来自分离设置窗口，返回时聚焦该窗口而不是渲染内嵌设置。
    back_focus: Option<String>,
    generation: u64,
    entered_at: Instant,
}

impl Default for NavState {
    fn default() -> Self {
        Self {
            frames: vec![Frame::Search],
            hidden: None,
            back_focus: None,
            generation: 0,
            entered_at: Instant::now(),
        }
    }
}

impl NavState {
    fn top(&self) -> &Frame {
        self.frames.last().unwrap_or(&Frame::Search)
    }

    pub(crate) fn active_plugin_id(&self) -> Option<&str> {
        if self.hidden.is_some() {
            return None;
        }
        self.top().plugin_id()
    }

    #[cfg(test)]
    pub(crate) fn set_frames_for_test(&mut self, frames: Vec<Frame>, hidden: Option<HideKind>) {
        self.frames = frames;
        self.hidden = hidden;
    }

    fn reset_to_search(&mut self) {
        self.frames = vec![Frame::Search];
        self.back_focus = None;
    }

    fn bump(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.entered_at = Instant::now();
    }

    fn return_hides(&self, seconds: i64) -> bool {
        seconds >= 0 && self.entered_at.elapsed().as_secs() >= seconds as u64
    }

    fn open_plugin(
        &mut self,
        session_id: &str,
        trigger: OpenTrigger,
        main_active: bool,
        settings_focused: bool,
    ) {
        self.frames = plugin_frames(&self.frames, session_id, trigger, main_active);
        if !main_active || (trigger == OpenTrigger::Shortcut && self.frames.len() == 1) {
            self.back_focus =
                (trigger == OpenTrigger::Shortcut && settings_focused).then(|| SETTINGS.to_owned());
        }
        self.hidden = None;
        self.bump();
    }

    fn back(&mut self) -> BackTarget {
        let target = back_target(&self.frames, self.back_focus.as_deref());
        match &target {
            BackTarget::Frame(_) => {
                self.frames.pop();
            }
            BackTarget::FocusSettings | BackTarget::Hide => self.reset_to_search(),
        }
        self.bump();
        target
    }

    fn hide(&mut self, kind: HideKind) {
        self.hidden = Some(kind);
        if kind == HideKind::Dismissed {
            self.reset_to_search();
        }
        self.bump();
    }

    fn restore(&mut self) -> Option<HideKind> {
        let hidden = self.hidden.take();
        if let Some(kind) = hidden {
            self.frames = restore_frames(&self.frames, kind, self.back_focus.as_deref());
        }
        self.bump();
        hidden
    }
}

fn page_frames(current: &[Frame], frame: Frame) -> Vec<Frame> {
    if let Some(index) = current.iter().position(|entry| entry == &frame) {
        return current[..=index].to_vec();
    }
    let mut frames = current.to_vec();
    frames.push(frame);
    frames
}

/// 打开嵌入插件后的视图栈。
pub fn plugin_frames(
    current: &[Frame],
    session_id: &str,
    trigger: OpenTrigger,
    main_active: bool,
) -> Vec<Frame> {
    let frame = Frame::Plugin(session_id.to_owned());
    if !main_active {
        return vec![frame];
    }
    match trigger {
        OpenTrigger::Launcher | OpenTrigger::Programmatic => page_frames(current, frame),
        // 快捷键切换工具，不把之前的工具当作返回页。
        OpenTrigger::Shortcut => {
            if let Some(index) = current.iter().rposition(|entry| entry == &Frame::Settings) {
                page_frames(&current[..=index], frame)
            } else {
                vec![frame]
            }
        }
    }
}

/// 主窗口隐藏后再次唤起时的视图栈。
pub fn restore_frames(current: &[Frame], hidden: HideKind, back_focus: Option<&str>) -> Vec<Frame> {
    if hidden == HideKind::Dismissed {
        return vec![Frame::Search];
    }
    let mut frames = current.to_vec();
    if back_focus.is_none()
        && frames.len() == 1
        && frames
            .first()
            .is_some_and(|frame| matches!(frame, Frame::Plugin(_)))
    {
        // 直接唤起的插件被主快捷键暂存后恢复：搜索成为来路，ESC 回到搜索。
        frames.insert(0, Frame::Search);
    }
    frames
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BackTarget {
    Frame(Frame),
    FocusSettings,
    Hide,
}

/// ESC 在主窗口内的退栈目标。
pub fn back_target(current: &[Frame], back_focus: Option<&str>) -> BackTarget {
    if current.len() > 1 {
        return BackTarget::Frame(current[current.len() - 2].clone());
    }
    if back_focus.is_some() {
        BackTarget::FocusSettings
    } else {
        BackTarget::Hide
    }
}

/// 内嵌设置页 ESC：退栈；栈底（搜索）不应被弹出。
pub fn settings_back_frame(current: &[Frame]) -> Option<Frame> {
    (current.len() > 1).then(|| current[current.len() - 2].clone())
}

fn main_visible<R: tauri::Runtime>(app: &AppHandle<R>) -> bool {
    app.get_window(MAIN)
        .is_some_and(|window| window.is_visible().unwrap_or(false))
}

fn main_focused<R: tauri::Runtime>(app: &AppHandle<R>) -> bool {
    app.get_window(MAIN).is_some_and(|window| {
        window::is_focused(&window) || crate::plugins::confirm::is_focused_for_owner(app, MAIN)
    })
}

fn main_minimized<R: tauri::Runtime>(app: &AppHandle<R>) -> bool {
    app.get_window(MAIN)
        .is_some_and(|window| window.is_minimized().unwrap_or(false))
}

fn hide_frame<R: tauri::Runtime>(app: &AppHandle<R>, frame: &Frame) {
    if let Some(id) = frame.plugin_id() {
        sessions::hide_embedded_session(app, id);
    }
}

fn emit_search<R: tauri::Runtime>(app: &AppHandle<R>) {
    let _ = app.emit_to(MAIN, "nav:search", ());
}

fn emit_settings<R: tauri::Runtime>(app: &AppHandle<R>, section: Option<&str>) {
    if let Some(section) = section {
        let _ = app.emit_to(MAIN, "nav:settings-section", section);
    } else {
        let _ = app.emit_to(MAIN, "nav:settings", ());
    }
}

fn emit_plugin(app: &AppHandle, session: &Session) -> HostResult<()> {
    let info = sessions::info(app, session)?;
    app.emit_to(MAIN, "nav:plugin", info)
        .map_err(|_| HostError::new(WINDOW_FAILED, "插件导航失败"))
}

fn render_frame(app: &AppHandle, frame: &Frame) -> HostResult<()> {
    match frame {
        Frame::Search => {
            emit_search(app);
            sessions::focus_main_webview(app);
            Ok(())
        }
        Frame::Settings => {
            emit_settings(app, None);
            sessions::focus_main_webview(app);
            Ok(())
        }
        Frame::Plugin(id) => {
            let session = sessions::get(app, id)?;
            emit_plugin(app, &session)?;
            sessions::present(app, &session)?;
            Ok(())
        }
    }
}

fn detached_settings_focused(app: &AppHandle) -> bool {
    app.state::<AppState>()
        .settings_detached
        .load(Ordering::SeqCst)
        && app.get_window(SETTINGS).is_some_and(|window| {
            window.is_visible().unwrap_or(false) && window::is_focused(&window)
        })
}

fn return_delay(value: &str) -> Option<u64> {
    match value {
        "immediate" => Some(0),
        "30s" => Some(30_000),
        "1m" => Some(60_000),
        "3m" => Some(180_000),
        "5m" => Some(300_000),
        "10m" => Some(600_000),
        "never" => None,
        _ => Some(180_000),
    }
}

fn auto_return_delay<R: tauri::Runtime>(app: &AppHandle<R>) -> Option<u64> {
    let state = app.state::<AppState>();
    let settings = state
        .settings
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    return_delay(&settings.value.return_to_search)
}

fn schedule_auto_return<R: tauri::Runtime + 'static>(app: &AppHandle<R>, generation: u64) {
    let Some(delay) = auto_return_delay(app) else {
        return;
    };
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        if delay > 0 {
            tokio::time::sleep(Duration::from_millis(delay)).await;
        }
        reset_hidden_to_search(&handle, generation);
    });
}

/// 定时器更新导航状态、隐藏嵌入内容并通知前端卸载插件面板。
fn reset_hidden_to_search<R: tauri::Runtime>(app: &AppHandle<R>, generation: u64) {
    let old_top = {
        let state = app.state::<AppState>();
        let mut nav = state.nav.lock().unwrap_or_else(|error| error.into_inner());
        if nav.generation != generation
            || nav.hidden.is_none()
            || matches!(nav.top(), Frame::Search)
        {
            return;
        }
        let old_top = nav.top().clone();
        nav.reset_to_search();
        nav.hidden = Some(HideKind::Dismissed);
        old_top
    };
    hide_frame(app, &old_top);
    let _ = app.emit_to(MAIN, "nav:search", ());
}

fn mark_hidden<R: tauri::Runtime>(app: &AppHandle<R>, kind: HideKind) -> (Frame, u64, bool) {
    let state = app.state::<AppState>();
    let mut nav = state.nav.lock().unwrap_or_else(|error| error.into_inner());
    let old_top = nav.top().clone();
    nav.hide(kind);
    let generation = nav.generation;
    let schedule = kind == HideKind::Stashed && !matches!(old_top, Frame::Search);
    (old_top, generation, schedule)
}

/// 隐藏主窗口并记录恢复方式。
pub fn hide_main<R: tauri::Runtime + 'static>(app: &AppHandle<R>, kind: HideKind) {
    let (old_top, generation, schedule) = mark_hidden(app, kind);
    if kind == HideKind::Dismissed {
        hide_frame(app, &old_top);
    }
    window::hide_main_now(app);
    if kind == HideKind::Dismissed && old_top != Frame::Search {
        emit_search(app);
    }
    if schedule {
        schedule_auto_return(app, generation);
    }
}

/// 回贴流程收起主页后失败：立即恢复同一个插件页，让插件显示失败原因与手动粘贴提示。
pub fn restore_plugin_after_hide(app: &AppHandle, session_id: &str) {
    let plugin = Frame::Plugin(session_id.to_owned());
    {
        let state = app.state::<AppState>();
        let mut nav = state.nav.lock().unwrap_or_else(|error| error.into_inner());
        // hide(Dismissed) 已把视图栈重置为搜索；这里把插件页放回搜索之上。
        nav.frames = vec![Frame::Search, plugin.clone()];
        nav.hidden = None;
        nav.bump();
    }
    window::show_main(app);
    if let Err(error) = render_frame(app, &plugin) {
        log::warn!("恢复回贴前的插件页失败：{}", error.message);
    }
}

/// 主快捷键/托盘唤起：暂存则恢复，丢弃则回到搜索。
pub fn show_main_from_hotkey(app: &AppHandle) {
    let (hidden, frames) = {
        let state = app.state::<AppState>();
        let mut nav = state.nav.lock().unwrap_or_else(|error| error.into_inner());
        let hidden = nav.restore();
        (hidden, nav.frames.clone())
    };
    if hidden.is_none() {
        window::show_main(app);
        return;
    }
    let top = frames.last().cloned().unwrap_or(Frame::Search);
    match &top {
        Frame::Search => emit_search(app),
        Frame::Settings => emit_settings(app, None),
        Frame::Plugin(id) => {
            if let Ok(session) = sessions::get(app, id) {
                let _ = emit_plugin(app, &session);
            } else {
                {
                    let state = app.state::<AppState>();
                    let mut nav = state.nav.lock().unwrap_or_else(|error| error.into_inner());
                    nav.reset_to_search();
                }
                emit_search(app);
                window::show_main(app);
                return;
            }
        }
    }
    window::show_main(app);
    if let Frame::Plugin(id) = &top
        && let Ok(session) = sessions::get(app, id)
    {
        let _ = sessions::present(app, &session);
    }
}

pub fn toggle_main(app: &AppHandle) {
    let should_hide = app.get_window(MAIN).is_some_and(|window| {
        window::window_should_hide(
            window.is_visible().unwrap_or(false),
            window::is_focused(&window) || crate::plugins::confirm::is_focused_for_owner(app, MAIN),
            window.is_minimized().unwrap_or(false),
        )
    });
    if should_hide {
        hide_main(app, HideKind::Stashed);
    } else {
        show_main_from_hotkey(app);
    }
}

/// 重置到搜索并保持主窗口可见。
pub fn show_search<R: tauri::Runtime>(app: &AppHandle<R>, query: Option<String>) {
    let old_top = {
        let state = app.state::<AppState>();
        let mut nav = state.nav.lock().unwrap_or_else(|error| error.into_inner());
        let old_top = nav.top().clone();
        nav.reset_to_search();
        nav.hidden = None;
        nav.bump();
        old_top
    };
    hide_frame(app, &old_top);
    window::show_main(app);
    emit_search(app);
    if let Some(query) = query {
        let _ = app.emit_to(MAIN, "quick:search", query);
    }
}

pub fn toggle_search<R: tauri::Runtime>(app: &AppHandle<R>, query: Option<String>) {
    if main_visible(app) && main_focused(app) && !main_minimized(app) {
        hide_main(app, HideKind::Dismissed);
    } else {
        show_search(app, query);
    }
}

pub(crate) fn open_settings_embedded<R: tauri::Runtime>(
    app: &AppHandle<R>,
    section: Option<&str>,
) -> HostResult<()> {
    let old_top = {
        let state = app.state::<AppState>();
        let mut nav = state.nav.lock().unwrap_or_else(|error| error.into_inner());
        let old_top = nav.top().clone();
        // 从隐藏状态显式打开设置时丢弃旧上下文：设置不是一个可回退到旧插件的层级。
        if nav.hidden.is_some() {
            nav.reset_to_search();
        }
        nav.frames = page_frames(&nav.frames, Frame::Settings);
        nav.hidden = None;
        nav.bump();
        old_top
    };
    if old_top != Frame::Settings {
        hide_frame(app, &old_top);
    }
    window::show_main(app);
    emit_settings(app, section);
    Ok(())
}

pub fn toggle_settings(app: &AppHandle) -> HostResult<()> {
    if app
        .state::<AppState>()
        .settings_detached
        .load(Ordering::SeqCst)
    {
        return window::toggle_detached_settings(app);
    }
    let top_is_settings = matches!(
        app.state::<AppState>()
            .nav
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .top(),
        Frame::Settings
    );
    if top_is_settings && main_visible(app) && main_focused(app) && !main_minimized(app) {
        hide_main(app, HideKind::Dismissed);
        Ok(())
    } else {
        window::show_settings(app)
    }
}

/// 分离设置窗口打开后，主窗口回到搜索并隐藏；下次唤起不会恢复旧插件。
pub fn detached_settings_opened<R: tauri::Runtime>(app: &AppHandle<R>) {
    let old_top = {
        let state = app.state::<AppState>();
        let mut nav = state.nav.lock().unwrap_or_else(|error| error.into_inner());
        let old_top = nav.top().clone();
        nav.reset_to_search();
        nav.hidden = Some(HideKind::Dismissed);
        nav.bump();
        old_top
    };
    hide_frame(app, &old_top);
    emit_search(app);
}

/// 分离设置收回主窗口后，从搜索进入设置视图。
pub fn settings_attached<R: tauri::Runtime>(app: &AppHandle<R>) {
    let state = app.state::<AppState>();
    let mut nav = state.nav.lock().unwrap_or_else(|error| error.into_inner());
    nav.frames = vec![Frame::Search, Frame::Settings];
    nav.hidden = None;
    nav.back_focus = None;
    nav.bump();
}

/// 插件从内嵌迁移到分离窗口后，主窗口重置为搜索。
pub fn plugin_detached<R: tauri::Runtime>(app: &AppHandle<R>) {
    let top = {
        let state = app.state::<AppState>();
        let mut nav = state.nav.lock().unwrap_or_else(|error| error.into_inner());
        let top = nav.top().clone();
        nav.reset_to_search();
        nav.hidden = Some(HideKind::Dismissed);
        nav.bump();
        top
    };
    // 内容 WebView 已迁到分离窗口；只重置状态，不能按内嵌视图再隐藏。
    if !matches!(top, Frame::Plugin(_)) {
        hide_frame(app, &top);
    }
    emit_search(app);
    window::hide_main_silently(app);
}

/// 插件从分离窗口收回主窗口：搜索作为来路，ESC 回到搜索。
pub fn plugin_attached(app: &AppHandle, session: &Session) -> HostResult<()> {
    {
        let state = app.state::<AppState>();
        let mut nav = state.nav.lock().unwrap_or_else(|error| error.into_inner());
        nav.frames = vec![Frame::Search, Frame::Plugin(session.id.clone())];
        nav.hidden = None;
        nav.back_focus = None;
        nav.bump();
    }
    emit_plugin(app, session)?;
    window::show_main(app);
    sessions::present(app, session)
}

/// 打开/恢复嵌入插件。`trigger` 决定来路如何入栈。
pub fn show_embedded(app: &AppHandle, session: &Session, trigger: Option<&str>) -> HostResult<()> {
    if session.window != MAIN {
        return sessions::present(app, session);
    }
    if trigger != Some("launcher") {
        sessions::clear_launcher_return(app, &session.id);
    }
    let trigger = OpenTrigger::from_trigger(trigger);
    let active = main_visible(app)
        && !main_minimized(app)
        && (trigger != OpenTrigger::Shortcut || main_focused(app));
    let settings_focused = detached_settings_focused(app);
    let old_top = {
        let state = app.state::<AppState>();
        let mut nav = state.nav.lock().unwrap_or_else(|error| error.into_inner());
        let old_top = nav.top().clone();
        nav.open_plugin(&session.id, trigger, active, settings_focused);
        old_top
    };
    if old_top != Frame::Plugin(session.id.clone()) {
        hide_frame(app, &old_top);
    }
    emit_plugin(app, session)?;
    // 已显示的主窗口只切视图，不再触发一次 window:shown，避免搜索态按“重新唤起”清空查询。
    if !main_visible(app) || main_minimized(app) {
        window::show_main(app);
    }
    sessions::present(app, session)
}

/// 快捷动作中的插件快捷键：显示中则隐藏，否则打开/恢复。
pub fn toggle_plugin_command(app: &AppHandle, command_id: &str) -> bool {
    let embedded = sessions::embedded_session(app, command_id);
    if let Some(session) = embedded {
        let top_is_plugin = {
            let state = app.state::<AppState>();
            let nav = state.nav.lock().unwrap_or_else(|error| error.into_inner());
            nav.top() == &Frame::Plugin(session.id.clone())
        };
        if top_is_plugin && main_visible(app) && main_focused(app) && !main_minimized(app) {
            hide_main(app, HideKind::Dismissed);
            return true;
        }
        let _ = show_embedded(app, &session, Some("shortcut"));
        return true;
    }
    sessions::toggle_quick_window(app, command_id)
}

/// 分离窗口接管前台时是否收起启动器：快捷键直接切换分离窗口时设置页保持可见。
pub fn closes_launcher_for_detached(trigger: &str, top: &Frame) -> bool {
    trigger == "launcher" || (trigger == "shortcut" && top != &Frame::Settings)
}

/// 分离窗口接管前台时收起搜索态启动器；设置页作为来路时保持可见。
pub fn hide_launcher_for_detached<R: tauri::Runtime>(app: &AppHandle<R>, trigger: &str) {
    if !main_visible(app) {
        return;
    }
    let old_top = {
        let state = app.state::<AppState>();
        let mut nav = state.nav.lock().unwrap_or_else(|error| error.into_inner());
        let top = nav.top().clone();
        if !closes_launcher_for_detached(trigger, &top) {
            return;
        }
        nav.reset_to_search();
        nav.hidden = Some(HideKind::Dismissed);
        nav.bump();
        top
    };
    hide_frame(app, &old_top);
    window::hide_main_silently(app);
    if old_top != Frame::Search {
        emit_search(app);
    }
}

pub(crate) fn is_active_embedded<R: tauri::Runtime>(app: &AppHandle<R>, session_id: &str) -> bool {
    let state = app.state::<AppState>();
    let nav = state.nav.lock().unwrap_or_else(|error| error.into_inner());
    nav.hidden.is_none() && nav.top().plugin_id() == Some(session_id)
}

/// 内嵌插件按 Esc 或点击标题栏返回时的目标：无来路或停留超时均隐藏主窗口。
fn embedded_back_action(nav: &NavState, seconds: i64) -> BackTarget {
    if nav.return_hides(seconds) {
        return BackTarget::Hide;
    }
    back_target(&nav.frames, nav.back_focus.as_deref())
}

/// Esc 和标题栏返回：无来路直接隐藏，有来路时按停留时长决定退栈或隐藏；显式关闭和任务完成仍独立处理。
pub(crate) fn back_embedded(app: &AppHandle, session: &Session) -> HostResult<()> {
    if !is_active_embedded(app, &session.id) {
        return Ok(());
    }
    let recent_query = sessions::take_recent_launcher_return(app, session);
    let target = {
        let state = app.state::<AppState>();
        let seconds = state
            .settings
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .value
            .plugin_return_seconds;
        let mut nav = state.nav.lock().unwrap_or_else(|error| error.into_inner());
        if nav.hidden.is_some() || nav.top().plugin_id() != Some(session.id.as_str()) {
            return Ok(());
        }
        match embedded_back_action(&nav, seconds) {
            BackTarget::Hide => {
                drop(nav);
                hide_main(app, HideKind::Dismissed);
                return Ok(());
            }
            BackTarget::FocusSettings => {
                drop(nav);
                hide_main(app, HideKind::Dismissed);
                let _ = window::open_settings(app);
                return Ok(());
            }
            BackTarget::Frame(_) => nav.back(),
        }
    };
    hide_frame(app, &Frame::Plugin(session.id.clone()));
    if let BackTarget::Frame(frame) = target {
        let returned_to_search = frame == Frame::Search;
        if let Err(error) = render_frame(app, &frame) {
            log::warn!("插件返回失败：{}", error.message);
            show_search(app, None);
        }
        if returned_to_search && let Some(query) = recent_query {
            let _ = app.emit_to(MAIN, "quick:search", query);
        }
    }
    Ok(())
}

/// 内嵌设置页 ESC：退栈到上一帧。
pub fn escape_settings(app: &AppHandle) {
    let target = {
        let state = app.state::<AppState>();
        let mut nav = state.nav.lock().unwrap_or_else(|error| error.into_inner());
        if nav.hidden.is_some() || nav.top() != &Frame::Settings {
            return;
        }
        let target = settings_back_frame(&nav.frames);
        if target.is_some() {
            nav.back();
        } else {
            nav.reset_to_search();
        }
        target.unwrap_or(Frame::Search)
    };
    if target == Frame::Search {
        emit_search(app);
        sessions::focus_main_webview(app);
        return;
    }
    if let Err(error) = render_frame(app, &target) {
        log::warn!("设置返回失败：{}", error.message);
        show_search(app, None);
    }
}

/// 显式关闭/完成后返回搜索，保留会话供保活回收。
pub fn return_to_search<R: tauri::Runtime>(app: &AppHandle<R>) {
    let old_top = {
        let state = app.state::<AppState>();
        let mut nav = state.nav.lock().unwrap_or_else(|error| error.into_inner());
        let old_top = nav.top().clone();
        nav.reset_to_search();
        nav.hidden = if main_visible(app) {
            None
        } else {
            Some(HideKind::Dismissed)
        };
        nav.bump();
        old_top
    };
    hide_frame(app, &old_top);
    emit_search(app);
    if main_visible(app) {
        sessions::focus_main_webview(app);
    }
}

/// 会话销毁后清理导航栈；当前页面被移除时沿来路返回。
pub fn session_removed(app: &AppHandle, session_id: &str) {
    let target = {
        let state = app.state::<AppState>();
        let mut nav = state.nav.lock().unwrap_or_else(|error| error.into_inner());
        let top = nav.top() == &Frame::Plugin(session_id.to_owned());
        let target = top.then(|| nav.back());
        nav.frames
            .retain(|frame| !matches!(frame, Frame::Plugin(id) if id.as_str() == session_id));
        if nav.frames.is_empty() {
            nav.reset_to_search();
        }
        target
    };
    if !main_visible(app) {
        return;
    }
    match target {
        Some(BackTarget::Frame(frame)) => {
            if render_frame(app, &frame).is_err() {
                show_search(app, None);
            }
        }
        Some(BackTarget::FocusSettings) => {
            hide_main(app, HideKind::Dismissed);
            let _ = window::open_settings(app);
        }
        Some(BackTarget::Hide) => hide_main(app, HideKind::Dismissed),
        None => {}
    }
}

#[tauri::command]
pub async fn window_escape(app: AppHandle, webview: tauri::Webview) -> HostResult<()> {
    match webview.window().label() {
        MAIN => {
            // 非抢焦选区下，漏到主窗口的 Esc 仍应交给选区处理。
            if let Some(overlay) = sessions::active_selection_overlay(&app) {
                sessions::escape_selection(&app, &overlay);
                return Ok(());
            }
            let top = app
                .state::<AppState>()
                .nav
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .top()
                .clone();
            match top {
                Frame::Search => {
                    hide_main(&app, HideKind::Dismissed);
                    Ok(())
                }
                Frame::Settings => {
                    escape_settings(&app);
                    Ok(())
                }
                Frame::Plugin(id) => {
                    let session = sessions::get(&app, &id)?;
                    sessions::request_close(&app, &session, None, true, "returned").await
                }
            }
        }
        SETTINGS => {
            let window = app
                .get_window(SETTINGS)
                .ok_or_else(|| HostError::new(WINDOW_FAILED, "设置窗口不存在"))?;
            window
                .minimize()
                .map_err(|_| HostError::new(WINDOW_FAILED, "最小化窗口失败"))?;
            Ok(())
        }
        _ => Ok(()),
    }
}

#[tauri::command]
pub fn window_search(app: AppHandle, webview: tauri::Webview) -> HostResult<()> {
    if webview.window().label() != MAIN {
        return Err(HostError::new(WINDOW_FAILED, "仅主窗口可以返回搜索"));
    }
    show_search(&app, None);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plugin(id: &str) -> Frame {
        Frame::Plugin(id.to_owned())
    }

    #[test]
    fn search_settings_clipboard_escape_walks_back_one_level_at_a_time() {
        // 搜索 → 设置 → 剪贴板快捷键（设置作为来路）。
        let frames = vec![Frame::Search, Frame::Settings];
        let frames = plugin_frames(&frames, "clip", OpenTrigger::Shortcut, true);
        assert_eq!(frames, vec![Frame::Search, Frame::Settings, plugin("clip")]);
        assert_eq!(
            back_target(&frames, None),
            BackTarget::Frame(Frame::Settings)
        );
        let frames = vec![Frame::Search, Frame::Settings];
        assert_eq!(back_target(&frames, None), BackTarget::Frame(Frame::Search));
        assert_eq!(back_target(&[Frame::Search], None), BackTarget::Hide);
    }

    #[test]
    fn direct_shortcut_has_no_parent_frame() {
        let frames = plugin_frames(&[Frame::Search], "clip", OpenTrigger::Shortcut, true);
        assert_eq!(frames, vec![plugin("clip")]);
        assert_eq!(back_target(&frames, None), BackTarget::Hide);
        let frames = plugin_frames(&[Frame::Search], "clip", OpenTrigger::Shortcut, false);
        assert_eq!(frames, vec![plugin("clip")]);
        assert_eq!(back_target(&frames, None), BackTarget::Hide);
    }

    #[test]
    fn direct_shortcut_plugin_escape_hides_regardless_of_return_seconds() {
        for main_active in [false, true] {
            let mut nav = NavState::default();
            nav.open_plugin("clip", OpenTrigger::Shortcut, main_active, false);
            assert_eq!(nav.frames, vec![plugin("clip")]);
            assert_eq!(embedded_back_action(&nav, 30), BackTarget::Hide);
            assert_eq!(embedded_back_action(&nav, -1), BackTarget::Hide);
            assert_eq!(embedded_back_action(&nav, 0), BackTarget::Hide);
        }

        let mut launcher = NavState::default();
        launcher.open_plugin("clip", OpenTrigger::Launcher, true, false);
        assert_eq!(
            embedded_back_action(&launcher, 30),
            BackTarget::Frame(Frame::Search)
        );
        assert_eq!(
            embedded_back_action(&launcher, -1),
            BackTarget::Frame(Frame::Search)
        );
        assert_eq!(embedded_back_action(&launcher, 0), BackTarget::Hide);
        launcher.entered_at -= Duration::from_secs(30);
        assert_eq!(embedded_back_action(&launcher, 30), BackTarget::Hide);

        let mut detached_settings = NavState::default();
        detached_settings.open_plugin("clip", OpenTrigger::Shortcut, false, true);
        assert_eq!(
            embedded_back_action(&detached_settings, 30),
            BackTarget::FocusSettings
        );
        detached_settings.entered_at -= Duration::from_secs(30);
        assert_eq!(
            embedded_back_action(&detached_settings, 30),
            BackTarget::Hide
        );
    }

    #[test]
    fn timed_return_resets_on_plugin_entry_and_restore() {
        let mut nav = NavState::default();
        nav.open_plugin("one", OpenTrigger::Launcher, true, false);
        assert!(!nav.return_hides(30));
        nav.entered_at -= Duration::from_secs(30);
        assert!(nav.return_hides(30));
        assert!(!nav.return_hides(-1));
        nav.open_plugin("two", OpenTrigger::Launcher, true, false);
        assert!(!nav.return_hides(30));
        nav.hide(HideKind::Stashed);
        nav.entered_at -= Duration::from_secs(60);
        nav.restore();
        assert!(!nav.return_hides(30));
        assert!(nav.return_hides(0));
    }

    #[test]
    fn launcher_plugin_keeps_search_as_parent() {
        let frames = plugin_frames(&[Frame::Search], "clip", OpenTrigger::Launcher, true);
        assert_eq!(frames, vec![Frame::Search, plugin("clip")]);
        assert_eq!(back_target(&frames, None), BackTarget::Frame(Frame::Search));
    }

    #[test]
    fn plugin_shortcuts_switch_tools_without_adding_a_back_history() {
        let frames = plugin_frames(
            &[Frame::Search, plugin("clip")],
            "other",
            OpenTrigger::Shortcut,
            true,
        );
        assert_eq!(frames, vec![plugin("other")]);
        assert_eq!(back_target(&frames, None), BackTarget::Hide);

        let frames = plugin_frames(
            &[Frame::Search, Frame::Settings, plugin("clip")],
            "other",
            OpenTrigger::Shortcut,
            true,
        );
        assert_eq!(
            frames,
            vec![Frame::Search, Frame::Settings, plugin("other")]
        );
    }

    #[test]
    fn reopening_a_page_returns_to_it_instead_of_duplicating_it() {
        for trigger in [OpenTrigger::Launcher, OpenTrigger::Programmatic] {
            let frames = plugin_frames(
                &[Frame::Search, plugin("clip"), Frame::Settings],
                "clip",
                trigger,
                true,
            );
            assert_eq!(frames, vec![Frame::Search, plugin("clip")]);
            let frames = plugin_frames(&frames, "clip", trigger, true);
            assert_eq!(frames, vec![Frame::Search, plugin("clip")]);
        }
        assert_eq!(
            page_frames(
                &[Frame::Search, Frame::Settings, plugin("clip")],
                Frame::Settings
            ),
            vec![Frame::Search, Frame::Settings]
        );
    }

    #[test]
    fn direct_tool_hide_sources_control_what_the_main_hotkey_restores() {
        for kind in [HideKind::Dismissed, HideKind::Stashed] {
            let mut nav = NavState::default();
            nav.open_plugin("clip", OpenTrigger::Shortcut, false, false);
            assert_eq!(nav.frames, vec![plugin("clip")]);
            nav.hide(kind);
            assert_eq!(nav.hidden, Some(kind));
            nav.restore();
            assert_eq!(nav.hidden, None);
            if kind == HideKind::Stashed {
                assert_eq!(nav.frames, vec![Frame::Search, plugin("clip")]);
                assert_eq!(nav.back(), BackTarget::Frame(Frame::Search));
            }
            assert_eq!(nav.frames, vec![Frame::Search]);
            assert_eq!(nav.back(), BackTarget::Hide);
        }
    }

    #[test]
    fn plugin_shortcut_after_a_stash_starts_a_fresh_direct_tool() {
        let mut nav = NavState {
            frames: vec![Frame::Search, Frame::Settings, plugin("clip")],
            ..NavState::default()
        };
        nav.hide(HideKind::Stashed);
        nav.open_plugin("clip", OpenTrigger::Shortcut, false, false);
        assert_eq!(nav.frames, vec![plugin("clip")]);
        assert_eq!(nav.back(), BackTarget::Hide);
    }

    #[test]
    fn background_settings_is_not_the_parent_of_a_shortcut_tool() {
        let mut nav = NavState {
            frames: vec![Frame::Search, Frame::Settings],
            ..NavState::default()
        };
        nav.open_plugin("clip", OpenTrigger::Shortcut, false, false);
        assert_eq!(nav.back(), BackTarget::Hide);
    }

    #[test]
    fn nested_pages_keep_the_detached_settings_return_target() {
        let mut nav = NavState::default();
        nav.open_plugin("clip", OpenTrigger::Shortcut, false, true);
        nav.open_plugin("other", OpenTrigger::Programmatic, true, false);
        assert_eq!(nav.back(), BackTarget::Frame(plugin("clip")));
        nav.hide(HideKind::Stashed);
        nav.restore();
        assert_eq!(nav.back(), BackTarget::FocusSettings);
        assert_eq!(nav.frames, vec![Frame::Search]);
        assert_eq!(nav.back_focus, None);
    }

    #[test]
    fn plugin_shortcut_from_settings_keeps_settings_as_parent() {
        let frames = vec![Frame::Search, Frame::Settings];
        let frames = plugin_frames(&frames, "clip", OpenTrigger::Shortcut, true);
        assert_eq!(
            back_target(&frames, None),
            BackTarget::Frame(Frame::Settings)
        );
    }

    #[test]
    fn dismissed_restores_search_but_stashed_restores_the_view() {
        let frames = vec![plugin("clip")];
        assert_eq!(
            restore_frames(&frames, HideKind::Dismissed, None),
            vec![Frame::Search]
        );
        assert_eq!(
            restore_frames(&frames, HideKind::Stashed, None),
            vec![Frame::Search, plugin("clip")]
        );
        let frames = vec![Frame::Search, Frame::Settings, plugin("clip")];
        assert_eq!(restore_frames(&frames, HideKind::Stashed, None), frames);
    }

    #[test]
    fn stashed_detached_settings_parent_is_preserved_for_escape() {
        let frames = vec![plugin("clip")];
        let restored = restore_frames(&frames, HideKind::Stashed, Some(window::SETTINGS_LABEL));
        assert_eq!(restored, frames);
        assert_eq!(
            back_target(&restored, Some(window::SETTINGS_LABEL)),
            BackTarget::FocusSettings
        );
    }

    #[test]
    fn plugin_shortcut_after_launcher_plugin_hides_and_next_main_hotkey_shows_search() {
        let frames = vec![Frame::Search, plugin("clip")];
        // 插件快捷键隐藏 = Dismissed，视图栈在隐藏时立刻回到搜索。
        let hidden = restore_frames(&frames, HideKind::Dismissed, None);
        assert_eq!(hidden, vec![Frame::Search]);
    }

    #[test]
    fn main_hotkey_stash_then_restore_adds_search_before_direct_plugin() {
        let frames = vec![plugin("clip")];
        let restored = restore_frames(&frames, HideKind::Stashed, None);
        assert_eq!(restored, vec![Frame::Search, plugin("clip")]);
        assert_eq!(
            back_target(&restored, None),
            BackTarget::Frame(Frame::Search)
        );
    }

    #[test]
    fn settings_back_pops_only_above_search() {
        assert_eq!(
            settings_back_frame(&[Frame::Search, Frame::Settings]),
            Some(Frame::Search)
        );
        assert_eq!(
            settings_back_frame(&[Frame::Search, Frame::Settings, plugin("clip")]),
            Some(Frame::Settings)
        );
        assert_eq!(settings_back_frame(&[Frame::Settings]), None);
    }

    #[test]
    fn detached_takeover_keeps_settings_for_shortcut_but_not_for_launcher() {
        assert!(closes_launcher_for_detached("launcher", &Frame::Settings));
        assert!(!closes_launcher_for_detached("shortcut", &Frame::Settings));
        assert!(closes_launcher_for_detached("shortcut", &Frame::Search));
        assert!(closes_launcher_for_detached("launcher", &plugin("clip")));
        assert!(closes_launcher_for_detached("shortcut", &plugin("clip")));
        assert!(!closes_launcher_for_detached("plugin", &Frame::Search));
    }

    #[test]
    fn auto_return_delay_matches_settings_values() {
        assert_eq!(return_delay("immediate"), Some(0));
        assert_eq!(return_delay("30s"), Some(30_000));
        assert_eq!(return_delay("3m"), Some(180_000));
        assert_eq!(return_delay("never"), None);
    }
}

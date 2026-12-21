use super::{bridge, sessions::Session};
use crate::error::{HostError, HostResult};
use crate::state::AppState;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager};

const MAX_RUNS_PER_TASK: usize = 50;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ScheduleTrigger {
    Once {
        at: i64,
    },
    Cron {
        cron: String,
        #[serde(rename = "startAt", skip_serializing_if = "Option::is_none")]
        start_at: Option<i64>,
        #[serde(rename = "endAt", skip_serializing_if = "Option::is_none")]
        end_at: Option<i64>,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScheduleTaskStatus {
    #[default]
    Active,
    Paused,
    Completed,
    Expired,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScheduleRunStatus {
    Delivered,
    NoActiveSession,
    Error,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScheduleTriggerSource {
    Scheduled,
    Manual,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleRunRecord {
    pub id: String,
    pub triggered_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scheduled_for: Option<i64>,
    pub trigger_source: ScheduleTriggerSource,
    pub status: ScheduleRunStatus,
    pub delivered_sessions: u32,
    pub duration_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleTask {
    pub plugin_id: String,
    pub plugin_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command_name: Option<String>,
    pub code: String,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub trigger: ScheduleTrigger,
    pub timezone: String,
    pub status: ScheduleTaskStatus,
    pub enabled: bool,
    pub created_at: i64,
    pub updated_at: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_run_at: Option<i64>,
    pub run_count: u64,
    pub success_count: u64,
    pub missed_count: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_status: Option<ScheduleRunStatus>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    pub runs: Vec<ScheduleRunRecord>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostScheduleTask {
    pub plugin_id: String,
    pub plugin_name: String,
    pub plugin_installed: bool,
    pub command_id: Option<String>,
    pub command_name: Option<String>,
    pub code: String,
    pub label: String,
    pub description: Option<String>,
    pub trigger: ScheduleTrigger,
    pub timezone: String,
    pub status: ScheduleTaskStatus,
    pub enabled: bool,
    pub created_at: i64,
    pub updated_at: i64,
    pub last_run_at: Option<i64>,
    pub next_run_at: Option<i64>,
    pub run_count: u64,
    pub success_count: u64,
    pub missed_count: u64,
    pub last_status: Option<ScheduleRunStatus>,
    pub last_error: Option<String>,
    pub runs: Vec<ScheduleRunRecord>,
}

fn default_timezone() -> String {
    jiff::tz::TimeZone::system()
        .iana_name()
        .unwrap_or("Local")
        .to_string()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RequestParams {
    task: TaskInput,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct TaskInput {
    code: String,
    label: String,
    #[serde(default)]
    description: Option<String>,
    trigger: ScheduleTrigger,
}

#[derive(Default)]
pub struct Store {
    tasks: HashMap<String, Vec<ScheduleTask>>,
    cron_cache: HashMap<String, ParsedCron>,
    started: bool,
}

fn store_path() -> PathBuf {
    crate::paths::root().join("schedules.json")
}

fn load_disk() -> HashMap<String, Vec<ScheduleTask>> {
    std::fs::read(store_path())
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn save_disk(tasks: &HashMap<String, Vec<ScheduleTask>>) {
    use std::io::Write;
    let path = store_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let Ok(bytes) = serde_json::to_vec_pretty(tasks) else {
        return;
    };
    let tmp = path.with_extension(format!("json.{}.tmp", uuid::Uuid::new_v4()));
    let write_ok = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)
        .and_then(|mut file| {
            file.write_all(&bytes)?;
            file.sync_all()
        })
        .and_then(|()| std::fs::rename(&tmp, &path));
    if let Err(err) = write_ok {
        log::warn!("写入定时任务存储失败：{err}");
        let _ = std::fs::remove_file(&tmp);
    }
}

pub fn init(app: &AppHandle, lock: &Mutex<Store>) {
    let mut store = lock.lock().unwrap_or_else(|e| e.into_inner());
    if store.started {
        return;
    }
    store.tasks = load_disk();
    store.started = true;
    drop(store);

    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(1));
        loop {
            interval.tick().await;
            tick(&handle);
        }
    });
}

fn now_ms() -> i64 {
    jiff::Timestamp::now().as_millisecond()
}

struct DueTrigger {
    task: ScheduleTask,
    scheduled_for: Option<i64>,
}

fn plugin_is_enabled(app: &AppHandle, plugin_id: &str) -> bool {
    let state = app.state::<AppState>();
    let installed = state
        .plugins
        .installed
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    installed.get(plugin_id).is_some_and(|plugin| {
        plugin.enabled
            && plugin.compatible
            && plugin.permissions.iter().any(|p| p == "schedule:manage")
    })
}

fn tick(app: &AppHandle) {
    let state = app.state::<AppState>();
    {
        let store = state
            .plugins
            .schedules
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if store.tasks.values().all(|tasks| tasks.is_empty()) {
            return;
        }
    }
    let now = now_ms();
    let mut due: Vec<DueTrigger> = Vec::new();
    let mut changed = false;

    let enabled_plugins: HashMap<String, bool> = {
        let installed = state
            .plugins
            .installed
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        installed
            .iter()
            .map(|(id, p)| {
                (
                    id.clone(),
                    p.enabled
                        && p.compatible
                        && p.permissions.iter().any(|perm| perm == "schedule:manage"),
                )
            })
            .collect()
    };

    {
        let mut store = state
            .plugins
            .schedules
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let now_zoned = jiff::Zoned::now();
        let Store {
            tasks, cron_cache, ..
        } = &mut *store;
        for (plugin_id, list) in tasks.iter_mut() {
            let plugin_active = enabled_plugins.get(plugin_id).copied().unwrap_or(false);
            for task in list.iter_mut() {
                if !task.enabled || task.status != ScheduleTaskStatus::Active {
                    continue;
                }
                match &task.trigger {
                    ScheduleTrigger::Once { at } => {
                        if now >= *at {
                            if !plugin_active {
                                continue;
                            }
                            let scheduled_for = Some(*at);
                            task.status = ScheduleTaskStatus::Completed;
                            task.last_run_at = Some(now);
                            task.updated_at = now;
                            due.push(DueTrigger {
                                task: task.clone(),
                                scheduled_for,
                            });
                            changed = true;
                        }
                    }
                    ScheduleTrigger::Cron {
                        cron,
                        start_at,
                        end_at,
                    } => {
                        if let Some(end) = end_at
                            && now > *end
                        {
                            task.status = ScheduleTaskStatus::Expired;
                            task.updated_at = now;
                            changed = true;
                            continue;
                        }
                        if start_at.is_some_and(|start| now < start) {
                            continue;
                        }
                        if !plugin_active {
                            continue;
                        }
                        let current_minute = now.div_euclid(60_000);
                        let last_minute = task.last_run_at.map(|t| t.div_euclid(60_000));
                        let matched = if last_minute != Some(current_minute) {
                            if !cron_cache.contains_key(cron)
                                && let Ok(parsed) = ParsedCron::parse(cron)
                            {
                                cron_cache.insert(cron.clone(), parsed);
                            }
                            cron_cache
                                .get(cron)
                                .is_some_and(|parsed| parsed.matches(&now_zoned))
                        } else {
                            false
                        };
                        if matched {
                            task.last_run_at = Some(now);
                            task.updated_at = now;
                            due.push(DueTrigger {
                                task: task.clone(),
                                scheduled_for: Some(current_minute * 60_000),
                            });
                            changed = true;
                        }
                    }
                }
            }
        }
        if changed {
            save_disk(tasks);
        }
    }

    let had_due = !due.is_empty();
    for item in due {
        dispatch_and_record(
            app,
            &item.task.plugin_id,
            &item.task.code,
            now,
            item.scheduled_for,
            ScheduleTriggerSource::Scheduled,
        );
    }
    if changed && !had_due {
        let _ = app.emit("schedules:changed", ());
    }
}

fn dispatch_and_record(
    app: &AppHandle,
    plugin_id: &str,
    code: &str,
    triggered_at: i64,
    scheduled_for: Option<i64>,
    source: ScheduleTriggerSource,
) {
    let started = std::time::Instant::now();
    let payload = json!({
        "code": code,
        "triggeredAt": triggered_at,
    });
    let state = app.state::<AppState>();
    let target_sessions: Vec<super::sessions::Session> = {
        let sessions = state
            .plugins
            .sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        sessions
            .entries
            .values()
            .filter(|s| s.plugin_id == plugin_id && !s.idle.disposing && s.webview.is_some())
            .cloned()
            .collect()
    };

    let mut delivered_sessions: u32 = 0;
    let mut last_error: Option<String> = None;

    for session in target_sessions {
        if let Some(view) = session
            .webview
            .as_ref()
            .and_then(|label| app.get_webview(label))
        {
            match view.eval(format!(
                "globalThis.__SOL_DELIVER__({});",
                json!({ "type": "schedule-trigger", "payload": payload })
            )) {
                Ok(_) => delivered_sessions += 1,
                Err(err) => {
                    log::warn!("定时任务事件派发失败：{err}");
                    last_error = Some(err.to_string());
                }
            }
        }
    }

    let (status, message) = if delivered_sessions > 0 {
        (
            ScheduleRunStatus::Delivered,
            Some(format!("已投递到 {delivered_sessions} 个活跃会话")),
        )
    } else if let Some(err) = last_error.clone() {
        (ScheduleRunStatus::Error, Some(err))
    } else {
        (
            ScheduleRunStatus::NoActiveSession,
            Some("触发时插件没有打开的 UI 会话".into()),
        )
    };

    let duration_ms = started.elapsed().as_millis() as u64;
    let record = ScheduleRunRecord {
        id: uuid::Uuid::new_v4().to_string(),
        triggered_at,
        scheduled_for,
        trigger_source: source,
        status,
        delivered_sessions,
        duration_ms,
        message,
    };

    {
        let mut store = state
            .plugins
            .schedules
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(list) = store.tasks.get_mut(plugin_id)
            && let Some(task) = list.iter_mut().find(|item| item.code == code)
        {
            task.last_run_at = Some(triggered_at);
            task.updated_at = triggered_at;
            task.run_count = task.run_count.saturating_add(1);
            match status {
                ScheduleRunStatus::Delivered => {
                    task.success_count = task.success_count.saturating_add(1);
                    task.last_error = None;
                }
                ScheduleRunStatus::NoActiveSession => {
                    task.missed_count = task.missed_count.saturating_add(1);
                    task.last_error = None;
                }
                ScheduleRunStatus::Error => {
                    task.missed_count = task.missed_count.saturating_add(1);
                    task.last_error = last_error;
                }
            }
            task.last_status = Some(status);
            task.runs.insert(0, record);
            if task.runs.len() > MAX_RUNS_PER_TASK {
                task.runs.truncate(MAX_RUNS_PER_TASK);
            }
            save_disk(&store.tasks);
        }
    }
    let _ = app.emit("schedules:changed", ());
}

#[derive(Clone, Debug)]
struct ParsedCron {
    minutes: Vec<i32>,
    hours: Vec<i32>,
    days: Vec<i32>,
    months: Vec<i32>,
    weekdays: Vec<i32>,
}

impl ParsedCron {
    fn parse(expr: &str) -> HostResult<Self> {
        let fields: Vec<&str> = expr.split_whitespace().collect();
        if fields.len() != 5 {
            return Err(HostError::new(
                "INVALID_ARGUMENT",
                "Cron 表达式须为标准 5 位格式（分 时 日 月 周）",
            ));
        }
        Ok(Self {
            minutes: parse_cron_field(fields[0], 0, 59)?,
            hours: parse_cron_field(fields[1], 0, 23)?,
            days: parse_cron_field(fields[2], 1, 31)?,
            months: parse_cron_field(fields[3], 1, 12)?,
            weekdays: parse_cron_field(fields[4], 0, 7)?,
        })
    }

    fn matches(&self, dt: &jiff::Zoned) -> bool {
        let m = dt.minute() as i32;
        let h = dt.hour() as i32;
        let d = dt.day() as i32;
        let mo = dt.month() as i32;
        let wd = dt.weekday().to_sunday_zero_offset() as i32;
        let wd_match = self.weekdays.contains(&wd) || (wd == 0 && self.weekdays.contains(&7));
        self.minutes.contains(&m)
            && self.hours.contains(&h)
            && self.days.contains(&d)
            && self.months.contains(&mo)
            && wd_match
    }
}

fn validate_cron(expr: &str) -> HostResult<()> {
    ParsedCron::parse(expr).map(|_| ())
}

fn parse_cron_field(field: &str, min: i32, max: i32) -> HostResult<Vec<i32>> {
    let mut values = Vec::new();
    for part in field.split(',') {
        let (range_part, step) = if let Some((l, r)) = part.split_once('/') {
            let s: i32 = r
                .parse()
                .map_err(|_| HostError::new("INVALID_ARGUMENT", "Cron 步长无效"))?;
            if s <= 0 {
                return Err(HostError::new("INVALID_ARGUMENT", "Cron 步长须大于 0"));
            }
            (l, s)
        } else {
            (part, 1)
        };
        let (start, end) = if range_part == "*" {
            (min, max)
        } else if let Some((a, b)) = range_part.split_once('-') {
            let sa: i32 = a
                .parse()
                .map_err(|_| HostError::new("INVALID_ARGUMENT", "Cron 范围无效"))?;
            let sb: i32 = b
                .parse()
                .map_err(|_| HostError::new("INVALID_ARGUMENT", "Cron 范围无效"))?;
            if sa < min || sb > max || sa > sb {
                return Err(HostError::new("INVALID_ARGUMENT", "Cron 数值越界"));
            }
            (sa, sb)
        } else {
            let v: i32 = range_part
                .parse()
                .map_err(|_| HostError::new("INVALID_ARGUMENT", "Cron 数值无效"))?;
            if v < min || v > max {
                return Err(HostError::new("INVALID_ARGUMENT", "Cron 数值越界"));
            }
            (v, v)
        };
        let mut cur = start;
        while cur <= end {
            values.push(cur);
            cur += step;
        }
    }
    Ok(values)
}

pub fn compute_next_run_at(
    trigger: &ScheduleTrigger,
    now: i64,
    enabled: bool,
    status: ScheduleTaskStatus,
) -> Option<i64> {
    if !enabled || status != ScheduleTaskStatus::Active {
        return None;
    }
    match trigger {
        ScheduleTrigger::Once { at } => (*at > now).then_some(*at),
        ScheduleTrigger::Cron {
            cron,
            start_at,
            end_at,
        } => {
            let parsed = ParsedCron::parse(cron).ok()?;
            let tz = jiff::tz::TimeZone::system();
            compute_next_cron_in_tz(&parsed, now, *start_at, *end_at, &tz)
        }
    }
}

fn compute_next_cron_in_tz(
    parsed: &ParsedCron,
    now: i64,
    start_at: Option<i64>,
    end_at: Option<i64>,
    tz: &jiff::tz::TimeZone,
) -> Option<i64> {
    let min_ms = match start_at {
        Some(s) if s > now => s,
        _ => now.saturating_add(1),
    };
    if let Some(end) = end_at
        && min_ms > end
    {
        return None;
    }
    let rem = min_ms.rem_euclid(60_000);
    let mut cur = if rem == 0 {
        min_ms
    } else {
        min_ms.saturating_add(60_000 - rem)
    };
    // 最多向前搜索 4 年（覆盖闰年 2 月 29 日），并限制总迭代次数防止退化。
    const MAX_ITERATIONS: usize = 10_000;
    let horizon = cur.saturating_add(4 * 366 * 86_400_000);
    let limit = end_at.map_or(horizon, |end| end.min(horizon));

    for _ in 0..MAX_ITERATIONS {
        if cur > limit {
            break;
        }
        let Ok(ts) = jiff::Timestamp::from_millisecond(cur) else {
            return None;
        };
        let dt = ts.to_zoned(tz.clone());
        let m = dt.minute() as i32;
        let h = dt.hour() as i32;
        let d = dt.day() as i32;
        let mo = dt.month() as i32;
        let wd = dt.weekday().to_sunday_zero_offset() as i32;
        let wd_match = parsed.weekdays.contains(&wd) || (wd == 0 && parsed.weekdays.contains(&7));

        if !parsed.months.contains(&mo) || !parsed.days.contains(&d) || !wd_match {
            let step_mins = ((24 - h) * 60 - m).max(1);
            cur = cur.saturating_add(step_mins as i64 * 60_000);
            continue;
        }
        if !parsed.hours.contains(&h) {
            let step_mins = (60 - m).max(1);
            cur = cur.saturating_add(step_mins as i64 * 60_000);
            continue;
        }
        if !parsed.minutes.contains(&m) {
            cur = cur.saturating_add(60_000);
            continue;
        }
        return Some(cur);
    }
    None
}

fn task_to_plugin_json(task: &ScheduleTask, now: i64) -> Value {
    json!({
        "code": task.code,
        "label": task.label,
        "description": task.description,
        "trigger": task.trigger,
        "status": task.status,
        "enabled": task.enabled,
        "createdAt": task.created_at,
        "updatedAt": task.updated_at,
        "lastRunAt": task.last_run_at,
        "nextRunAt": compute_next_run_at(&task.trigger, now, task.enabled, task.status),
        "runCount": task.run_count,
    })
}

fn resolve_names(
    app: &AppHandle,
    plugin_id: &str,
    command_id: Option<&str>,
) -> (bool, Option<String>, Option<String>) {
    let locale = super::active_locale(app);
    let state = app.state::<AppState>();
    let installed = state
        .plugins
        .installed
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let Some(plugin) = installed.get(plugin_id) else {
        return (false, None, None);
    };
    let manifest = &plugin.package.manifest;
    let plugin_name = super::manifest::localize(&manifest.name, &locale, &manifest.languages);
    let plugin_name = if plugin_name.is_empty() {
        plugin_id.to_string()
    } else {
        plugin_name
    };
    let command_name = command_id.and_then(|cid| {
        plugin
            .commands
            .iter()
            .find(|cmd| cmd.id == cid)
            .map(|cmd| cmd.name.clone())
    });
    (true, Some(plugin_name), command_name)
}

fn build_host_tasks(app: &AppHandle) -> Vec<HostScheduleTask> {
    let locale = super::active_locale(app);
    let state = app.state::<AppState>();
    let now = now_ms();

    let plugin_meta: HashMap<String, (String, HashMap<String, String>)> = {
        let installed = state
            .plugins
            .installed
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        installed
            .iter()
            .map(|(id, plugin)| {
                let manifest = &plugin.package.manifest;
                let localized =
                    super::manifest::localize(&manifest.name, &locale, &manifest.languages);
                let name = if localized.is_empty() {
                    id.clone()
                } else {
                    localized
                };
                let cmds: HashMap<String, String> = plugin
                    .commands
                    .iter()
                    .map(|c| (c.id.clone(), c.name.clone()))
                    .collect();
                (id.clone(), (name, cmds))
            })
            .collect()
    };

    let store = state
        .plugins
        .schedules
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let mut items: Vec<HostScheduleTask> = store
        .tasks
        .values()
        .flatten()
        .map(|task| {
            let meta = plugin_meta.get(&task.plugin_id);
            let plugin_installed = meta.is_some();
            let plugin_name = meta
                .map(|(n, _)| n.clone())
                .unwrap_or_else(|| task.plugin_name.clone());
            let command_name = task
                .command_id
                .as_ref()
                .and_then(|cid| meta.and_then(|(_, cmds)| cmds.get(cid).cloned()))
                .or_else(|| task.command_name.clone());
            HostScheduleTask {
                plugin_id: task.plugin_id.clone(),
                plugin_name,
                plugin_installed,
                command_id: task.command_id.clone(),
                command_name,
                code: task.code.clone(),
                label: task.label.clone(),
                description: task.description.clone(),
                trigger: task.trigger.clone(),
                timezone: task.timezone.clone(),
                status: task.status,
                enabled: task.enabled,
                created_at: task.created_at,
                updated_at: task.updated_at,
                last_run_at: task.last_run_at,
                next_run_at: compute_next_run_at(&task.trigger, now, task.enabled, task.status),
                run_count: task.run_count,
                success_count: task.success_count,
                missed_count: task.missed_count,
                last_status: task.last_status,
                last_error: task.last_error.clone(),
                runs: task.runs.clone(),
            }
        })
        .collect();
    items.sort_by_key(|item| std::cmp::Reverse(item.created_at));
    items
}

pub fn remove_plugin(app: &AppHandle, plugin_id: &str) {
    let state = app.state::<AppState>();
    let mut store = state
        .plugins
        .schedules
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if store.tasks.remove(plugin_id).is_some() {
        save_disk(&store.tasks);
        drop(store);
        let _ = app.emit("schedules:changed", ());
    }
}

pub async fn execute(
    app: &AppHandle,
    session: &Session,
    request: &bridge::Request,
) -> HostResult<Value> {
    init(app, &app.state::<AppState>().plugins.schedules);
    match request.method.as_str() {
        "schedule.request" => {
            use tauri_plugin_dialog::DialogExt;
            let p: RequestParams = serde_json::from_value(request.params.clone())
                .map_err(|_| HostError::new("INVALID_ARGUMENT", "定时任务参数无效"))?;
            if p.task.code.trim().is_empty() || p.task.label.trim().is_empty() {
                return Err(HostError::new(
                    "INVALID_ARGUMENT",
                    "任务 code 与 label 不能为空",
                ));
            }
            if let ScheduleTrigger::Cron { cron, .. } = &p.task.trigger {
                validate_cron(cron)?;
            }
            let owner = app
                .get_window(&session.window)
                .ok_or_else(|| HostError::new("INVALID_CONTEXT", "确认框所属窗口不存在"))?;
            let _guard = bridge::DialogGuard::new(app, &session.window);
            let (tx, rx) = tokio::sync::oneshot::channel();
            app.dialog()
                .message(format!(
                    "插件 {} 请求创建定时任务「{}」，是否允许？",
                    session.plugin_id, p.task.label
                ))
                .title("允许定时任务")
                .parent(&owner)
                .buttons(tauri_plugin_dialog::MessageDialogButtons::OkCancel)
                .show(move |ok| {
                    let _ = tx.send(ok);
                });
            let allowed = rx.await.unwrap_or(false);
            bridge::ensure_active(app, &session.id, request)?;
            if !allowed {
                return Ok(Value::Null);
            }

            let command_id = session.command_id.clone();
            let (_, resolved_plugin_name, resolved_cmd_name) =
                resolve_names(app, &session.plugin_id, command_id.as_deref());
            let now = now_ms();
            let description = p
                .task
                .description
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());

            let task = ScheduleTask {
                plugin_id: session.plugin_id.clone(),
                plugin_name: resolved_plugin_name.unwrap_or_else(|| session.plugin_id.clone()),
                command_id,
                command_name: resolved_cmd_name,
                code: p.task.code,
                label: p.task.label,
                description,
                trigger: p.task.trigger,
                timezone: default_timezone(),
                status: ScheduleTaskStatus::Active,
                enabled: true,
                created_at: now,
                updated_at: now,
                last_run_at: None,
                run_count: 0,
                success_count: 0,
                missed_count: 0,
                last_status: None,
                last_error: None,
                runs: Vec::new(),
            };
            {
                let state = app.state::<AppState>();
                let mut store = state
                    .plugins
                    .schedules
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                let list = store.tasks.entry(session.plugin_id.clone()).or_default();
                list.retain(|item| item.code != task.code);
                if list.len() >= 64 {
                    return Err(HostError::new("QUOTA_EXCEEDED", "插件定时任务数量已达上限"));
                }
                list.push(task.clone());
                save_disk(&store.tasks);
            }
            let _ = app.emit("schedules:changed", ());
            Ok(task_to_plugin_json(&task, now))
        }
        "schedule.list" => {
            let now = now_ms();
            let state = app.state::<AppState>();
            let store = state
                .plugins
                .schedules
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let list: Vec<Value> = store
                .tasks
                .get(&session.plugin_id)
                .into_iter()
                .flatten()
                .map(|task| task_to_plugin_json(task, now))
                .collect();
            Ok(json!(list))
        }
        "schedule.remove" => {
            let code = bridge::string(&request.params, "code")?;
            let state = app.state::<AppState>();
            let removed = {
                let mut store = state
                    .plugins
                    .schedules
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                let removed = if let Some(list) = store.tasks.get_mut(&session.plugin_id) {
                    let before = list.len();
                    list.retain(|item| item.code != code);
                    list.len() != before
                } else {
                    false
                };
                if removed {
                    save_disk(&store.tasks);
                }
                removed
            };
            if removed {
                let _ = app.emit("schedules:changed", ());
            }
            Ok(json!(removed))
        }
        _ => Err(HostError::new("NOT_FOUND", "未知定时任务接口")),
    }
}

#[tauri::command]
pub fn schedules_list(
    app: AppHandle,
    webview: tauri::Webview,
) -> HostResult<Vec<HostScheduleTask>> {
    super::host_only(&webview)?;
    init(&app, &app.state::<AppState>().plugins.schedules);
    Ok(build_host_tasks(&app))
}

#[tauri::command]
pub fn schedule_set_enabled(
    app: AppHandle,
    webview: tauri::Webview,
    plugin_id: String,
    code: String,
    enabled: bool,
) -> HostResult<bool> {
    super::host_only(&webview)?;
    init(&app, &app.state::<AppState>().plugins.schedules);
    let now = now_ms();
    let updated = {
        let state = app.state::<AppState>();
        let mut store = state
            .plugins
            .schedules
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let Some(list) = store.tasks.get_mut(&plugin_id) else {
            return Ok(false);
        };
        let Some(task) = list.iter_mut().find(|item| item.code == code) else {
            return Ok(false);
        };
        if matches!(
            task.status,
            ScheduleTaskStatus::Completed | ScheduleTaskStatus::Expired
        ) {
            return Err(HostError::new(
                "CONFLICT",
                "已完成或已过期的定时任务无法切换启用状态",
            ));
        }
        task.enabled = enabled;
        task.status = if enabled {
            ScheduleTaskStatus::Active
        } else {
            ScheduleTaskStatus::Paused
        };
        task.updated_at = now;
        save_disk(&store.tasks);
        true
    };
    if updated {
        let _ = app.emit("schedules:changed", ());
    }
    Ok(updated)
}

#[tauri::command]
pub fn schedule_run_now(
    app: AppHandle,
    webview: tauri::Webview,
    plugin_id: String,
    code: String,
) -> HostResult<bool> {
    super::host_only(&webview)?;
    init(&app, &app.state::<AppState>().plugins.schedules);
    let exists = {
        let state = app.state::<AppState>();
        let store = state
            .plugins
            .schedules
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        store
            .tasks
            .get(&plugin_id)
            .is_some_and(|list| list.iter().any(|item| item.code == code))
    };
    if !exists {
        return Ok(false);
    }
    if !plugin_is_enabled(&app, &plugin_id) {
        return Err(HostError::new("CONFLICT", "插件未启用或已卸载，无法触发"));
    }
    dispatch_and_record(
        &app,
        &plugin_id,
        &code,
        now_ms(),
        None,
        ScheduleTriggerSource::Manual,
    );
    Ok(true)
}

#[tauri::command]
pub fn schedule_remove_host(
    app: AppHandle,
    webview: tauri::Webview,
    plugin_id: String,
    code: String,
) -> HostResult<bool> {
    super::host_only(&webview)?;
    init(&app, &app.state::<AppState>().plugins.schedules);
    let removed = {
        let state = app.state::<AppState>();
        let mut store = state
            .plugins
            .schedules
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let removed = if let Some(list) = store.tasks.get_mut(&plugin_id) {
            let before = list.len();
            list.retain(|item| item.code != code);
            list.len() != before
        } else {
            false
        };
        if removed {
            save_disk(&store.tasks);
        }
        removed
    };
    if removed {
        let _ = app.emit("schedules:changed", ());
    }
    Ok(removed)
}

#[tauri::command]
pub fn schedule_clear_runs(
    app: AppHandle,
    webview: tauri::Webview,
    plugin_id: String,
    code: String,
) -> HostResult<bool> {
    super::host_only(&webview)?;
    init(&app, &app.state::<AppState>().plugins.schedules);
    let cleared = {
        let state = app.state::<AppState>();
        let mut store = state
            .plugins
            .schedules
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let Some(list) = store.tasks.get_mut(&plugin_id) else {
            return Ok(false);
        };
        let Some(task) = list.iter_mut().find(|item| item.code == code) else {
            return Ok(false);
        };
        task.runs.clear();
        task.updated_at = now_ms();
        save_disk(&store.tasks);
        true
    };
    if cleared {
        let _ = app.emit("schedules:changed", ());
    }
    Ok(cleared)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_next_run_for_once_trigger() {
        let trigger = ScheduleTrigger::Once { at: 20_000 };
        assert_eq!(
            compute_next_run_at(&trigger, 10_000, true, ScheduleTaskStatus::Active),
            Some(20_000)
        );
        assert_eq!(
            compute_next_run_at(&trigger, 20_000, true, ScheduleTaskStatus::Active),
            None
        );
        assert_eq!(
            compute_next_run_at(&trigger, 10_000, false, ScheduleTaskStatus::Paused),
            None
        );
        assert_eq!(
            compute_next_run_at(&trigger, 10_000, true, ScheduleTaskStatus::Completed),
            None
        );
    }

    #[test]
    fn computes_next_run_for_cron_every_minute_and_five_minutes() {
        let tz = jiff::tz::TimeZone::UTC;
        let every_min = ParsedCron::parse("* * * * *").unwrap();
        // 2026-01-01T00:00:15Z -> 2026-01-01T00:01:00Z
        let base = jiff::Timestamp::from_str_or_parse("2026-01-01T00:00:15Z");
        let base_ms = base;
        assert_eq!(
            compute_next_cron_in_tz(&every_min, base_ms, None, None, &tz),
            Some(base_ms + 45_000)
        );

        let every_five = ParsedCron::parse("*/5 * * * *").unwrap();
        assert_eq!(
            compute_next_cron_in_tz(&every_five, base_ms, None, None, &tz),
            Some(base_ms - 15_000 + 5 * 60_000)
        );
    }

    #[test]
    fn respects_cron_start_and_end_window() {
        let tz = jiff::tz::TimeZone::UTC;
        let every_min = ParsedCron::parse("* * * * *").unwrap();
        let t0 = jiff::Timestamp::from_str_or_parse("2026-01-01T00:00:00Z");
        // start_at is 00:03:00Z, end_at is 00:04:00Z
        assert_eq!(
            compute_next_cron_in_tz(&every_min, t0, Some(t0 + 180_000), Some(t0 + 240_000), &tz),
            Some(t0 + 180_000)
        );
        // end_at before start_at -> None
        assert_eq!(
            compute_next_cron_in_tz(&every_min, t0, Some(t0 + 180_000), Some(t0 + 120_000), &tz),
            None
        );
    }

    #[test]
    fn rejects_incomplete_schedule_task() {
        let legacy = json!({
            "pluginId": "com.sol.demo",
            "code": "ping",
            "label": "Ping",
            "trigger": { "kind": "cron", "cron": "*/5 * * * *" },
            "createdAt": 1700000000000i64,
            "lastRunAt": null
        });
        assert!(serde_json::from_value::<ScheduleTask>(legacy).is_err());
    }

    trait TimestampParseExt {
        fn from_str_or_parse(s: &str) -> i64;
    }

    impl TimestampParseExt for jiff::Timestamp {
        fn from_str_or_parse(s: &str) -> i64 {
            s.parse::<jiff::Timestamp>().unwrap().as_millisecond()
        }
    }
}

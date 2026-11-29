use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize};
use std::sync::{Mutex, RwLock};

use crate::apps::AppIndex;
use crate::clipboard::ClipboardSnapshot;
use crate::files::FileIndex;
use crate::grants::PathGrants;
use crate::settings::{HotkeyStatus, QuickAction, SettingsState};
use crate::usage::{UsageRecord, UsageRecordRequest, UsageStore};

#[derive(Debug, Default, Clone)]
pub struct Metrics {
    pub cold_start_ms: Option<u64>,
    pub last_show_ms: Option<u64>,
    pub app_index_ms: Option<u64>,
    pub file_index_ms: Option<u64>,
    pub usage_db_ms: Option<u64>,
}

/// 宿主共享状态；Rust 是配置、索引、历史与剪贴板快照的事实源。
pub struct AppState {
    pub backup: crate::backup::State,
    pub plugins: crate::plugins::Registry,
    pub apps: RwLock<AppIndex>,
    pub files: RwLock<FileIndex>,
    pub settings: Mutex<SettingsState>,
    pub settings_mutation: Mutex<()>,
    pub settings_source: Mutex<Option<serde_json::Value>>,
    pub settings_transfer: Mutex<Option<crate::window::SettingsTransfer>>,
    pub settings_section: Mutex<Option<(String, String)>>,
    pub nav: Mutex<crate::navigation::NavState>,
    pub hotkey: Mutex<HotkeyStatus>,
    pub clipboard: Mutex<ClipboardSnapshot>,
    pub clipboard_capture: Mutex<()>,
    pub clipboard_history: Mutex<crate::clipboard::history::State>,
    pub clipboard_target: Mutex<Option<crate::clipboard::native::Target>>,
    pub remembered_window: Mutex<Option<crate::window::geometry::RememberedWindow>>,
    pub last_monitor: Mutex<Option<String>>,
    pub blur_suppressed: AtomicBool,
    pub active_dialogs: AtomicUsize,
    pub native_menu_open: AtomicBool,
    pub settings_detached: AtomicBool,
    pub settings_window_creating: AtomicBool,
    pub hotkey_suspended: AtomicBool,
    pub grants: PathGrants,
    pub usage: Mutex<Option<UsageStore>>,
    pub usage_diagnostics: Mutex<Vec<String>>,
    pub metrics: Mutex<Metrics>,
    pub quick_bindings: Mutex<HashMap<String, QuickAction>>,
    pub workspace: crate::workspace::State,
}

impl AppState {
    pub fn new(settings: SettingsState, clipboard: ClipboardSnapshot) -> Self {
        let settings_source = crate::settings::read_external(&settings.file)
            .ok()
            .flatten();
        let hotkey = HotkeyStatus {
            accelerator: settings.value.hotkey.clone(),
            registered: false,
            error: None,
        };
        let remembered_window = settings.file.file_name().and_then(|_| {
            crate::window::geometry::load(&settings.file.with_file_name("window-state.json"))
        });
        let last_monitor = remembered_window
            .as_ref()
            .and_then(|saved| saved.monitor.clone());
        Self {
            backup: crate::backup::State::default(),
            plugins: crate::plugins::Registry::default(),
            remembered_window: Mutex::new(remembered_window),
            apps: RwLock::new(AppIndex::default()),
            files: RwLock::new(FileIndex::default()),
            settings: Mutex::new(settings),
            settings_mutation: Mutex::new(()),
            settings_source: Mutex::new(settings_source),
            settings_transfer: Mutex::new(None),
            settings_section: Mutex::new(None),
            nav: Mutex::new(crate::navigation::NavState::default()),
            hotkey: Mutex::new(hotkey),
            clipboard: Mutex::new(clipboard),
            clipboard_capture: Mutex::new(()),
            clipboard_history: Mutex::new(crate::clipboard::history::State::default()),
            clipboard_target: Mutex::new(None),
            last_monitor: Mutex::new(last_monitor),
            blur_suppressed: AtomicBool::new(false),
            active_dialogs: AtomicUsize::new(0),
            native_menu_open: AtomicBool::new(false),
            settings_detached: AtomicBool::new(false),
            settings_window_creating: AtomicBool::new(false),
            hotkey_suspended: AtomicBool::new(false),
            grants: PathGrants::default(),
            usage: Mutex::new(None),
            usage_diagnostics: Mutex::new(Vec::new()),
            metrics: Mutex::new(Metrics::default()),
            quick_bindings: Mutex::new(HashMap::new()),
            workspace: crate::workspace::State::default(),
        }
    }

    pub fn attach_usage(&self, open: crate::usage::UsageOpen) {
        {
            let mut metrics = self
                .metrics
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            metrics.usage_db_ms = Some(open.elapsed_ms);
        }
        {
            let mut diagnostics = self
                .usage_diagnostics
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            diagnostics.extend(open.diagnostics);
        }
        if !open.store.in_memory {
            let path = open.store.path.with_file_name("search-index.db");
            let attach = || -> crate::error::HostResult<()> {
                let mut apps = self.apps.write().unwrap_or_else(|e| e.into_inner());
                apps.apps = crate::search_index::IndexStore::open(&path, "apps")?;
                if let Some(metadata) = apps.apps.metadata()? {
                    apps.scanned_at = metadata["scannedAt"].as_u64();
                }
                let mut files = self.files.write().unwrap_or_else(|e| e.into_inner());
                files.entries = crate::search_index::IndexStore::open(&path, "files")?;
                if let Some(metadata) = files.entries.metadata()? {
                    files.scanned_at = metadata["scannedAt"].as_u64();
                    files.roots =
                        serde_json::from_value(metadata["roots"].clone()).unwrap_or_default();
                    files.truncated = metadata["truncated"].as_bool().unwrap_or(false);
                }
                Ok(())
            };
            if let Err(error) = attach() {
                log::warn!("持久化搜索索引不可用：{error}");
            }
        }
        *self.usage.lock().unwrap_or_else(|error| error.into_inner()) = Some(open.store);
    }

    pub fn usage_records(&self, limit: usize) -> Result<Vec<UsageRecord>, crate::error::HostError> {
        // 禁用插件只是隐藏候选，仍需保留它的历史记录。
        let plugin_commands = self
            .plugins
            .installed
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .values()
            .flat_map(|plugin| plugin.commands.iter().map(|command| command.id.clone()))
            .collect();
        let file_roots = {
            let settings = self
                .settings
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            if settings.value.file_search_enabled {
                settings.value.file_search_directories.clone()
            } else {
                Vec::new()
            }
        };
        let index = self.apps.read().unwrap_or_else(|error| error.into_inner());
        let apps = (index.scanned_at.is_some() && !index.indexing && index.error.is_none())
            .then_some(&index.apps);
        let guard = self.usage.lock().unwrap_or_else(|error| error.into_inner());
        match guard.as_ref() {
            Some(store) => {
                store.prune_invalid(apps, &file_roots, &plugin_commands)?;
                store.list(limit)
            }
            None => Ok(Vec::new()),
        }
    }

    pub fn remove_usage(&self, key: &str) -> Result<(), crate::error::HostError> {
        let guard = self.usage.lock().unwrap_or_else(|error| error.into_inner());
        if let Some(store) = guard.as_ref() {
            store.remove(key)?;
        }
        Ok(())
    }

    pub fn record_usage(
        &self,
        request: &UsageRecordRequest,
    ) -> Result<UsageRecord, crate::error::HostError> {
        let guard = self.usage.lock().unwrap_or_else(|error| error.into_inner());
        let Some(store) = guard.as_ref() else {
            return Err(crate::error::HostError::new(
                crate::usage::USAGE_IO,
                "使用记录库不可用",
            ));
        };
        store.record(request)
    }

    pub fn usage_count(&self) -> u64 {
        let guard = self.usage.lock().unwrap_or_else(|error| error.into_inner());
        guard
            .as_ref()
            .and_then(|store| store.count().ok())
            .unwrap_or(0)
    }
}

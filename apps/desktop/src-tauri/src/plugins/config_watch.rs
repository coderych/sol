use super::{config, sessions};
use crate::{
    error::{HostError, HostResult},
    state::AppState,
};
use notify::{Event, EventKind, RecursiveMode, Watcher};
use serde_json::json;
use std::{
    path::Path,
    sync::mpsc,
    time::{Duration, Instant},
};
use tauri::{AppHandle, Emitter, Manager};

fn relevant(event: &Event, directory: &Path) -> bool {
    if matches!(event.kind, EventKind::Access(_)) {
        return false;
    }
    event.need_rescan()
        || event.paths.iter().any(|path| {
            path == directory
                || (path.parent() == Some(directory)
                    && path
                        .extension()
                        .is_some_and(|extension| extension == "json"))
        })
}

// 返回 false 表示安装/保存正在进行，稍后重试而不是丢弃本轮外部修改。
fn reload(app: &AppHandle, plugin_id: &str) -> bool {
    let state = app.state::<AppState>();
    let Ok(_mutation) = state.plugins.mutation.try_lock() else {
        return false;
    };
    let Ok(plugin) = super::installed(app, plugin_id) else {
        return true;
    };
    if !plugin.compatible {
        // 不兼容插件不读取、不投影配置。
        return true;
    }
    let result = (|| -> HostResult<()> {
        let root = crate::paths::root();
        super::activation::ensure_ready(&root, plugin_id)?;
        super::recover_settings(app, plugin_id)?;
        let plugin = super::installed(app, plugin_id)?;
        let file = config::path(&root, plugin_id);
        if !file.exists() && plugin.document.revision == 0 {
            return Ok(());
        }
        let candidate = config::read(&file)?;
        config::validate_document(&plugin.package.manifest, &candidate)?;
        if candidate.secret_refs != plugin.document.secret_refs {
            return Err(HostError::new(
                "CONFLICT",
                "凭据引用只能由宿主管理，请还原 secretRefs 后保存普通配置",
            ));
        }
        if candidate == plugin.document {
            return Ok(());
        }
        let commands = super::project(
            &plugin.package,
            &candidate.values,
            &super::active_locale(app),
        )?;
        let mut next = candidate.clone();
        next.revision = candidate
            .revision
            .max(plugin.document.revision)
            .checked_add(1)
            .ok_or_else(|| HostError::new("CONFLICT", "配置 revision 超出范围"))?;
        config::persist(&root, &plugin.package.manifest, &candidate, &next)?;
        let snapshot = json!({"revision":next.revision,"values":next.values});
        let mut installed = state
            .plugins
            .installed
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let current = installed
            .get_mut(plugin_id)
            .ok_or_else(|| HostError::new("NOT_FOUND", "插件已移除"))?;
        let dynamic: Vec<_> = current
            .commands
            .iter()
            .filter(|cmd| cmd.variant_id.as_deref() == Some("dynamic"))
            .cloned()
            .collect();
        let mut next_commands = commands;
        next_commands.extend(dynamic);
        current.document = next;
        current.commands = next_commands;
        drop(installed);
        crate::quick_actions::refresh_plugins(app);
        sessions::broadcast_plugin(app, plugin_id, "settings", &snapshot);
        let _ = app.emit("plugins:changed", ());
        Ok(())
    })();
    let mut errors = state
        .plugins
        .config_errors
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let changed = match result {
        Ok(()) => errors.remove(plugin_id).is_some(),
        Err(error) if errors.get(plugin_id) == Some(&error.message) => false,
        Err(error) => {
            errors.insert(plugin_id.into(), error.message);
            true
        }
    };
    drop(errors);
    if changed {
        let _ = app.emit("plugins:changed", ());
    }
    true
}

pub fn start(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        let result = (|| -> Result<(), Box<dyn std::error::Error>> {
            let root = crate::paths::root().canonicalize()?;
            let directory = crate::paths::plugin_settings_dir(&root);
            let parent = directory.parent().map(Path::to_path_buf);
            std::fs::create_dir_all(&directory)?;
            let (sender, receiver) = mpsc::sync_channel(1);
            let events = sender.clone();
            let watched = directory.clone();
            let mut watcher = notify::recommended_watcher(move |event: notify::Result<Event>| {
                if event
                    .as_ref()
                    .map_or(true, |event| relevant(event, &watched))
                {
                    let _ = events.try_send(());
                }
            })?;
            // 父目录事件可以恢复被删除、替换的 data/settings 目录，也能发现 settings 目录本身被重命名。
            watcher.watch(&root, RecursiveMode::NonRecursive)?;
            if let Some(parent) = &parent {
                let _ = watcher.watch(parent, RecursiveMode::NonRecursive);
            }
            watcher.watch(&directory, RecursiveMode::NonRecursive)?;
            let _ = sender.try_send(());
            while receiver.recv().is_ok() {
                let deadline = Instant::now() + Duration::from_millis(750);
                while Instant::now() < deadline
                    && receiver.recv_timeout(Duration::from_millis(150)).is_ok()
                {}
                let _ = watcher.unwatch(&directory);
                if directory.is_dir()
                    && watcher
                        .watch(&directory, RecursiveMode::NonRecursive)
                        .is_err()
                {
                    // 编辑器可能在检查目录后再次替换它；保留父目录监听并重试。
                    let _ = sender.try_send(());
                }
                let ids: Vec<_> = app
                    .state::<AppState>()
                    .plugins
                    .installed
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .keys()
                    .cloned()
                    .collect();
                if ids.iter().any(|id| !reload(&app, id)) {
                    let _ = sender.try_send(());
                }
            }
            Ok(())
        })();
        if result.is_err() {
            log::warn!("插件配置监听不可用，手动修改需要重启后加载");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use notify::event::{AccessKind, CreateKind, ModifyKind};
    #[test]
    fn only_configuration_changes_and_directory_replacement_trigger_reload() {
        let directory = Path::new("data/settings");
        assert!(relevant(
            &Event::new(EventKind::Create(CreateKind::File))
                .add_path(directory.join("plugin.json")),
            directory
        ));
        assert!(relevant(
            &Event::new(EventKind::Modify(ModifyKind::Any)).add_path(directory.into()),
            directory
        ));
        assert!(!relevant(
            &Event::new(EventKind::Access(AccessKind::Any)).add_path(directory.join("plugin.json")),
            directory
        ));
        assert!(!relevant(
            &Event::new(EventKind::Modify(ModifyKind::Any))
                .add_path(directory.join("temporary.tmp")),
            directory
        ));
        assert!(!relevant(
            &Event::new(EventKind::Modify(ModifyKind::Any))
                .add_path(Path::new("data/settings.json").into()),
            directory
        ));
    }
}

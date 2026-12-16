use notify::{Event, EventKind, RecursiveMode, Watcher};
use std::{path::Path, sync::mpsc, time::Duration};
use tauri::{AppHandle, Manager};

fn relevant(event: &Event, file: &Path) -> bool {
    !matches!(event.kind, EventKind::Access(_))
        && (event.need_rescan() || event.paths.iter().any(|path| path == file))
}

pub fn start(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        let result = (|| -> Result<(), Box<dyn std::error::Error>> {
            let file = app
                .state::<crate::state::AppState>()
                .settings
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .file
                .clone();
            let (sender, receiver) = mpsc::sync_channel(1);
            let events = sender.clone();
            let watched = file.clone();
            let mut watcher = notify::recommended_watcher(move |event: notify::Result<Event>| {
                if event
                    .as_ref()
                    .map_or(true, |event| relevant(event, &watched))
                {
                    let _ = events.try_send(());
                }
            })?;
            // 监听父目录，编辑器原子替换或删除后重建 settings.json 仍有效。
            let parent = file.parent().ok_or("设置文件路径缺少父目录")?;
            watcher.watch(parent, RecursiveMode::NonRecursive)?;
            while receiver.recv().is_ok() {
                let deadline = std::time::Instant::now() + Duration::from_millis(750);
                while std::time::Instant::now() < deadline
                    && receiver.recv_timeout(Duration::from_millis(150)).is_ok()
                {}
                if !crate::settings_service::reload_external(&app) {
                    let _ = sender.try_send(());
                }
            }
            Ok(())
        })();
        if result.is_err() {
            log::warn!("宿主设置监听不可用，手动修改需要重启后加载");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use notify::event::{AccessKind, CreateKind, ModifyKind, RemoveKind};

    #[test]
    fn replacement_deletion_and_recreation_trigger_reload_but_other_files_do_not() {
        let file = Path::new("data/settings.json");
        for kind in [
            EventKind::Create(CreateKind::File),
            EventKind::Remove(RemoveKind::File),
            EventKind::Modify(ModifyKind::Any),
        ] {
            assert!(relevant(&Event::new(kind).add_path(file.into()), file));
        }
        assert!(!relevant(
            &Event::new(EventKind::Access(AccessKind::Any)).add_path(file.into()),
            file
        ));
        for other in [
            "data/.settings.tmp",
            "data/sol.db",
            "data/settings/plugin.json",
        ] {
            assert!(!relevant(
                &Event::new(EventKind::Modify(ModifyKind::Any)).add_path(other.into()),
                file
            ));
        }
    }
}

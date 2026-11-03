use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use notify::event::{MetadataKind, ModifyKind};
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};

fn relevant_event(event: &Event, roots: &[PathBuf]) -> bool {
    if event.need_rescan() {
        return true;
    }
    if matches!(
        event.kind,
        EventKind::Access(_) | EventKind::Modify(ModifyKind::Metadata(MetadataKind::AccessTime))
    ) {
        return false;
    }
    event.paths.is_empty()
        || event.paths.iter().any(|path| {
            roots
                .iter()
                .any(|root| path.starts_with(root) || root.starts_with(path))
        })
}

fn watch_paths(roots: &[PathBuf]) -> BTreeMap<PathBuf, RecursiveMode> {
    let mut paths = BTreeMap::new();
    for root in roots {
        // Watch an existing ancestor even when the index directory is missing.
        // The parent also reports deletion/replacement of an existing root.
        if let Some(parent) = root
            .parent()
            .and_then(|parent| parent.ancestors().find(|path| path.is_dir()))
        {
            paths
                .entry(parent.to_path_buf())
                .or_insert(RecursiveMode::NonRecursive);
        }
        if root.is_dir() {
            paths.insert(root.clone(), RecursiveMode::Recursive);
        }
    }
    paths
}

fn normalize_root(root: &Path) -> PathBuf {
    if let Some(parent) = root.ancestors().find(|path| path.is_dir()) {
        let canonical = parent
            .canonicalize()
            .unwrap_or_else(|_| parent.to_path_buf());
        return canonical.join(root.strip_prefix(parent).unwrap());
    }
    root.to_path_buf()
}

pub(super) struct IndexWatcher {
    watcher: RecommendedWatcher,
    roots: Vec<PathBuf>,
    watched: Vec<PathBuf>,
}

impl IndexWatcher {
    pub(super) fn new(
        roots: Vec<PathBuf>,
        on_change: impl Fn() + Send + 'static,
    ) -> notify::Result<Self> {
        let roots: Vec<_> = roots.iter().map(|root| normalize_root(root)).collect();
        let event_roots = roots.clone();
        let watcher =
            notify::recommended_watcher(move |result: notify::Result<Event>| match result {
                Ok(event) if relevant_event(&event, &event_roots) => on_change(),
                Err(error) => {
                    log::warn!("应用目录监听异常，将重新扫描：{error}");
                    on_change();
                }
                _ => {}
            })?;
        Ok(Self {
            watcher,
            roots,
            watched: Vec::new(),
        })
    }

    pub(super) fn refresh(&mut self) -> bool {
        // Re-register after each refresh: deleted/recreated roots may have the
        // same path while their previous OS watch is no longer valid.
        for path in self.watched.drain(..) {
            let _ = self.watcher.unwatch(&path);
        }
        for (path, mode) in watch_paths(&self.roots) {
            match self.watcher.watch(&path, mode) {
                Ok(()) => self.watched.push(path),
                Err(error) => {
                    log::warn!("无法监听应用目录 {}，保留兜底扫描：{error}", path.display())
                }
            }
        }
        !self.watched.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apps::test_support::TestDir;
    use notify::event::{AccessKind, CreateKind, Flag, RemoveKind, RenameMode};

    #[test]
    fn create_remove_modify_and_rename_events_trigger_index_refresh() {
        let root = PathBuf::from("Applications");
        for kind in [
            EventKind::Create(CreateKind::Any),
            EventKind::Remove(RemoveKind::Any),
            EventKind::Modify(ModifyKind::Any),
            EventKind::Modify(ModifyKind::Name(RenameMode::Both)),
        ] {
            let event = Event::new(kind).add_path(root.join("App.app"));
            assert!(relevant_event(&event, std::slice::from_ref(&root)));
        }
    }

    #[test]
    fn reads_access_time_changes_and_unrelated_sibling_paths_are_ignored() {
        let root = PathBuf::from("Applications");
        for kind in [
            EventKind::Access(AccessKind::Any),
            EventKind::Modify(ModifyKind::Metadata(MetadataKind::AccessTime)),
        ] {
            let event = Event::new(kind).add_path(root.join("App.app"));
            assert!(!relevant_event(&event, std::slice::from_ref(&root)));
        }
        let event = Event::new(EventKind::Create(CreateKind::File))
            .add_path(PathBuf::from("Documents/file.txt"));
        assert!(!relevant_event(&event, &[root]));
    }

    #[test]
    fn lost_events_and_directory_replacement_require_a_rescan() {
        let root = PathBuf::from("Applications/Nested");
        let event = Event::new(EventKind::Other).set_flag(Flag::Rescan);
        assert!(relevant_event(&event, std::slice::from_ref(&root)));
        let event = Event::new(EventKind::Remove(RemoveKind::Folder))
            .add_path(PathBuf::from("Applications"));
        assert!(relevant_event(&event, &[root]));
    }

    #[test]
    fn watch_plan_covers_existing_roots_and_the_ancestors_of_missing_roots() {
        let temp = TestDir::new();
        let root = temp.0.join("Applications");
        let paths = watch_paths(std::slice::from_ref(&root));
        assert_eq!(paths.get(&temp.0), Some(&RecursiveMode::NonRecursive));
        std::fs::create_dir(&root).unwrap();
        let paths = watch_paths(std::slice::from_ref(&root));
        assert_eq!(paths.get(&root), Some(&RecursiveMode::Recursive));
        assert_eq!(paths.get(&temp.0), Some(&RecursiveMode::NonRecursive));
    }
}

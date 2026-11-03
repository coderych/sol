use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::apps::{AppEntry, stable_id};
use crate::error::{APP_NOT_FOUND, HostError, HostResult};

#[cfg(target_os = "macos")]
pub fn application_dirs() -> Vec<PathBuf> {
    let mut roots = vec![
        PathBuf::from("/Applications"),
        PathBuf::from("/System/Applications"),
        PathBuf::from("/System/Library/CoreServices/Applications"),
    ];
    if let Some(home) = dirs::home_dir() {
        roots.push(home.join("Applications"));
    }
    roots
}

fn is_app_bundle(path: &Path) -> bool {
    path.is_dir()
        && path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("app"))
}

fn bundle_entry(path: &Path) -> Option<AppEntry> {
    let info = plist::Value::from_file(path.join("Contents/Info.plist")).ok()?;
    let info = info.as_dictionary()?;
    let executable = info.get("CFBundleExecutable")?.as_string()?;
    // 可执行文件必须位于 bundle 内，不能让元数据跳到外部路径。
    if executable.is_empty()
        || executable.contains(['/', '\\'])
        || matches!(executable, "." | "..")
        || !path.join("Contents/MacOS").join(executable).is_file()
    {
        return None;
    }
    let name = ["CFBundleDisplayName", "CFBundleName"]
        .iter()
        .filter_map(|key| info.get(key).and_then(plist::Value::as_string))
        .map(str::trim)
        .find(|name| !name.is_empty())
        .or_else(|| path.file_stem()?.to_str())?;
    let target = path.to_string_lossy().into_owned();
    Some(AppEntry {
        id: stable_id(&target, ""),
        name: name.to_string(),
        target: target.clone(),
        args: String::new(),
        working_dir: None,
        icon_target: Some(target),
        source: "app-bundle".into(),
    })
}

fn scan_roots(roots: &[PathBuf]) -> Vec<AppEntry> {
    let mut apps = BTreeMap::new();
    for root in roots.iter().filter(|root| root.is_dir()) {
        let mut entries = walkdir::WalkDir::new(root).max_depth(6).into_iter();
        while let Some(entry) = entries.next() {
            let Ok(entry) = entry else {
                continue;
            };
            if !is_app_bundle(entry.path()) {
                continue;
            }
            // .app 是索引边界，不把内部 helper、插件和框架作为独立应用。
            if entry.file_type().is_dir() {
                entries.skip_current_dir();
            }
            let path = entry
                .path()
                .canonicalize()
                .unwrap_or_else(|_| entry.path().to_path_buf());
            if let Some(app) = bundle_entry(&path) {
                apps.entry(app.id.clone()).or_insert(app);
            }
        }
    }
    apps.into_values().collect()
}

#[cfg(target_os = "macos")]
pub fn scan_apps() -> Result<Vec<AppEntry>, String> {
    Ok(scan_roots(&application_dirs()))
}

pub fn launch_command(entry: &AppEntry) -> HostResult<Command> {
    if !is_app_bundle(Path::new(&entry.target)) {
        return Err(HostError::new(
            APP_NOT_FOUND,
            "应用 bundle 不存在，可能已被移动或删除",
        ));
    }
    // Launch Services 负责激活现有实例；路径作为独立参数传递，不经过 shell。
    let mut command = Command::new("/usr/bin/open");
    command.arg("-a").arg(&entry.target);
    Ok(command)
}

#[cfg(target_os = "macos")]
pub fn clipboard_sequence() -> u64 {
    objc2::rc::autoreleasepool(|_| {
        objc2_app_kit::NSPasteboard::generalPasteboard().changeCount() as u64
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixture(PathBuf);

    impl Fixture {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "sol-macos-apps-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn bundle(&self, name: &str, binary: bool) -> PathBuf {
            let path = self.0.join(name);
            std::fs::create_dir_all(path.join("Contents/MacOS")).unwrap();
            let mut info = plist::Dictionary::new();
            info.insert("CFBundleExecutable".into(), "SolFixture".into());
            info.insert("CFBundleDisplayName".into(), "显示名称".into());
            info.insert("CFBundleName".into(), "Fallback".into());
            plist::Value::Dictionary(info)
                .to_file_xml(path.join("Contents/Info.plist"))
                .unwrap();
            if binary {
                std::fs::write(path.join("Contents/MacOS/SolFixture"), []).unwrap();
            }
            path
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            // Windows 的文件索引服务可能短暂占用夹具；清理失败不应覆盖测试结果。
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn scans_bundles_without_helpers_or_duplicates() {
        let fixture = Fixture::new();
        let bundle = fixture.bundle("Tools/示例 App.app", true);
        fixture.bundle("Tools/示例 App.app/Contents/Helper.app", true);
        fixture.bundle("Broken.app", false);
        fixture.bundle("NotABundle", true);
        let apps = scan_roots(&[fixture.0.clone(), fixture.0.join("Tools")]);
        assert_eq!(apps.len(), 1);
        assert_eq!(apps[0].name, "显示名称");
        assert_eq!(apps[0].source, "app-bundle");
        assert_eq!(Path::new(&apps[0].target), bundle.canonicalize().unwrap());
        assert_eq!(apps[0].icon_target.as_ref(), Some(&apps[0].target));
    }

    #[test]
    fn reads_binary_plists_and_falls_back_to_bundle_name() {
        let fixture = Fixture::new();
        let bundle = fixture.bundle("文件名称.app", true);
        let path = bundle.join("Contents/Info.plist");
        let mut info = plist::Value::from_file(&path).unwrap();
        let dictionary = info.as_dictionary_mut().unwrap();
        dictionary.remove("CFBundleDisplayName");
        info.to_file_binary(&path).unwrap();
        assert_eq!(bundle_entry(&bundle).unwrap().name, "Fallback");
        info.as_dictionary_mut().unwrap().remove("CFBundleName");
        info.to_file_binary(&path).unwrap();
        assert_eq!(bundle_entry(&bundle).unwrap().name, "文件名称");
    }

    #[test]
    fn rejects_broken_metadata_and_executable_path_traversal() {
        let fixture = Fixture::new();
        let bundle = fixture.bundle("Broken.app", true);
        let path = bundle.join("Contents/Info.plist");
        let mut info = plist::Value::from_file(&path).unwrap();
        info.as_dictionary_mut()
            .unwrap()
            .insert("CFBundleExecutable".into(), "../SolFixture".into());
        info.to_file_xml(&path).unwrap();
        assert!(bundle_entry(&bundle).is_none());
        std::fs::write(path, "invalid plist").unwrap();
        assert!(bundle_entry(&bundle).is_none());
    }

    #[test]
    fn launches_bundle_as_one_argument_without_a_shell() {
        let fixture = Fixture::new();
        let bundle = fixture.bundle("有空格 ' App.app", true);
        let entry = bundle_entry(&bundle).unwrap();
        let command = launch_command(&entry).unwrap();
        assert_eq!(command.get_program(), "/usr/bin/open");
        assert_eq!(
            command.get_args().collect::<Vec<_>>(),
            ["-a", entry.target.as_str()]
        );
        std::fs::remove_dir_all(bundle).unwrap();
        assert_eq!(launch_command(&entry).unwrap_err().code, APP_NOT_FOUND);
    }
}

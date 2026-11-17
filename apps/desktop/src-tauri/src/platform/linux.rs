use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::apps::{AppEntry, stable_id};
use crate::error::{APP_NOT_FOUND, HostError, HostResult};

pub(super) mod icons;
pub(crate) mod x11;

pub fn application_dirs() -> Vec<PathBuf> {
    let mut roots = vec![
        PathBuf::from("/usr/share/applications"),
        PathBuf::from("/usr/local/share/applications"),
        PathBuf::from("/var/lib/flatpak/exports/share/applications"),
    ];
    if let Some(data) = dirs::data_dir() {
        roots.push(data.join("applications"));
    }
    roots
}

fn parse_entry(path: &Path) -> Option<AppEntry> {
    let raw = std::fs::read_to_string(path).ok()?;
    let mut name = None;
    let mut exec = None;
    let mut icon = None;
    let mut is_application = false;
    let mut hidden = false;
    for line in raw.lines() {
        let line = line.trim();
        if let Some(value) = line.strip_prefix("Name=") {
            name.get_or_insert(value.trim().to_string());
        } else if let Some(value) = line.strip_prefix("Exec=") {
            exec = Some(value.trim().to_string());
        } else if let Some(value) = line.strip_prefix("Icon=") {
            icon = Some(value.trim().to_string());
        } else if line == "Type=Application" {
            is_application = true;
        } else if line == "NoDisplay=true" || line == "Hidden=true" {
            hidden = true;
        }
    }
    if !is_application || hidden {
        return None;
    }
    let (name, exec) = (name?, exec?);
    let mut parts = exec.split_whitespace();
    let target = parts.next()?.to_string();
    // Exec 中的 %U/%f 等占位符不是可执行参数，直接丢弃。
    let args = parts
        .filter(|part| !part.starts_with('%'))
        .collect::<Vec<_>>()
        .join(" ");
    Some(AppEntry {
        id: stable_id(&target, &args),
        name,
        target,
        args,
        working_dir: None,
        icon_target: icon,
        source: "app-paths".into(),
    })
}

pub fn scan_apps() -> Result<Vec<AppEntry>, String> {
    let mut apps: BTreeMap<String, AppEntry> = BTreeMap::new();
    for root in application_dirs() {
        let Ok(entries) = std::fs::read_dir(root) else {
            continue;
        };
        for entry in entries.flatten() {
            if entry.path().extension().is_some_and(|ext| ext == "desktop")
                && let Some(app) = parse_entry(&entry.path())
            {
                apps.entry(app.id.clone()).or_insert(app);
            }
        }
    }
    Ok(apps.into_values().collect())
}

pub fn launch_command(entry: &AppEntry) -> HostResult<std::process::Command> {
    if entry.target.trim().is_empty() {
        return Err(HostError::new(APP_NOT_FOUND, "桌面条目缺少可执行目标"));
    }
    let mut command = std::process::Command::new(&entry.target);
    if !entry.args.trim().is_empty() {
        command.args(entry.args.split_whitespace());
    }
    Ok(command)
}

pub fn clipboard_sequence() -> u64 {
    if crate::clipboard::wayland::active() {
        return crate::clipboard::wayland::current().unwrap_or(0);
    }
    crate::clipboard::sequence::current()
}

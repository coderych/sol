use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::apps::{AppEntry, stable_id};
use crate::error::{APP_NOT_FOUND, HostError, HostResult};

pub(super) mod icons;
pub(crate) mod x11;

pub fn application_dirs() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    let mut push_unique = |path: PathBuf| {
        if !roots.contains(&path) {
            roots.push(path);
        }
    };

    if let Ok(xdg_dirs) = std::env::var("XDG_DATA_DIRS") {
        for dir in std::env::split_paths(&xdg_dirs) {
            if !dir.as_os_str().is_empty() {
                push_unique(dir.join("applications"));
            }
        }
    }
    for dir in [
        "/usr/share/applications",
        "/usr/local/share/applications",
        "/var/lib/flatpak/exports/share/applications",
        "/var/lib/snapd/desktop/applications",
    ] {
        push_unique(PathBuf::from(dir));
    }
    if let Some(data) = dirs::data_dir() {
        push_unique(data.join("applications"));
        push_unique(data.join("flatpak/exports/share/applications"));
    }
    roots
}

fn split_exec_tokens(input: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut chars = input.chars().peekable();

    while let Some(ch) = chars.next() {
        if in_single {
            if ch == '\'' {
                in_single = false;
            } else {
                current.push(ch);
            }
        } else if in_double {
            if ch == '"' {
                in_double = false;
            } else if ch == '\\' {
                if let Some(next) = chars.next() {
                    current.push(next);
                }
            } else {
                current.push(ch);
            }
        } else {
            match ch {
                '\'' => in_single = true,
                '"' => in_double = true,
                '\\' => {
                    if let Some(next) = chars.next() {
                        current.push(next);
                    }
                }
                c if c.is_whitespace() => {
                    if !current.is_empty() {
                        tokens.push(std::mem::take(&mut current));
                    }
                }
                c => current.push(c),
            }
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

fn quote_arg(arg: &str) -> String {
    if arg.is_empty()
        || arg
            .chars()
            .any(|c| c.is_whitespace() || matches!(c, '"' | '\'' | '\\'))
    {
        let mut out = String::with_capacity(arg.len() + 2);
        out.push('"');
        for ch in arg.chars() {
            if matches!(ch, '"' | '\\') {
                out.push('\\');
            }
            out.push(ch);
        }
        out.push('"');
        out
    } else {
        arg.to_string()
    }
}

fn strip_field_codes(token: &str) -> Option<String> {
    if token.len() == 2 && token.starts_with('%') && token != "%%" {
        return None;
    }
    let mut out = String::with_capacity(token.len());
    let mut chars = token.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '%' {
            match chars.next() {
                Some('%') => out.push('%'),
                Some(_) => {}
                None => out.push('%'),
            }
        } else {
            out.push(ch);
        }
    }
    (!out.is_empty()).then_some(out)
}

fn linux_locale_candidates() -> Vec<String> {
    let mut out = Vec::new();
    let mut push_locale = |raw: &str| {
        let base = raw.split(['.', '@']).next().unwrap_or("").trim();
        if base.is_empty() || base.eq_ignore_ascii_case("c") || base.eq_ignore_ascii_case("posix") {
            return;
        }
        let normalized = base.replace('-', "_");
        if !out.contains(&normalized) {
            out.push(normalized.clone());
        }
        if let Some((lang, _)) = normalized.split_once('_') {
            let lang = lang.to_string();
            if !lang.is_empty() && !out.contains(&lang) {
                out.push(lang);
            }
        }
    };
    if let Ok(language) = std::env::var("LANGUAGE") {
        for part in language.split(':') {
            push_locale(part);
        }
    }
    for key in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(value) = std::env::var(key) {
            push_locale(&value);
        }
    }
    out
}

fn parse_entry(path: &Path) -> Option<AppEntry> {
    let raw = std::fs::read_to_string(path).ok()?;
    let locales = linux_locale_candidates();
    let mut in_desktop_entry = false;
    let mut default_name = None;
    let mut localized_names: Vec<(String, String)> = Vec::new();
    let mut extra_keywords: Vec<String> = Vec::new();
    let mut exec = None;
    let mut icon = None;
    let mut working_dir = None;
    let mut is_application = false;
    let mut hidden = false;

    for line in raw.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            in_desktop_entry = line == "[Desktop Entry]";
            continue;
        }
        if !in_desktop_entry {
            continue;
        }
        if let Some(value) = line.strip_prefix("Name=") {
            let trimmed = value.trim();
            if !trimmed.is_empty() {
                default_name.get_or_insert_with(|| trimmed.to_string());
            }
        } else if let Some(rest) = line.strip_prefix("Name[")
            && let Some((locale, value)) = rest.split_once("]=")
        {
            let trimmed = value.trim();
            if !trimmed.is_empty() {
                localized_names.push((locale.trim().to_string(), trimmed.to_string()));
            }
        } else if let Some(value) = line.strip_prefix("GenericName=") {
            let trimmed = value.trim();
            if !trimmed.is_empty() {
                extra_keywords.push(trimmed.to_string());
            }
        } else if let Some(rest) = line.strip_prefix("GenericName[")
            && let Some((locale, value)) = rest.split_once("]=")
        {
            let trimmed = value.trim();
            if !trimmed.is_empty() && locales.iter().any(|l| l == locale.trim()) {
                extra_keywords.push(trimmed.to_string());
            }
        } else if let Some(value) = line.strip_prefix("Keywords=") {
            extra_keywords.extend(
                value
                    .split(';')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string),
            );
        } else if let Some(rest) = line.strip_prefix("Keywords[")
            && let Some((locale, value)) = rest.split_once("]=")
        {
            if locales.iter().any(|l| l == locale.trim()) {
                extra_keywords.extend(
                    value
                        .split(';')
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string),
                );
            }
        } else if let Some(value) = line.strip_prefix("Exec=") {
            exec = Some(value.trim().to_string());
        } else if let Some(value) = line.strip_prefix("Icon=") {
            icon = Some(value.trim().to_string());
        } else if let Some(value) = line.strip_prefix("Path=") {
            let trimmed = value.trim();
            if !trimmed.is_empty() {
                working_dir = Some(trimmed.to_string());
            }
        } else if line == "Type=Application" {
            is_application = true;
        } else if line == "NoDisplay=true" || line == "Hidden=true" {
            hidden = true;
        }
    }
    if !is_application || hidden {
        return None;
    }
    let localized_name = locales.iter().find_map(|locale| {
        localized_names
            .iter()
            .find(|(key, _)| key == locale)
            .map(|(_, val)| val.clone())
    });
    let name = localized_name.or_else(|| default_name.clone())?;
    let exec = exec?;
    let mut keywords = Vec::new();
    let mut push_keyword = |value: &str| {
        let trimmed = value.trim();
        if trimmed.is_empty() || trimmed.eq_ignore_ascii_case(&name) {
            return;
        }
        if !keywords
            .iter()
            .any(|existing: &String| existing.eq_ignore_ascii_case(trimmed))
        {
            keywords.push(trimmed.to_string());
        }
    };
    if let Some(base) = &default_name {
        push_keyword(base);
    }
    for kw in &extra_keywords {
        push_keyword(kw);
    }
    let mut tokens = split_exec_tokens(&exec).into_iter();
    let target = tokens.next()?;
    if target.is_empty() {
        return None;
    }
    // Exec 中的 %U/%f 等占位符不是可执行参数，过滤并保留 %% 字面量与带空格参数。
    let args = tokens
        .filter_map(|part| strip_field_codes(&part))
        .map(|part| quote_arg(&part))
        .collect::<Vec<_>>()
        .join(" ");
    let working_dir = working_dir.filter(|dir| Path::new(dir).is_dir());
    Some(AppEntry {
        id: stable_id(&target, &args),
        name,
        keywords,
        target,
        args,
        working_dir,
        icon_target: icon,
        source: "app-paths".into(),
    })
}

pub fn scan_apps() -> Result<Vec<AppEntry>, String> {
    let mut apps: BTreeMap<String, AppEntry> = BTreeMap::new();
    for root in application_dirs() {
        if !root.is_dir() {
            continue;
        }
        for entry in walkdir::WalkDir::new(&root)
            .max_depth(4)
            .follow_links(true)
            .into_iter()
            .filter_map(Result::ok)
            .filter(|entry| entry.file_type().is_file())
        {
            if entry.path().extension().is_some_and(|ext| ext == "desktop")
                && let Some(app) = parse_entry(entry.path())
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
        command.args(split_exec_tokens(&entry.args));
    }
    if let Some(dir) = entry.working_dir.as_deref()
        && Path::new(dir).is_dir()
    {
        command.current_dir(dir);
    }
    Ok(command)
}

pub fn clipboard_sequence() -> u64 {
    if crate::clipboard::wayland::active() {
        return crate::clipboard::wayland::current().unwrap_or(0);
    }
    crate::clipboard::sequence::current()
}

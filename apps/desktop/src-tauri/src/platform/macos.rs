use std::collections::{BTreeMap, HashMap};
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

#[cfg(target_os = "macos")]
fn system_preferred_languages() -> Vec<String> {
    catch_exception("读取系统首选语言", || {
        objc2::rc::autoreleasepool(|_| {
            let languages = objc2_foundation::NSLocale::preferredLanguages();
            (0..languages.count())
                .map(|index| languages.objectAtIndex(index).to_string())
                .filter(|lang| !lang.trim().is_empty())
                .collect()
        })
    })
    .unwrap_or_default()
}

/// 将 macOS 系统首选语言（如 `zh-Hans-CN`、`en-US`）展开为 `.lproj` / `InfoPlist.loctable` 的匹配优先级列表。
fn language_candidates(preferred: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut push = |value: &str| {
        let trimmed = value.trim();
        if trimmed.is_empty() {
            return;
        }
        if !out
            .iter()
            .any(|existing: &String| existing.eq_ignore_ascii_case(trimmed))
        {
            out.push(trimmed.to_string());
        }
    };

    for raw in preferred {
        let normalized = raw.trim().replace('_', "-");
        if normalized.is_empty() {
            continue;
        }
        push(&normalized);
        push(&normalized.replace('-', "_"));

        let parts: Vec<&str> = normalized.split('-').filter(|p| !p.is_empty()).collect();
        let lang = parts.first().copied().unwrap_or("");
        let lower = normalized.to_ascii_lowercase();

        if parts.len() >= 2 {
            let first_two_dash = format!("{}-{}", parts[0], parts[1]);
            let first_two_under = format!("{}_{}", parts[0], parts[1]);
            push(&first_two_dash);
            push(&first_two_under);
        }
        if parts.len() >= 3 {
            let lang_region_under = format!("{}_{}", parts[0], parts[2]);
            let lang_region_dash = format!("{}-{}", parts[0], parts[2]);
            push(&lang_region_under);
            push(&lang_region_dash);
        }

        // macOS 旧版第三方应用常用 `zh_CN.lproj` / `zh_TW.lproj` / `Chinese.lproj` / `English.lproj`。
        if lower.starts_with("zh-hans") || lower == "zh-cn" || lower == "zh-sg" {
            for alias in ["zh-Hans", "zh_Hans", "zh_CN", "zh-CN", "zh", "Chinese"] {
                push(alias);
            }
        } else if lower.starts_with("zh-hant") || lower == "zh-tw" || lower == "zh-hk" {
            if lower.contains("-hk") || lower.contains("-mo") {
                for alias in [
                    "zh_HK", "zh-HK", "zh-Hant", "zh_Hant", "zh_TW", "zh-TW", "zh",
                ] {
                    push(alias);
                }
            } else {
                for alias in ["zh-Hant", "zh_Hant", "zh_TW", "zh-TW", "zh"] {
                    push(alias);
                }
            }
        } else if lang.eq_ignore_ascii_case("en") {
            for alias in ["en", "English", "Base"] {
                push(alias);
            }
        } else if !lang.is_empty() {
            push(lang);
        }
    }
    out
}

fn decode_utf16_bytes(bytes: &[u8], decode: fn([u8; 2]) -> u16) -> Option<String> {
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .copied()
        .map(decode)
        .collect();
    String::from_utf16(&units).ok()
}

fn decode_strings_bytes(bytes: &[u8]) -> Option<String> {
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return decode_utf16_bytes(rest, u16::from_le_bytes);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        return decode_utf16_bytes(rest, u16::from_be_bytes);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8(rest.to_vec()).ok();
    }
    if bytes.len() >= 4 && bytes.len().is_multiple_of(2) {
        let sample_len = bytes.len().min(64);
        let even_zeros = bytes[..sample_len]
            .iter()
            .step_by(2)
            .filter(|&&b| b == 0)
            .count();
        let odd_zeros = bytes[1..sample_len]
            .iter()
            .step_by(2)
            .filter(|&&b| b == 0)
            .count();
        if odd_zeros > sample_len / 6 && even_zeros == 0 {
            return decode_utf16_bytes(bytes, u16::from_le_bytes);
        }
        if even_zeros > sample_len / 6 && odd_zeros == 0 {
            return decode_utf16_bytes(bytes, u16::from_be_bytes);
        }
    }
    String::from_utf8(bytes.to_vec()).ok()
}

fn parse_apple_strings_text(text: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let chars: Vec<char> = text.chars().collect();
    let len = chars.len();
    let mut i = 0;

    let skip_ws_and_comments = |idx: &mut usize| {
        while *idx < len {
            let ch = chars[*idx];
            if ch.is_whitespace() {
                *idx += 1;
            } else if ch == '/' && *idx + 1 < len && chars[*idx + 1] == '/' {
                *idx += 2;
                while *idx < len && chars[*idx] != '\n' {
                    *idx += 1;
                }
            } else if ch == '/' && *idx + 1 < len && chars[*idx + 1] == '*' {
                *idx += 2;
                while *idx + 1 < len && !(chars[*idx] == '*' && chars[*idx + 1] == '/') {
                    *idx += 1;
                }
                *idx = (*idx + 2).min(len);
            } else {
                break;
            }
        }
    };

    let parse_token = |idx: &mut usize| -> Option<String> {
        if *idx >= len {
            return None;
        }
        if chars[*idx] == '"' {
            *idx += 1;
            let mut out = String::new();
            while *idx < len {
                let ch = chars[*idx];
                *idx += 1;
                if ch == '"' {
                    return Some(out);
                }
                if ch == '\\' && *idx < len {
                    let esc = chars[*idx];
                    *idx += 1;
                    match esc {
                        'n' => out.push('\n'),
                        'r' => out.push('\r'),
                        't' => out.push('\t'),
                        '"' => out.push('"'),
                        '\\' => out.push('\\'),
                        'u' | 'U' if *idx + 4 <= len => {
                            let hex: String = chars[*idx..*idx + 4].iter().collect();
                            if let Ok(code) = u32::from_str_radix(&hex, 16)
                                && let Some(decoded) = char::from_u32(code)
                            {
                                out.push(decoded);
                                *idx += 4;
                            } else {
                                out.push(esc);
                            }
                        }
                        other => out.push(other),
                    }
                } else {
                    out.push(ch);
                }
            }
            Some(out)
        } else {
            let start = *idx;
            while *idx < len
                && !chars[*idx].is_whitespace()
                && !matches!(chars[*idx], '=' | ';' | '"')
            {
                *idx += 1;
            }
            (*idx > start).then(|| chars[start..*idx].iter().collect())
        }
    };

    while i < len {
        skip_ws_and_comments(&mut i);
        let Some(key) = parse_token(&mut i) else {
            break;
        };
        skip_ws_and_comments(&mut i);
        if i >= len || chars[i] != '=' {
            while i < len && chars[i] != ';' {
                i += 1;
            }
            if i < len {
                i += 1;
            }
            continue;
        }
        i += 1;
        skip_ws_and_comments(&mut i);
        let Some(value) = parse_token(&mut i) else {
            break;
        };
        map.entry(key).or_insert(value);
        skip_ws_and_comments(&mut i);
        if i < len && chars[i] == ';' {
            i += 1;
        }
    }
    map
}

fn read_info_plist_strings(path: &Path) -> Option<HashMap<String, String>> {
    let bytes = std::fs::read(path).ok()?;
    if let Ok(value) = plist::from_bytes::<plist::Value>(&bytes)
        && let Some(dict) = value.as_dictionary()
    {
        let mut map = HashMap::new();
        for (k, v) in dict {
            if let Some(s) = v.as_string() {
                map.insert(k.clone(), s.to_string());
            }
        }
        return Some(map);
    }
    let text = decode_strings_bytes(&bytes)?;
    let parsed = parse_apple_strings_text(&text);
    (!parsed.is_empty()).then_some(parsed)
}

fn localized_name_from_map(map: &HashMap<String, String>) -> Option<String> {
    ["CFBundleDisplayName", "CFBundleName"]
        .iter()
        .filter_map(|key| map.get(*key))
        .map(|value| value.trim())
        .find(|value| !value.is_empty())
        .map(str::to_string)
}

fn localized_name_from_dict(dict: &plist::Dictionary) -> Option<String> {
    ["CFBundleDisplayName", "CFBundleName"]
        .iter()
        .filter_map(|key| dict.get(key).and_then(plist::Value::as_string))
        .map(str::trim)
        .find(|value| !value.is_empty())
        .map(str::to_string)
}

fn resolve_bundle_names(
    path: &Path,
    info: &plist::Dictionary,
    preferred_languages: &[String],
) -> Option<(String, Vec<String>)> {
    let resources = path.join("Contents/Resources");
    let loctable: Option<HashMap<String, plist::Dictionary>> =
        plist::Value::from_file(resources.join("InfoPlist.loctable"))
            .ok()
            .and_then(|value| value.into_dictionary())
            .map(|dict| {
                dict.into_iter()
                    .filter_map(|(k, v)| {
                        v.into_dictionary()
                            .map(|inner| (k.to_ascii_lowercase(), inner))
                    })
                    .collect()
            });

    let mut lproj_dirs: HashMap<String, PathBuf> = HashMap::new();
    if let Ok(entries) = std::fs::read_dir(&resources) {
        for entry in entries.flatten() {
            let entry_path = entry.path();
            if entry_path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("lproj"))
                && let Some(stem) = entry_path.file_stem().and_then(|s| s.to_str())
            {
                lproj_dirs.insert(stem.to_ascii_lowercase(), entry_path);
            }
        }
    }

    let lookup_locale = |locale: &str| -> Option<String> {
        let key = locale.to_ascii_lowercase();
        if let Some(table) = &loctable
            && let Some(dict) = table.get(&key)
            && let Some(name) = localized_name_from_dict(dict)
        {
            return Some(name);
        }
        if let Some(dir) = lproj_dirs.get(&key)
            && let Some(strings) = read_info_plist_strings(&dir.join("InfoPlist.strings"))
            && let Some(name) = localized_name_from_map(&strings)
        {
            return Some(name);
        }
        None
    };

    let candidates = language_candidates(preferred_languages);
    let localized_primary = candidates.iter().find_map(|locale| lookup_locale(locale));
    let plist_display = info
        .get("CFBundleDisplayName")
        .and_then(plist::Value::as_string)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let plist_name = info
        .get("CFBundleName")
        .and_then(plist::Value::as_string)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let file_stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let primary = localized_primary
        .or_else(|| plist_display.map(str::to_string))
        .or_else(|| plist_name.map(str::to_string))
        .or_else(|| file_stem.map(str::to_string))?;

    // 保留应用自身的原始名称、其他首选语言/英文名及 bundle 文件名，保证中英文双向可搜索。
    let mut keywords = Vec::new();
    let mut push_keyword = |value: &str| {
        let trimmed = value.trim();
        if trimmed.is_empty() || trimmed.eq_ignore_ascii_case(&primary) {
            return;
        }
        if !keywords
            .iter()
            .any(|existing: &String| existing.eq_ignore_ascii_case(trimmed))
        {
            keywords.push(trimmed.to_string());
        }
    };

    if let Some(value) = plist_display {
        push_keyword(value);
    }
    if let Some(value) = plist_name {
        push_keyword(value);
    }
    if let Some(value) = file_stem {
        push_keyword(value);
    }
    let dev_region = info
        .get("CFBundleDevelopmentRegion")
        .and_then(plist::Value::as_string)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    for locale in ["en", "en_US", "en-US", "English", "Base"]
        .into_iter()
        .chain(dev_region)
    {
        if let Some(name) = lookup_locale(locale) {
            push_keyword(&name);
        }
    }
    for locale in &candidates {
        if let Some(name) = lookup_locale(locale) {
            push_keyword(&name);
        }
    }

    Some((primary, keywords))
}

fn is_app_bundle(path: &Path) -> bool {
    path.is_dir()
        && path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("app"))
}

fn bundle_entry_with_languages(path: &Path, preferred_languages: &[String]) -> Option<AppEntry> {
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
    let (name, keywords) = resolve_bundle_names(path, info, preferred_languages)?;
    let target = path.to_string_lossy().into_owned();
    Some(AppEntry {
        id: stable_id(&target, ""),
        name,
        keywords,
        target: target.clone(),
        args: String::new(),
        working_dir: None,
        icon_target: Some(target),
        source: "app-bundle".into(),
    })
}

#[cfg(test)]
fn bundle_entry(path: &Path) -> Option<AppEntry> {
    bundle_entry_with_languages(path, &[])
}

fn scan_roots_with_languages(
    roots: &[PathBuf],
    extra_bundles: &[PathBuf],
    preferred_languages: &[String],
) -> Vec<AppEntry> {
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
            if let Some(app) = bundle_entry_with_languages(&path, preferred_languages) {
                apps.entry(app.id.clone()).or_insert(app);
            }
        }
    }
    for extra in extra_bundles {
        if !is_app_bundle(extra) {
            continue;
        }
        let path = extra.canonicalize().unwrap_or_else(|_| extra.to_path_buf());
        if let Some(app) = bundle_entry_with_languages(&path, preferred_languages) {
            apps.entry(app.id.clone()).or_insert(app);
        }
    }
    apps.into_values().collect()
}

#[cfg(test)]
fn scan_roots(roots: &[PathBuf]) -> Vec<AppEntry> {
    scan_roots_with_languages(roots, &[], &[])
}

#[cfg(target_os = "macos")]
pub fn scan_apps() -> Result<Vec<AppEntry>, String> {
    let preferred = system_preferred_languages();
    let extra = [PathBuf::from("/System/Library/CoreServices/Finder.app")];
    Ok(scan_roots_with_languages(
        &application_dirs(),
        &extra,
        &preferred,
    ))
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
    if !entry.args.trim().is_empty() {
        command.arg("--args").args(entry.args.split_whitespace());
    }
    Ok(command)
}

#[cfg(target_os = "macos")]
pub fn clipboard_sequence() -> u64 {
    catch_exception("读取剪贴板序号", || {
        objc2::rc::autoreleasepool(|_| {
            objc2_app_kit::NSPasteboard::generalPasteboard().changeCount() as u64
        })
    })
    .unwrap_or(0)
}

/// 捕获 Objective-C 异常并记录原因：原生框架抛出的异常默认会终止进程，
/// 对通知、剪贴板这类可选能力必须降级为可忽略的失败。
#[cfg(target_os = "macos")]
pub fn catch_exception<R>(label: &str, action: impl FnOnce() -> R) -> Option<R> {
    match objc2::exception::catch(std::panic::AssertUnwindSafe(action)) {
        Ok(value) => Some(value),
        Err(exception) => {
            let reason = exception
                .as_ref()
                .map(|exception| exception.to_string())
                .filter(|reason| !reason.is_empty())
                .unwrap_or_else(|| "未知 Objective-C 异常".into());
            log::error!("macOS {label}触发 Objective-C 异常：{reason}");
            None
        }
    }
}

/// 设置 macOS 应用图标：开发态未打包为 `.app` bundle 时系统默认显示空白文档图标，
/// 会影响台前调度（Stage Manager）、调度中心与程序坞最小化角标。
#[cfg(target_os = "macos")]
pub fn set_app_icon() {
    catch_exception("设置应用图标", || {
        objc2::rc::autoreleasepool(|_| {
            let Some(mtm) = objc2::MainThreadMarker::new() else {
                return;
            };
            let data =
                objc2_foundation::NSData::with_bytes(include_bytes!("../../icons/128x128@2x.png"));
            if let Some(image) =
                objc2_app_kit::NSImage::initWithData(objc2::AnyThread::alloc(), &data)
            {
                let app = objc2_app_kit::NSApplication::sharedApplication(mtm);
                unsafe {
                    app.setApplicationIconImage(Some(&image));
                }
            }
        });
    });
}

#[cfg(target_os = "macos")]
mod panel {
    use std::cell::RefCell;

    use objc2::{
        AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
        rc::Retained,
    };
    use objc2_app_kit::{
        NSApplication, NSApplicationActivationPolicy, NSBackingStoreType, NSBitmapFormat,
        NSBitmapImageRep, NSCalibratedRGBColorSpace, NSColor, NSCompositingOperation, NSCursor,
        NSFloatingWindowLevel, NSImage, NSNormalWindowLevel, NSPanel, NSRectFillUsingOperation,
        NSResponder, NSScreen, NSScreenSaverWindowLevel, NSStatusWindowLevel, NSView, NSWindow,
        NSWindowButton, NSWindowCollectionBehavior, NSWindowLevel, NSWindowSharingType,
        NSWindowStyleMask, NSWindowTitleVisibility,
    };
    use objc2_core_graphics::{CGDisplayBounds, CGEvent, CGMainDisplayID};
    use objc2_foundation::{NSObject, NSPoint, NSRect, NSSize};

    /// 在当前主线程同步创建的窗口直接以原生 `TaoPanel`（`NSPanel` 子类）分配，
    /// 从根源避免对已注册 AppKit KVO 观察者的 `NSWindow` 做跨类 `object_setClass`。
    pub fn with_panel_window<R>(action: impl FnOnce() -> R) -> R {
        tao::platform::macos::with_panel_window(action)
    }

    struct SolBackdropViewIvars {
        image: RefCell<Option<Retained<NSImage>>>,
    }

    define_class!(
        #[unsafe(super(NSView, NSResponder, NSObject))]
        #[thread_kind = objc2::MainThreadOnly]
        #[name = "SolBackdropView"]
        #[ivars = SolBackdropViewIvars]
        struct SolBackdropView;

        impl SolBackdropView {
            #[unsafe(method(isOpaque))]
            fn is_opaque(&self) -> bool {
                self.ivars().image.borrow().is_some()
            }

            #[unsafe(method(drawRect:))]
            fn draw_rect(&self, _dirty_rect: NSRect) {
                let bounds = self.bounds();
                let mask = NSColor::colorWithSRGBRed_green_blue_alpha(0.0, 0.0, 0.0, 0.42);
                if let Some(image) = self.ivars().image.borrow().as_ref() {
                    image.drawInRect_fromRect_operation_fraction(
                        bounds,
                        NSRect::ZERO,
                        NSCompositingOperation::Copy,
                        1.0,
                    );
                    mask.setFill();
                    NSRectFillUsingOperation(bounds, NSCompositingOperation::SourceOver);
                } else {
                    mask.setFill();
                    NSRectFillUsingOperation(bounds, NSCompositingOperation::Copy);
                }
            }

            #[unsafe(method(resetCursorRects))]
            fn reset_cursor_rects(&self) {
                let bounds = self.bounds();
                let cursor = NSCursor::crosshairCursor();
                self.addCursorRect_cursor(bounds, &cursor);
            }
        }
    );

    impl SolBackdropView {
        fn new(mtm: MainThreadMarker, frame: NSRect) -> Retained<Self> {
            let this = mtm.alloc::<Self>().set_ivars(SolBackdropViewIvars {
                image: RefCell::new(None),
            });
            unsafe { msg_send![super(this), initWithFrame: frame] }
        }

        fn set_image(&self, image: Option<Retained<NSImage>>) {
            *self.ivars().image.borrow_mut() = image;
            self.setNeedsDisplay(true);
        }
    }

    define_class!(
        #[unsafe(super(NSPanel, NSWindow, NSResponder, NSObject))]
        #[thread_kind = objc2::MainThreadOnly]
        #[name = "SolBackdropPanel"]
        struct SolBackdropPanel;

        impl SolBackdropPanel {
            #[unsafe(method(canBecomeKeyWindow))]
            fn can_become_key_window(&self) -> bool {
                false
            }

            #[unsafe(method(canBecomeMainWindow))]
            fn can_become_main_window(&self) -> bool {
                false
            }

            #[unsafe(method(constrainFrameRect:toScreen:))]
            fn constrain_frame_rect_to_screen(
                &self,
                frame_rect: NSRect,
                _screen: Option<&NSScreen>,
            ) -> NSRect {
                frame_rect
            }
        }
    );

    type LogicalRect = (f64, f64, f64, f64);

    struct BackdropEntry {
        panel: Retained<SolBackdropPanel>,
        view: Retained<SolBackdropView>,
        logical_rect: Option<LogicalRect>,
    }

    struct FrozenDisplay {
        rect: LogicalRect,
        image: Retained<NSImage>,
    }

    thread_local! {
        static BACKDROPS: RefCell<Vec<BackdropEntry>> = const { RefCell::new(Vec::new()) };
        static FROZEN_DISPLAYS: RefCell<Vec<FrozenDisplay>> = const { RefCell::new(Vec::new()) };
    }

    fn rects_match(a: LogicalRect, b: LogicalRect) -> bool {
        (a.0 - b.0).abs() <= 2.0
            && (a.1 - b.1).abs() <= 2.0
            && (a.2 - b.2).abs() <= 2.0
            && (a.3 - b.3).abs() <= 2.0
    }

    fn frozen_image_for_rect(rect: LogicalRect) -> Option<Retained<NSImage>> {
        FROZEN_DISPLAYS.with(|cache| {
            cache
                .borrow()
                .iter()
                .find(|item| rects_match(item.rect, rect))
                .map(|item| item.image.clone())
        })
    }

    fn rgba_to_ns_image(
        width: u32,
        height: u32,
        rgba: &[u8],
        logical_size: NSSize,
    ) -> Option<Retained<NSImage>> {
        let row_bytes = (width as usize).checked_mul(4)?;
        let expected = row_bytes.checked_mul(height as usize)?;
        if width == 0 || height == 0 || rgba.len() < expected {
            return None;
        }
        let rep = unsafe {
            NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bitmapFormat_bytesPerRow_bitsPerPixel(
                NSBitmapImageRep::alloc(),
                std::ptr::null_mut(),
                width as isize,
                height as isize,
                8,
                4,
                true,
                false,
                NSCalibratedRGBColorSpace,
                NSBitmapFormat::AlphaNonpremultiplied,
                row_bytes as isize,
                32,
            )
        }?;
        let dest = rep.bitmapData();
        if dest.is_null() {
            return None;
        }
        unsafe {
            std::ptr::copy_nonoverlapping(rgba.as_ptr(), dest, expected);
        }
        let image = NSImage::initWithSize(NSImage::alloc(), logical_size);
        image.addRepresentation(&rep);
        Some(image)
    }

    fn panel_collection_behavior() -> NSWindowCollectionBehavior {
        NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::FullScreenAuxiliary
            | NSWindowCollectionBehavior::Stationary
            | NSWindowCollectionBehavior::IgnoresCycle
    }

    /// 选区覆盖层使用 `NSScreenSaverWindowLevel`（1000），严格高于菜单栏（24）、状态栏（25）、
    /// 弹出菜单（101）、控制中心与通知中心，避免悬停顶部栏被系统劫持为箭头光标而无法选区。
    pub fn overlay_level(above: bool) -> NSWindowLevel {
        if above {
            NSScreenSaverWindowLevel
        } else {
            NSNormalWindowLevel
        }
    }

    /// 读取 Quartz 全局逻辑点（DIP）光标坐标：原点在主屏左上角，y 向下增大，
    /// 与 `CGDisplayBounds` 及 Tauri 逻辑坐标一致，避免多屏混合缩放偏差。
    pub fn cursor_logical_point() -> Option<(f64, f64)> {
        let event = CGEvent::new(None)?;
        let point = CGEvent::location(Some(&event));
        Some((point.x, point.y))
    }

    fn logical_to_cocoa_rect(x: f64, y: f64, width: f64, height: f64) -> NSRect {
        let main_height = CGDisplayBounds(CGMainDisplayID()).size.height;
        NSRect::new(
            NSPoint::new(x, main_height - y - height),
            NSSize::new(width, height),
        )
    }

    /// 为原生 `NSPanel` 配置非激活面板属性，避免显示或聚焦时激活整个应用引发
    /// 全屏 Space 切回桌面、左上角菜单栏切换为 Sol 或把其它独立窗带到前台。
    fn configure_panel_behavior(native: &NSWindow) -> bool {
        let Some(panel) = native.downcast_ref::<NSPanel>() else {
            log::warn!("目标窗口不是原生 NSPanel，跳过非激活面板属性配置");
            return false;
        };
        panel.setStyleMask(panel.styleMask() | NSWindowStyleMask::NonactivatingPanel);
        panel.setHidesOnDeactivate(false);
        panel.setBecomesKeyOnlyIfNeeded(false);
        panel.setAcceptsMouseMovedEvents(true);
        true
    }

    pub fn is_nonactivating_panel(native: &NSWindow) -> bool {
        native.downcast_ref::<NSPanel>().is_some()
            && native
                .styleMask()
                .contains(NSWindowStyleMask::NonactivatingPanel)
    }

    /// 从 Tauri 窗口安全读取 `NSWindow` 引用；仅对真实 `Wry` 运行时生效，避免 `MockRuntime` 的占位句柄。
    unsafe fn ns_window_ref<R: tauri::Runtime>(window: &tauri::Window<R>) -> Option<&NSWindow> {
        if std::any::TypeId::of::<R>() != std::any::TypeId::of::<tauri::Wry>() {
            return None;
        }
        let raw = window.ns_window().ok()?;
        unsafe { raw.cast::<NSWindow>().as_ref() }
    }

    pub fn configure_launcher_panel<R: tauri::Runtime>(window: &tauri::Window<R>) {
        let owner = window.clone();
        let _ = window.run_on_main_thread(move || {
            let Some(native) = (unsafe { ns_window_ref(&owner) }) else {
                return;
            };
            configure_panel_behavior(native);
            native.setCollectionBehavior(panel_collection_behavior());
            native.setLevel(NSFloatingWindowLevel);
            if native.isVisible() {
                native.orderFrontRegardless();
                if !native.isKeyWindow() {
                    native.makeKeyWindow();
                }
            }
        });
    }

    pub fn set_launcher_level<R: tauri::Runtime>(window: &tauri::Window<R>, floating: bool) {
        let owner = window.clone();
        let _ = window.run_on_main_thread(move || {
            let Some(native) = (unsafe { ns_window_ref(&owner) }) else {
                return;
            };
            native.setLevel(if floating {
                NSFloatingWindowLevel
            } else {
                NSNormalWindowLevel
            });
        });
    }

    pub fn prepare_launcher_for_show<R: tauri::Runtime>(window: &tauri::Window<R>) {
        let owner = window.clone();
        let _ = window.run_on_main_thread(move || {
            let Some(native) = (unsafe { ns_window_ref(&owner) }) else {
                return;
            };
            configure_panel_behavior(native);
            native.setCollectionBehavior(panel_collection_behavior());
            native.setLevel(NSFloatingWindowLevel);
        });
    }

    /// 预先将确认弹窗转换为非激活 `SolPanel`，避免显示或聚焦时激活整个应用把开发者工具等其他窗口带到前台。
    pub fn configure_confirm_panel<R: tauri::Runtime>(window: &tauri::Window<R>) {
        let owner = window.clone();
        let _ = window.run_on_main_thread(move || {
            let Some(native) = (unsafe { ns_window_ref(&owner) }) else {
                return;
            };
            configure_panel_behavior(native);
            native.setCollectionBehavior(panel_collection_behavior());
        });
    }

    /// 以非激活面板方式在所属父窗口之上展示确认弹窗并接收键盘焦点，不激活 `NSApp` 也不切换 Space。
    pub fn show_confirm_panel_on_main_thread<R: tauri::Runtime>(
        confirm: &tauri::Window<R>,
        owner: Option<&tauri::Window<R>>,
        owner_always_on_top: bool,
    ) {
        let Some(confirm_ns) = (unsafe { ns_window_ref(confirm) }) else {
            return;
        };
        configure_panel_behavior(confirm_ns);
        confirm_ns.setCollectionBehavior(panel_collection_behavior());
        let owner_level = owner
            .and_then(|w| unsafe { ns_window_ref(w) })
            .map(|ns| ns.level())
            .unwrap_or(NSNormalWindowLevel);
        let target_level = if owner_always_on_top || owner_level >= NSFloatingWindowLevel {
            owner_level.max(NSFloatingWindowLevel) + 1
        } else {
            owner_level
        };
        confirm_ns.setLevel(target_level);
        confirm_ns.orderFrontRegardless();
        if !confirm_ns.isKeyWindow() {
            confirm_ns.makeKeyWindow();
        }
    }

    pub fn sync_confirm_panel_level<R: tauri::Runtime>(
        confirm: &tauri::Window<R>,
        owner: Option<&tauri::Window<R>>,
        always_on_top: bool,
    ) {
        let Some(confirm_ns) = (unsafe { ns_window_ref(confirm) }) else {
            return;
        };
        let owner_level = owner
            .and_then(|w| unsafe { ns_window_ref(w) })
            .map(|ns| ns.level())
            .unwrap_or(NSNormalWindowLevel);
        let target_level = if always_on_top || owner_level >= NSFloatingWindowLevel {
            owner_level.max(NSFloatingWindowLevel) + 1
        } else {
            owner_level
        };
        confirm_ns.setLevel(target_level);
    }

    /// 同步配置选区面板与层级，确保随后的 `set_window_frame` 不会在面板就绪前被 AppKit 压到菜单栏下方。
    pub fn configure_overlay_panel<R: tauri::Runtime>(window: &tauri::Window<R>) {
        let _ = run_sync_on_main(window, |owner| {
            let Some(native) = (unsafe { ns_window_ref(owner) }) else {
                return;
            };
            configure_panel_behavior(native);
            native.setCollectionBehavior(panel_collection_behavior());
            native.setLevel(overlay_level(true));
        });
    }

    pub fn set_overlay_panel_mode<R: tauri::Runtime>(
        window: &tauri::Window<R>,
        above: bool,
    ) -> crate::error::HostResult<()> {
        let ok = run_sync_on_main(window, move |owner| {
            let Some(native) = (unsafe { ns_window_ref(owner) }) else {
                return false;
            };
            if above {
                configure_panel_behavior(native);
                native.setCollectionBehavior(panel_collection_behavior());
            } else {
                native.setStyleMask(native.styleMask() & !NSWindowStyleMask::NonactivatingPanel);
                native.setCollectionBehavior(NSWindowCollectionBehavior::Default);
            }
            native.setLevel(overlay_level(above));
            if above && native.isVisible() {
                native.orderFrontRegardless();
                if !native.ignoresMouseEvents() && !native.isKeyWindow() {
                    native.makeKeyWindow();
                }
            }
            true
        })
        .unwrap_or(false);
        if ok {
            Ok(())
        } else {
            Err(crate::error::HostError::new(
                "IO_ERROR",
                "设置选区窗口层级失败",
            ))
        }
    }

    /// 以非激活方式把选区覆盖层带到当前 Space、菜单栏与通知栏之上并接管键盘输入，
    /// 不调用 `NSApp.activateIgnoringOtherApps`，从而不切换全屏桌面也不改变左上角菜单栏。
    pub fn show_overlay_panel_on_main_thread<R: tauri::Runtime>(
        window: &tauri::Window<R>,
        ignore_cursor_events: bool,
    ) {
        let Some(native) = (unsafe { ns_window_ref(window) }) else {
            return;
        };
        configure_panel_behavior(native);
        native.setCollectionBehavior(panel_collection_behavior());
        native.setLevel(overlay_level(true));
        native.setIgnoresMouseEvents(ignore_cursor_events);
        native.orderFrontRegardless();
        if !ignore_cursor_events && !native.isKeyWindow() {
            native.makeKeyWindow();
        }
    }

    /// 若目标窗口是非激活 `SolPanel`，在主线程直接置前并设为 keyWindow，返回 `true` 通知调用方跳过
    /// `window.set_focus()`（避免 tao 调用 `NSApp.activateIgnoringOtherApps(YES)` 触发 Space 切换）。
    pub fn focus_panel_on_main_thread<R: tauri::Runtime>(window: &tauri::Window<R>) -> bool {
        let Some(native) = (unsafe { ns_window_ref(window) }) else {
            return false;
        };
        if !is_nonactivating_panel(native) {
            return false;
        }
        native.orderFrontRegardless();
        if !native.isKeyWindow() {
            native.makeKeyWindow();
        }
        true
    }

    fn run_sync_on_main<R: tauri::Runtime, T: Send + 'static>(
        window: &tauri::Window<R>,
        action: impl FnOnce(&tauri::Window<R>) -> T + Send + 'static,
    ) -> Option<T> {
        if MainThreadMarker::new().is_some() {
            return Some(action(window));
        }
        let owner = window.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        window
            .run_on_main_thread(move || {
                let _ = tx.send(action(&owner));
            })
            .ok()?;
        rx.recv().ok()
    }

    /// 以全局逻辑点（原点为主屏左上角）原子设置 Cocoa 窗口 frame，
    /// 避免分别调用 `set_position` 与 `set_size` 触发 AppKit 按左下角锚点垂直偏移以及跨屏缩放误差。
    pub fn set_window_frame<R: tauri::Runtime>(
        window: &tauri::Window<R>,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
    ) -> crate::error::HostResult<()> {
        let ok = run_sync_on_main(window, move |owner| {
            let Some(native) = (unsafe { ns_window_ref(owner) }) else {
                return false;
            };
            let rect = logical_to_cocoa_rect(x, y, width, height);
            native.setFrame_display(rect, true);
            if is_nonactivating_panel(native)
                && native.level() > NSStatusWindowLevel
                && native.isVisible()
            {
                native.orderFrontRegardless();
                if !native.ignoresMouseEvents() && !native.isKeyWindow() {
                    native.makeKeyWindow();
                }
            }
            true
        })
        .unwrap_or(false);
        if ok {
            Ok(())
        } else {
            Err(crate::error::HostError::new("IO_ERROR", "窗口边界更新失败"))
        }
    }

    /// 读取窗口当前全局逻辑点 frame（原点为主屏左上角），与 `set_window_frame` 同一坐标系。
    pub fn window_logical_frame<R: tauri::Runtime>(
        window: &tauri::Window<R>,
    ) -> Option<(f64, f64, f64, f64)> {
        run_sync_on_main(window, |owner| {
            let native = unsafe { ns_window_ref(owner)? };
            let frame = native.frame();
            let main_height = CGDisplayBounds(CGMainDisplayID()).size.height;
            Some((
                frame.origin.x,
                main_height - (frame.origin.y + frame.size.height),
                frame.size.width,
                frame.size.height,
            ))
        })?
    }

    /// 仅当覆盖层当前可见、高于状态栏且未开启鼠标穿透时返回其全局逻辑点 frame，
    /// 供多屏蒙版同步判断是否需要在其余显示器铺设暗色遮罩。
    pub fn overlay_active_logical_frame<R: tauri::Runtime>(
        window: &tauri::Window<R>,
    ) -> Option<(f64, f64, f64, f64)> {
        run_sync_on_main(window, |owner| {
            let native = unsafe { ns_window_ref(owner)? };
            if !native.isVisible()
                || native.level() <= NSStatusWindowLevel
                || native.ignoresMouseEvents()
            {
                return None;
            }
            let frame = native.frame();
            let main_height = CGDisplayBounds(CGMainDisplayID()).size.height;
            Some((
                frame.origin.x,
                main_height - (frame.origin.y + frame.size.height),
                frame.size.width,
                frame.size.height,
            ))
        })?
    }

    fn create_backdrop_entry(mtm: MainThreadMarker, rect: NSRect) -> BackdropEntry {
        let style = NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel;
        let panel: Retained<SolBackdropPanel> = unsafe {
            msg_send![
                SolBackdropPanel::alloc(mtm),
                initWithContentRect: rect,
                styleMask: style,
                backing: NSBackingStoreType::Buffered,
                defer: false,
            ]
        };
        let view = SolBackdropView::new(mtm, NSRect::new(NSPoint::new(0.0, 0.0), rect.size));
        panel.setContentView(Some(&view));
        unsafe { panel.setReleasedWhenClosed(false) };
        panel.setOpaque(false);
        panel.setBackgroundColor(Some(&NSColor::clearColor()));
        panel.setHasShadow(false);
        panel.setHidesOnDeactivate(false);
        panel.setBecomesKeyOnlyIfNeeded(false);
        panel.setIgnoresMouseEvents(false);
        panel.setAcceptsMouseMovedEvents(true);
        panel.setSharingType(NSWindowSharingType::None);
        panel.setCollectionBehavior(panel_collection_behavior());
        panel.setLevel(overlay_level(true));
        BackdropEntry {
            panel,
            view,
            logical_rect: None,
        }
    }

    fn apply_overlay_backdrops(mtm: MainThreadMarker, rects: &[(f64, f64, f64, f64)]) {
        if rects.is_empty() {
            FROZEN_DISPLAYS.with(|cache| cache.borrow_mut().clear());
        }
        BACKDROPS.with(|slot| {
            let mut entries = slot.borrow_mut();
            if rects.is_empty() {
                for entry in entries.iter_mut() {
                    entry.logical_rect = None;
                    entry.view.set_image(None);
                    entry.panel.orderOut(None);
                }
                return;
            }
            while entries.len() < rects.len() {
                let (x, y, w, h) = rects[entries.len()];
                entries.push(create_backdrop_entry(
                    mtm,
                    logical_to_cocoa_rect(x, y, w, h),
                ));
            }
            for (entry, &logical_rect) in entries.iter_mut().zip(rects.iter()) {
                let (x, y, w, h) = logical_rect;
                let rect = logical_to_cocoa_rect(x, y, w, h);
                entry.logical_rect = Some(logical_rect);
                entry
                    .panel
                    .setCollectionBehavior(panel_collection_behavior());
                entry.panel.setLevel(overlay_level(true));
                entry.panel.setFrame_display(rect, true);
                entry
                    .view
                    .setFrame(NSRect::new(NSPoint::new(0.0, 0.0), rect.size));
                entry.view.set_image(frozen_image_for_rect(logical_rect));
                entry.panel.invalidateCursorRectsForView(&entry.view);
                entry.panel.orderFrontRegardless();
            }
            for entry in entries.iter_mut().skip(rects.len()) {
                entry.logical_rect = None;
                entry.view.set_image(None);
                entry.panel.orderOut(None);
            }
        });
    }

    /// 缓存选区期间某块显示器的冻帧图像，并立即刷新覆盖该显示器的伴随蒙版，使全部屏幕同步冻结。
    pub fn cache_frozen_display<R: tauri::Runtime>(
        app: &tauri::AppHandle<R>,
        logical_rect: (f64, f64, f64, f64),
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    ) {
        if std::any::TypeId::of::<R>() != std::any::TypeId::of::<tauri::Wry>() {
            return;
        }
        let apply = move || {
            let logical_size = NSSize::new(logical_rect.2.max(1.0), logical_rect.3.max(1.0));
            let Some(image) = rgba_to_ns_image(width, height, &rgba, logical_size) else {
                return;
            };
            FROZEN_DISPLAYS.with(|cache| {
                let mut items = cache.borrow_mut();
                if let Some(existing) = items
                    .iter_mut()
                    .find(|item| rects_match(item.rect, logical_rect))
                {
                    existing.rect = logical_rect;
                    existing.image = image.clone();
                } else {
                    items.push(FrozenDisplay {
                        rect: logical_rect,
                        image: image.clone(),
                    });
                }
            });
            BACKDROPS.with(|slot| {
                let entries = slot.borrow();
                for entry in entries.iter() {
                    if entry
                        .logical_rect
                        .is_some_and(|rect| rects_match(rect, logical_rect))
                    {
                        entry.view.set_image(Some(image.clone()));
                    }
                }
            });
        };
        if MainThreadMarker::new().is_some() {
            apply();
            return;
        }
        let _ = app.run_on_main_thread(apply);
    }

    /// 同步多屏选区期间非活动显示器的原生暗色蒙版面板；传入空列表即隐藏全部伴随蒙版。
    pub fn set_overlay_backdrops<R: tauri::Runtime>(
        app: &tauri::AppHandle<R>,
        rects: Vec<(f64, f64, f64, f64)>,
    ) {
        if std::any::TypeId::of::<R>() != std::any::TypeId::of::<tauri::Wry>() {
            return;
        }
        if let Some(mtm) = MainThreadMarker::new() {
            apply_overlay_backdrops(mtm, &rects);
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        if app
            .run_on_main_thread(move || {
                if let Some(mtm) = MainThreadMarker::new() {
                    apply_overlay_backdrops(mtm, &rects);
                }
                let _ = tx.send(());
            })
            .is_ok()
        {
            let _ = rx.recv();
        }
    }

    /// 在同一主线程调用内原子完成「目标屏移动 + 非活动屏伴随蒙版切换」：
    /// 先为即将离开的显示器补上暗色伴随蒙版，再把主覆盖层移到新显示器并置前，最后收起新显示器上的旧伴随蒙版，
    /// 避免 WindowServer 在两次主线程派发之间合成出无蒙版的闪烁帧。
    pub fn set_overlay_frame_and_backdrops<R: tauri::Runtime>(
        window: &tauri::Window<R>,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
        backdrop_rects: Vec<(f64, f64, f64, f64)>,
    ) -> crate::error::HostResult<()> {
        let ok = run_sync_on_main(window, move |owner| {
            let Some(native) = (unsafe { ns_window_ref(owner) }) else {
                return false;
            };
            let Some(mtm) = MainThreadMarker::new() else {
                return false;
            };
            let visible_selection = is_nonactivating_panel(native)
                && native.level() > NSStatusWindowLevel
                && native.isVisible()
                && !native.ignoresMouseEvents();
            if visible_selection {
                // 先在非活动显示器（含即将离开的旧屏）铺好蒙版，再搬移主覆盖层，保证旧屏零裸露帧。
                apply_overlay_backdrops(mtm, &backdrop_rects);
            }
            let rect = logical_to_cocoa_rect(x, y, width, height);
            native.setFrame_display(rect, true);
            if is_nonactivating_panel(native)
                && native.level() > NSStatusWindowLevel
                && native.isVisible()
            {
                native.orderFrontRegardless();
                if !native.ignoresMouseEvents() && !native.isKeyWindow() {
                    native.makeKeyWindow();
                }
            }
            if !visible_selection {
                apply_overlay_backdrops(mtm, &[]);
            }
            true
        })
        .unwrap_or(false);
        if ok {
            Ok(())
        } else {
            Err(crate::error::HostError::new("IO_ERROR", "窗口边界更新失败"))
        }
    }

    /// 配置 macOS 独立窗口（插件分离窗口 / 独立设置窗口）为受管普通窗口：
    /// - 纳入台前调度（Stage Manager）与调度中心的独立窗口管理，不再作为无边框附属层叠到其它应用窗口组里；
    /// - 自定义标题栏模式下隐藏原生红黄绿按钮并保持透明全内容视图，视觉上与自定义 Header 完全一致。
    pub fn configure_detached_window<R: tauri::Runtime>(
        window: &tauri::Window<R>,
        system_chrome: bool,
    ) {
        let _ = run_sync_on_main(window, move |owner| {
            let Some(native) = (unsafe { ns_window_ref(owner) }) else {
                return;
            };
            native.setCollectionBehavior(
                NSWindowCollectionBehavior::Managed
                    | NSWindowCollectionBehavior::ParticipatesInCycle,
            );
            if !system_chrome {
                native.setTitlebarAppearsTransparent(true);
                native.setTitleVisibility(NSWindowTitleVisibility::Hidden);
                for kind in [
                    NSWindowButton::CloseButton,
                    NSWindowButton::MiniaturizeButton,
                    NSWindowButton::ZoomButton,
                ] {
                    if let Some(button) = native.standardWindowButton(kind) {
                        button.setHidden(true);
                    }
                }
                native.setOpaque(false);
                native.setBackgroundColor(Some(&NSColor::clearColor()));
                native.setHasShadow(true);
            }
        });
    }

    fn apply_app_icon_bytes(app: &NSApplication, icon_bytes: &[u8]) {
        let data = objc2_foundation::NSData::with_bytes(icon_bytes);
        if let Some(image) = NSImage::initWithData(AnyThread::alloc(), &data) {
            unsafe {
                app.setApplicationIconImage(Some(&image));
            }
            app.dockTile().display();
        }
    }

    fn apply_standalone_app_state(
        mtm: MainThreadMarker,
        has_visible_standalone: bool,
        icon_png: Option<&[u8]>,
        activate: bool,
    ) {
        let app = NSApplication::sharedApplication(mtm);
        let desired_policy = if has_visible_standalone {
            NSApplicationActivationPolicy::Regular
        } else {
            NSApplicationActivationPolicy::Accessory
        };
        let icon_bytes = icon_png.unwrap_or(include_bytes!("../../icons/128x128@2x.png"));
        apply_app_icon_bytes(&app, icon_bytes);
        if app.activationPolicy() != desired_policy {
            app.setActivationPolicy(desired_policy);
            apply_app_icon_bytes(&app, icon_bytes);
        }
        if activate {
            #[allow(deprecated)]
            app.activateIgnoringOtherApps(true);
        }
    }

    /// 按当前可见的独立窗口状态动态同步 macOS 激活策略与程序坞应用图标：
    /// - 存在可见独立窗口时切换为 Regular 策略，让台前调度为其分配独立舞台而非并入其它应用窗口组；
    /// - 同步程序坞图标为当前激活/可见分离插件的图标，关闭全部独立窗口后自动还原为 Sol 图标与 Accessory 策略。
    pub fn sync_standalone_app_state<R: tauri::Runtime>(
        app: &tauri::AppHandle<R>,
        has_visible_standalone: bool,
        icon_png: Option<Vec<u8>>,
        activate: bool,
    ) {
        if std::any::TypeId::of::<R>() != std::any::TypeId::of::<tauri::Wry>() {
            return;
        }
        if let Some(mtm) = MainThreadMarker::new() {
            super::catch_exception("同步独立窗口状态", || {
                objc2::rc::autoreleasepool(|_| {
                    apply_standalone_app_state(
                        mtm,
                        has_visible_standalone,
                        icon_png.as_deref(),
                        activate,
                    );
                });
            });
            return;
        }
        let _ = app.run_on_main_thread(move || {
            let Some(mtm) = MainThreadMarker::new() else {
                return;
            };
            super::catch_exception("同步独立窗口状态", || {
                objc2::rc::autoreleasepool(|_| {
                    apply_standalone_app_state(
                        mtm,
                        has_visible_standalone,
                        icon_png.as_deref(),
                        activate,
                    );
                });
            });
        });
    }
}

#[cfg(all(test, target_os = "macos"))]
pub use panel::overlay_level;
#[cfg(target_os = "macos")]
pub use panel::{
    cache_frozen_display, configure_confirm_panel, configure_detached_window,
    configure_launcher_panel, configure_overlay_panel, cursor_logical_point,
    focus_panel_on_main_thread, overlay_active_logical_frame, prepare_launcher_for_show,
    set_launcher_level, set_overlay_backdrops, set_overlay_frame_and_backdrops,
    set_overlay_panel_mode, set_window_frame, show_confirm_panel_on_main_thread,
    show_overlay_panel_on_main_thread, sync_confirm_panel_level, sync_standalone_app_state,
    window_logical_frame, with_panel_window,
};

/// 下载后未解除隔离的应用会被 macOS 放到临时路径运行，路径每次都变，
/// 辅助功能授权因此无法保存；发现时提示用户按正常方式安装。
#[cfg(target_os = "macos")]
pub fn warn_if_translocated(app: &tauri::AppHandle) {
    use tauri::Manager;
    let Some(path) = std::env::current_exe()
        .ok()
        .map(|path| path.to_string_lossy().into_owned())
        .filter(|path| path.contains("/AppTranslocation/"))
    else {
        return;
    };
    log::warn!("Sol 正从 macOS 临时隔离副本运行：{path}");
    let english = app
        .try_state::<crate::state::AppState>()
        .is_some_and(|state| {
            state
                .settings
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .value
                .language
                .starts_with("en")
        });
    let (title, message) = if english {
        (
            "Move Sol to Applications",
            "Sol is currently running from a temporary macOS App Translocation copy, so macOS cannot persist Accessibility permissions.\n\n\
             Move Sol.app to the Applications folder, run in Terminal:\n\
             xattr -cr /Applications/Sol.app\n\
             and reopen Sol.",
        )
    } else {
        (
            "请把 Sol 安装到「应用程序」",
            "Sol 目前从 macOS 的临时隔离副本中运行，系统无法保存辅助功能授权。\n\n\
             请把 Sol.app 移到「应用程序」文件夹，然后在终端执行：\n\
             xattr -cr /Applications/Sol.app\n\
             再重新打开 Sol。",
        )
    };
    use tauri_plugin_dialog::{DialogExt, MessageDialogButtons};
    app.dialog()
        .message(message)
        .title(title)
        .buttons(MessageDialogButtons::Ok)
        .show(|_| {});
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixture(PathBuf);

    impl Fixture {
        fn new() -> Self {
            static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "sol-macos-apps-{}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos(),
                NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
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

    #[test]
    fn reads_localized_strings_utf8_utf16_and_loctable_preserving_original_names() {
        let fixture = Fixture::new();

        // 1. UTF-8 无引号 key（类似 wechatwebdevtools.app）
        let devtools = fixture.bundle("wechatwebdevtools.app", true);
        let mut info = plist::Dictionary::new();
        info.insert("CFBundleExecutable".into(), "SolFixture".into());
        info.insert("CFBundleDisplayName".into(), "wechatwebdevtools".into());
        info.insert("CFBundleName".into(), "wechatwebdevtools".into());
        plist::Value::Dictionary(info)
            .to_file_xml(devtools.join("Contents/Info.plist"))
            .unwrap();
        std::fs::create_dir_all(devtools.join("Contents/Resources/zh_CN.lproj")).unwrap();
        std::fs::write(
            devtools.join("Contents/Resources/zh_CN.lproj/InfoPlist.strings"),
            "/* comment */\nCFBundleDisplayName = \"微信开发者工具\";\n",
        )
        .unwrap();
        std::fs::create_dir_all(devtools.join("Contents/Resources/en.lproj")).unwrap();
        std::fs::write(
            devtools.join("Contents/Resources/en.lproj/InfoPlist.strings"),
            "\"CFBundleDisplayName\" = \"Wechat Devtools\";\n",
        )
        .unwrap();

        let zh = bundle_entry_with_languages(&devtools, &["zh-Hans-CN".into()]).unwrap();
        assert_eq!(zh.name, "微信开发者工具");
        assert!(zh.keywords.contains(&"wechatwebdevtools".to_string()));
        assert!(zh.keywords.contains(&"Wechat Devtools".to_string()));

        let en = bundle_entry_with_languages(&devtools, &["en-US".into()]).unwrap();
        assert_eq!(en.name, "Wechat Devtools");
        assert!(en.keywords.contains(&"wechatwebdevtools".to_string()));

        // 2. UTF-16LE 带 BOM（类似 WeChat.app）
        let wechat = fixture.bundle("WeChat.app", true);
        let mut info = plist::Dictionary::new();
        info.insert("CFBundleExecutable".into(), "SolFixture".into());
        info.insert("CFBundleDisplayName".into(), "WeChat".into());
        plist::Value::Dictionary(info)
            .to_file_xml(wechat.join("Contents/Info.plist"))
            .unwrap();
        std::fs::create_dir_all(wechat.join("Contents/Resources/zh-Hans.lproj")).unwrap();
        let text = "\"CFBundleDisplayName\" = \"微信\";\n";
        let mut utf16 = vec![0xFFu8, 0xFE];
        for unit in text.encode_utf16() {
            utf16.extend_from_slice(&unit.to_le_bytes());
        }
        std::fs::write(
            wechat.join("Contents/Resources/zh-Hans.lproj/InfoPlist.strings"),
            utf16,
        )
        .unwrap();

        let zh_wechat = bundle_entry_with_languages(&wechat, &["zh-Hans-CN".into()]).unwrap();
        assert_eq!(zh_wechat.name, "微信");
        assert!(zh_wechat.keywords.contains(&"WeChat".to_string()));

        // 3. InfoPlist.loctable（macOS 系统应用如 Calculator / Finder）
        let calc = fixture.bundle("Calculator.app", true);
        let mut info = plist::Dictionary::new();
        info.insert("CFBundleExecutable".into(), "SolFixture".into());
        info.insert("CFBundleName".into(), "Calculator".into());
        plist::Value::Dictionary(info)
            .to_file_xml(calc.join("Contents/Info.plist"))
            .unwrap();
        std::fs::create_dir_all(calc.join("Contents/Resources")).unwrap();
        let mut zh_entry = plist::Dictionary::new();
        zh_entry.insert("CFBundleDisplayName".into(), "计算器".into());
        let mut en_entry = plist::Dictionary::new();
        en_entry.insert("CFBundleDisplayName".into(), "Calculator".into());
        let mut loctable = plist::Dictionary::new();
        loctable.insert("zh_CN".into(), plist::Value::Dictionary(zh_entry));
        loctable.insert("en".into(), plist::Value::Dictionary(en_entry));
        plist::Value::Dictionary(loctable)
            .to_file_binary(calc.join("Contents/Resources/InfoPlist.loctable"))
            .unwrap();

        let zh_calc = bundle_entry_with_languages(&calc, &["zh-Hans-CN".into()]).unwrap();
        assert_eq!(zh_calc.name, "计算器");
        assert!(zh_calc.keywords.contains(&"Calculator".to_string()));
    }

    #[test]
    fn decodes_utf16_le_and_be_strings_with_and_without_bom() {
        let sample = "\"CFBundleDisplayName\" = \"微信\";\n";
        let le_body: Vec<u8> = sample.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let be_body: Vec<u8> = sample.encode_utf16().flat_map(u16::to_be_bytes).collect();

        let mut le_bom = vec![0xFF, 0xFE];
        le_bom.extend_from_slice(&le_body);
        let mut be_bom = vec![0xFE, 0xFF];
        be_bom.extend_from_slice(&be_body);

        assert_eq!(decode_strings_bytes(&le_bom).as_deref(), Some(sample));
        assert_eq!(decode_strings_bytes(&be_bom).as_deref(), Some(sample));
        assert_eq!(decode_strings_bytes(&le_body).as_deref(), Some(sample));
        assert_eq!(decode_strings_bytes(&be_body).as_deref(), Some(sample));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn with_panel_window_guard_resets_nested_and_on_unwind() {
        let result = std::panic::catch_unwind(|| {
            panel::with_panel_window(|| {
                panic!("simulated panic inside panel scope");
            });
        });
        assert!(result.is_err());
        assert_eq!(panel::with_panel_window(|| 42), 42);
    }
}

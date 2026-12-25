use std::collections::BTreeMap;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::apps::{AppEntry, stable_id};
use crate::error::{APP_NOT_FOUND, HostError, HostResult};

fn known_folder_path(id: &windows::core::GUID) -> Option<PathBuf> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{KF_FLAG_DEFAULT, SHGetKnownFolderPath};
    unsafe {
        let raw = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let path = raw.to_string().ok().map(PathBuf::from);
        CoTaskMemFree(Some(raw.0.cast()));
        path
    }
}

pub fn application_dirs() -> Vec<PathBuf> {
    use windows::Win32::UI::Shell::{FOLDERID_ProgramData, FOLDERID_RoamingAppData};
    #[cfg(debug_assertions)]
    if let Some(root) = std::env::var_os("SOL_E2E_DATA_DIR") {
        return vec![start_menu_programs(PathBuf::from(root).join("roaming"))];
    }
    let roaming = known_folder_path(&FOLDERID_RoamingAppData)
        .or_else(|| std::env::var_os("APPDATA").map(PathBuf::from));
    let program_data = known_folder_path(&FOLDERID_ProgramData);
    let mut dirs = Vec::new();
    for base in [roaming, program_data].into_iter().flatten() {
        let candidate = start_menu_programs(base);
        if !dirs.contains(&candidate) {
            dirs.push(candidate);
        }
    }
    dirs
}

fn start_menu_programs(base: PathBuf) -> PathBuf {
    base.join("Microsoft")
        .join("Windows")
        .join("Start Menu")
        .join("Programs")
}

fn is_launchable_target(target: &str) -> bool {
    if target.starts_with("shell:") || target.starts_with('{') {
        return false;
    }
    let path = Path::new(target);
    if !path.is_file() {
        return false;
    }
    path.extension()
        .and_then(|extension| extension.to_str())
        .map(|extension| {
            matches!(
                extension.to_ascii_lowercase().as_str(),
                "exe" | "com" | "bat" | "cmd"
            )
        })
        .unwrap_or(false)
}

fn is_utility_shortcut(name: &str) -> bool {
    let lowered = name.to_lowercase();
    [
        "uninstall",
        "卸载",
        "readme",
        "帮助",
        "help",
        "website",
        "官网",
        "documentation",
    ]
    .iter()
    .any(|keyword| lowered.contains(keyword))
}

fn open_shortcut(path: &Path) -> Option<(lnk::ShellLink, String)> {
    let shortcut = lnk::ShellLink::open(path, lnk::encoding::WINDOWS_1252).ok()?;
    let target = shortcut.link_target()?;
    is_launchable_target(&target).then_some((shortcut, target))
}

fn scan_start_menu(roots: Vec<PathBuf>) -> Vec<AppEntry> {
    let mut by_id: BTreeMap<String, AppEntry> = BTreeMap::new();
    log::info!("开始菜单索引目录：{roots:?}");

    for root in roots {
        if !root.is_dir() {
            log::warn!("开始菜单目录不存在：{}", root.display());
            continue;
        }
        for entry in walkdir::WalkDir::new(&root)
            .max_depth(8)
            .into_iter()
            .filter_map(Result::ok)
            .filter(|entry| entry.file_type().is_file())
        {
            let path = entry.path();
            let is_shortcut = path
                .extension()
                .and_then(|extension| extension.to_str())
                .map(|extension| extension.eq_ignore_ascii_case("lnk"))
                .unwrap_or(false);
            if !is_shortcut {
                continue;
            }

            let Some((shortcut, target)) = open_shortcut(path) else {
                log::debug!("跳过无法解析或不可启动的快捷方式 {}", path.display());
                continue;
            };
            let Some(name) = path
                .file_stem()
                .and_then(|stem| stem.to_str())
                .map(str::trim)
                .filter(|name| !name.is_empty())
            else {
                continue;
            };
            if is_utility_shortcut(name) {
                continue;
            }

            let args = shortcut
                .string_data()
                .command_line_arguments()
                .clone()
                .unwrap_or_default();
            let id = stable_id(&target, &args);
            let candidate = AppEntry {
                id: id.clone(),
                name: name.to_string(),
                keywords: Vec::new(),
                target: target.clone(),
                args,
                working_dir: shortcut
                    .string_data()
                    .working_dir()
                    .clone()
                    .filter(|dir| Path::new(dir).is_dir()),
                // Shell 从快捷方式解析自定义图标及资源索引，不能取 .ico 的关联图标。
                icon_target: Some(path.to_string_lossy().into_owned()),
                source: "start-menu".into(),
            };

            match by_id.get(&id) {
                Some(existing) if existing.name.len() <= candidate.name.len() => {}
                _ => {
                    by_id.insert(id, candidate);
                }
            }
        }
    }

    by_id.into_values().collect()
}

pub fn scan_apps() -> Result<Vec<AppEntry>, String> {
    let mut apps = scan_start_menu(application_dirs());
    match store_apps() {
        Ok(store) => apps.extend(store),
        Err(error) => log::warn!("无法枚举商店应用：{error}"),
    }
    Ok(apps)
}

fn with_com<T>(run: impl FnOnce() -> windows::core::Result<T>) -> windows::core::Result<T> {
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
    let status = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    if status.is_err() && status != windows::Win32::Foundation::RPC_E_CHANGED_MODE {
        return Err(status.into());
    }
    let result = run();
    if status.is_ok() {
        unsafe {
            CoUninitialize();
        }
    }
    result
}

fn store_apps() -> windows::core::Result<Vec<AppEntry>> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{
        BHID_EnumItems, FOLDERID_AppsFolder, IEnumShellItems, IShellItem, KF_FLAG_DEFAULT,
        SHCreateItemInKnownFolder, SIGDN_DESKTOPABSOLUTEPARSING, SIGDN_NORMALDISPLAY,
    };
    with_com(|| unsafe {
        let folder: IShellItem = SHCreateItemInKnownFolder(
            &FOLDERID_AppsFolder,
            KF_FLAG_DEFAULT,
            windows::core::PCWSTR::null(),
        )?;
        let items: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
        let mut apps = Vec::new();
        loop {
            let mut next = [None];
            let mut fetched = 0;
            items.Next(&mut next, Some(&mut fetched))?;
            if fetched == 0 {
                break;
            }
            let Some(item) = next[0].take() else {
                break;
            };
            let read = |kind| -> windows::core::Result<String> {
                let raw = item.GetDisplayName(kind)?;
                let value = raw.to_string();
                CoTaskMemFree(Some(raw.0.cast()));
                Ok(value?)
            };
            let (Ok(name), Ok(parsing)) = (
                read(SIGDN_NORMALDISPLAY),
                read(SIGDN_DESKTOPABSOLUTEPARSING),
            ) else {
                continue;
            };
            let id = parsing.rsplit('\\').next().unwrap_or(&parsing);
            if !id.contains('!') {
                continue;
            }
            let target = format!("shell:AppsFolder\\{id}");
            apps.push(AppEntry {
                id: stable_id(&target, ""),
                name,
                keywords: Vec::new(),
                target,
                args: String::new(),
                working_dir: None,
                icon_target: None,
                source: "store".into(),
            });
        }
        Ok(apps)
    })
}

fn package_dirs(family: &str) -> Vec<PathBuf> {
    use windows::Win32::Storage::Packaging::Appx::{
        GetPackagePathByFullName, GetPackagesByPackageFamily,
    };
    use windows::core::{PCWSTR, PWSTR};
    let family: Vec<u16> = family.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let (mut count, mut length) = (0, 0);
        let _ = GetPackagesByPackageFamily(
            PCWSTR(family.as_ptr()),
            &mut count,
            None,
            &mut length,
            None,
        );
        if count == 0 {
            return Vec::new();
        }
        let mut names = vec![PWSTR::null(); count as usize];
        let mut buffer = vec![0u16; length as usize];
        if GetPackagesByPackageFamily(
            PCWSTR(family.as_ptr()),
            &mut count,
            Some(names.as_mut_ptr()),
            &mut length,
            Some(PWSTR(buffer.as_mut_ptr())),
        )
        .is_err()
        {
            return Vec::new();
        }
        names
            .into_iter()
            .filter_map(|name| {
                let mut length = 0;
                let _ = GetPackagePathByFullName(PCWSTR(name.0), &mut length, None);
                if length == 0 {
                    return None;
                }
                let mut path = vec![0u16; length as usize];
                GetPackagePathByFullName(
                    PCWSTR(name.0),
                    &mut length,
                    Some(PWSTR(path.as_mut_ptr())),
                )
                .ok()
                .ok()?;
                Some(PathBuf::from(String::from_utf16_lossy(
                    &path[..length as usize - 1],
                )))
            })
            .collect()
    }
}

fn manifest_logo(xml: &str, app_id: &str) -> Option<String> {
    use quick_xml::{Reader, events::Event};
    let mut reader = Reader::from_str(xml);
    let mut selected = false;
    loop {
        match reader.read_event().ok()? {
            Event::Start(tag) | Event::Empty(tag) => {
                if tag.local_name().as_ref() == "Application" {
                    selected = tag
                        .attributes()
                        .flatten()
                        .any(|a| a.key.as_ref() == "Id" && a.value.as_ref() == app_id);
                }
                if selected && tag.local_name().as_ref() == "VisualElements" {
                    for attribute in tag.attributes().flatten() {
                        if attribute.key.as_ref() == "Square44x44Logo" {
                            return attribute
                                .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                                .ok()
                                .map(|value| value.into_owned());
                        }
                    }
                }
            }
            Event::End(tag) if tag.local_name().as_ref() == "Application" => selected = false,
            Event::Eof => return None,
            _ => {}
        }
    }
}

fn logo_asset(package: &Path, logo: &str, size: u32, dark: bool) -> Option<PathBuf> {
    let base = package.join(logo.replace('\\', "/"));
    let directory = base.parent()?;
    let stem = base.file_stem()?.to_str()?.to_ascii_lowercase();
    let mut candidates = Vec::new();
    for entry in std::fs::read_dir(directory).ok()?.flatten() {
        let path = entry.path();
        let Some(name) = path.file_stem().and_then(|name| name.to_str()) else {
            continue;
        };
        let name = name.to_ascii_lowercase();
        if name != stem && !name.starts_with(&format!("{stem}.")) {
            continue;
        }
        let desired = if dark {
            "altform-unplated"
        } else {
            "altform-lightunplated"
        };
        let rank = if name.contains(desired) {
            0
        } else if name.contains("unplated") {
            1
        } else {
            2
        };
        let dimensions = image::image_dimensions(&path).ok();
        let Some((width, height)) = dimensions else {
            continue;
        };
        let resolution = width.min(height);
        candidates.push(((rank, resolution < size, resolution.abs_diff(size)), path));
    }
    candidates.sort_by_key(|(score, _)| *score);
    let path = candidates.into_iter().next()?.1.canonicalize().ok()?;
    path.starts_with(package.canonicalize().ok()?)
        .then_some(path)
}

fn package_icon(target: &str, size: u32, dark: bool) -> Option<image::RgbaImage> {
    let (family, app_id) = target.strip_prefix("shell:AppsFolder\\")?.split_once('!')?;
    for directory in package_dirs(family) {
        let Some(logo) = std::fs::read_to_string(directory.join("AppxManifest.xml"))
            .ok()
            .and_then(|xml| manifest_logo(&xml, app_id))
        else {
            continue;
        };
        let Some(path) = logo_asset(&directory, &logo, size, dark) else {
            continue;
        };
        let Ok(image) = image::open(path) else {
            continue;
        };
        let pixels = image.to_rgba8();
        let mut bounds = (pixels.width(), pixels.height(), 0, 0);
        for (x, y, _) in pixels
            .enumerate_pixels()
            .filter(|(_, _, pixel)| pixel[3] > 0)
        {
            bounds = (
                bounds.0.min(x),
                bounds.1.min(y),
                bounds.2.max(x + 1),
                bounds.3.max(y + 1),
            );
        }
        if bounds.2 == 0 {
            continue;
        }
        let cropped = image::imageops::crop_imm(
            &pixels,
            bounds.0,
            bounds.1,
            bounds.2 - bounds.0,
            bounds.3 - bounds.1,
        )
        .to_image();
        return Some(
            image::DynamicImage::ImageRgba8(cropped)
                .resize(size, size, image::imageops::FilterType::Lanczos3)
                .to_rgba8(),
        );
    }
    None
}

/// 文件、快捷方式与 AppsFolder 共用 Shell 图像工厂；以实际位图尺寸和 alpha 编码。
pub fn icon_png(target: &str, size: u32, dark: bool) -> HostResult<Vec<u8>> {
    if let Some(image) = package_icon(target, size, dark) {
        let mut output = std::io::Cursor::new(Vec::new());
        image
            .write_to(&mut output, image::ImageFormat::Png)
            .map_err(|error| HostError::with_detail("icon_failed", "无法编码应用图标", error))?;
        return Ok(output.into_inner());
    }
    use windows::Win32::Foundation::SIZE;
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::UI::Shell::{
        IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_ICONONLY,
    };
    // Shell 的解析名不接受文件 I/O 使用的扩展长度前缀；验证后的路径仅转换表示。
    let target = super::plain_path(Path::new(target))
        .to_string_lossy()
        .into_owned();
    let target: Vec<u16> = target.encode_utf16().chain(Some(0)).collect();
    let (width, height, mut pixels) = with_com(|| unsafe {
        let factory: IShellItemImageFactory =
            SHCreateItemFromParsingName(windows::core::PCWSTR(target.as_ptr()), None)?;
        let size = size.clamp(16, 1024) as i32;
        let bitmap = factory.GetImage(SIZE { cx: size, cy: size }, SIIGBF_ICONONLY)?;
        let result = (|| {
            let mut info = BITMAP::default();
            if GetObjectW(
                bitmap.into(),
                std::mem::size_of::<BITMAP>() as i32,
                Some((&mut info as *mut BITMAP).cast()),
            ) == 0
            {
                return Err(windows::core::Error::from_win32());
            }
            let (width, height) = (info.bmWidth as u32, info.bmHeight.unsigned_abs());
            let mut pixels = vec![0u8; (width * height * 4) as usize];
            let mut header = BITMAPINFO::default();
            header.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            header.bmiHeader.biWidth = width as i32;
            header.bmiHeader.biHeight = -(height as i32);
            header.bmiHeader.biPlanes = 1;
            header.bmiHeader.biBitCount = 32;
            header.bmiHeader.biCompression = BI_RGB.0;
            let dc = GetDC(None);
            let lines = GetDIBits(
                dc,
                bitmap,
                0,
                height,
                Some(pixels.as_mut_ptr().cast()),
                &mut header,
                DIB_RGB_COLORS,
            );
            ReleaseDC(None, dc);
            if lines == 0 {
                return Err(windows::core::Error::from_win32());
            }
            Ok((width, height, pixels))
        })();
        let _ = DeleteObject(bitmap.into());
        result
    })
    .map_err(|error| HostError::with_detail("icon_failed", "无法提取系统实体图标", error))?;
    // Shell 的位图是预乘 BGRA；PNG 使用直通 RGBA。
    let opaque = pixels.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 0);
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
        if opaque {
            pixel[3] = 255;
        } else if pixel[3] > 0 {
            for channel in 0..3 {
                pixel[channel] = ((pixel[channel] as u32 * 255) / pixel[3] as u32).min(255) as u8;
            }
        }
    }
    let image = image::RgbaImage::from_raw(width, height, pixels)
        .ok_or_else(|| HostError::new("icon_failed", "系统实体图标像素无效"))?;
    let mut output = std::io::Cursor::new(Vec::new());
    image
        .write_to(&mut output, image::ImageFormat::Png)
        .map_err(|error| HostError::with_detail("icon_failed", "无法编码系统实体图标", error))?;
    Ok(output.into_inner())
}

pub fn launch_command(entry: &AppEntry) -> HostResult<Command> {
    if entry.source == "store" && entry.target.starts_with("shell:AppsFolder\\") {
        let mut command = Command::new("explorer.exe");
        command.arg(&entry.target);
        return Ok(command);
    }
    let target = Path::new(&entry.target);
    if !target.is_file() {
        return Err(HostError::new(
            APP_NOT_FOUND,
            "启动目标不存在，可能已被移动或删除",
        ));
    }
    let mut command = Command::new(target);
    if !entry.args.trim().is_empty() {
        command.raw_arg(&entry.args);
    }
    if let Some(working_dir) = entry.working_dir.as_deref()
        && Path::new(working_dir).is_dir()
    {
        command.current_dir(working_dir);
    }

    Ok(command)
}

pub fn clipboard_sequence() -> u64 {
    unsafe { windows_sys::Win32::System::DataExchange::GetClipboardSequenceNumber() as u64 }
}

/// 使用 ShellExecuteW 打开默认目标，避免把路径拼进 cmd 命令行。
pub fn open_path(path: &Path) -> std::io::Result<()> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let to_wide =
        |value: &OsStr| -> Vec<u16> { value.encode_wide().chain(std::iter::once(0)).collect() };
    let operation = to_wide(OsStr::new("open"));
    let target = to_wide(path.as_os_str());
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            operation.as_ptr(),
            target.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    } as isize;
    if result <= 32 {
        return Err(std::io::Error::other(format!(
            "ShellExecuteW 返回 {result}"
        )));
    }
    Ok(())
}

/// 使用 Shell PIDL 打开父目录并选中目标，保留空格、逗号与非 ASCII 路径。
pub fn reveal_path(path: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{SHOpenFolderAndSelectItems, SHParseDisplayName};
    let text: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    with_com(|| unsafe {
        let mut pidl = std::ptr::null_mut();
        SHParseDisplayName(
            windows::core::PCWSTR(text.as_ptr()),
            None,
            &mut pidl,
            0,
            None,
        )?;
        let result = SHOpenFolderAndSelectItems(pidl, None, 0);
        CoTaskMemFree(Some(pidl.cast()));
        result
    })
    .map_err(std::io::Error::other)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcut_icons_preserve_custom_resources_and_launch_targets() {
        use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile};
        use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
        use windows::core::{HSTRING, Interface};

        let temp = std::env::temp_dir();
        let root = temp.join(format!(
            "sol-shortcut-icons-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&root).unwrap();
        let target = std::env::current_exe().unwrap();
        for (name, color) in [("Red", [220, 40, 20, 255]), ("Green", [20, 200, 40, 255])] {
            let icon = root.join(format!("自定义-{name}.ico"));
            image::RgbaImage::from_pixel(256, 256, image::Rgba(color))
                .save(&icon)
                .unwrap();
            let shortcut = root.join(format!("{name}.lnk"));
            with_com(|| unsafe {
                let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
                link.SetPath(&HSTRING::from(target.as_path()))?;
                link.SetArguments(&HSTRING::from(format!("--{name}")))?;
                link.SetIconLocation(&HSTRING::from(icon.as_path()), 0)?;
                let file: IPersistFile = link.cast()?;
                file.Save(&HSTRING::from(shortcut.as_path()), true)
            })
            .unwrap();
        }

        let apps = scan_start_menu(vec![root.clone()]);
        assert_eq!(apps.len(), 2);
        for (name, color) in [("Red", [220, 40, 20, 255]), ("Green", [20, 200, 40, 255])] {
            let entry = apps.iter().find(|entry| entry.name == name).unwrap();
            let shortcut = root.join(format!("{name}.lnk"));
            assert_eq!(entry.target, target.to_string_lossy());
            assert_eq!(entry.args, format!("--{name}"));
            assert_eq!(entry.icon_target.as_deref(), shortcut.to_str());
            let bytes = icon_png(shortcut.to_str().unwrap(), 96, false).unwrap();
            let image = image::load_from_memory(&bytes).unwrap().into_rgba8();
            assert_eq!(
                image.get_pixel(image.width() / 2, image.height() / 2).0,
                color
            );
        }
        assert!(root.is_absolute() && root.parent() == Some(temp.as_path()));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn manifest_selects_the_requested_application_and_theme_specific_unplated_asset() {
        let xml = r#"<Package xmlns:uap="urn:test"><Applications><Application Id="Other"><uap:VisualElements Square44x44Logo="wrong.png"/></Application><Application Id="App"><uap:VisualElements Square44x44Logo="Assets/Logo.png"/></Application></Applications></Package>"#;
        assert_eq!(
            manifest_logo(xml, "App").as_deref(),
            Some("Assets/Logo.png")
        );
        assert!(manifest_logo(xml, "Missing").is_none());
        let dir = std::env::temp_dir().join(format!("sol-logo-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("Assets")).unwrap();
        for name in [
            "Logo.png",
            "Logo.targetsize-96_altform-unplated.png",
            "Logo.targetsize-96_altform-lightunplated.png",
        ] {
            image::RgbaImage::new(96, 96)
                .save(dir.join("Assets").join(name))
                .unwrap();
        }
        assert!(
            logo_asset(&dir, "Assets/Logo.png", 96, false)
                .unwrap()
                .ends_with("Logo.targetsize-96_altform-lightunplated.png")
        );
        assert!(
            logo_asset(&dir, "Assets/Logo.png", 96, true)
                .unwrap()
                .ends_with("Logo.targetsize-96_altform-unplated.png")
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn store_apps_use_the_shell_activation_id_without_file_checks() {
        let entry = AppEntry {
            id: "store-test".into(),
            name: "商店应用".into(),
            keywords: Vec::new(),
            target: "shell:AppsFolder\\Microsoft.WindowsCalculator_8wekyb3d8bbwe!App".into(),
            args: String::new(),
            working_dir: None,
            icon_target: None,
            source: "store".into(),
        };
        let command = launch_command(&entry).unwrap();
        assert_eq!(command.get_program(), "explorer.exe");
        assert_eq!(
            command.get_args().collect::<Vec<_>>(),
            vec![std::ffi::OsStr::new(&entry.target)]
        );
    }

    #[test]
    fn utility_shortcuts_are_filtered() {
        assert!(is_utility_shortcut("Uninstall Chrome"));
        assert!(is_utility_shortcut("卸载微信"));
        assert!(!is_utility_shortcut("Google Chrome"));
        assert!(!is_utility_shortcut("Visual Studio Code"));
    }
}

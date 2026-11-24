#[cfg(target_os = "linux")]
mod linux;
#[cfg(any(target_os = "macos", test))]
mod macos;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
pub(crate) use linux::icons::{
    browser_icon, file_icon_png as icon_png, file_type_icon, system_icon,
};
#[cfg(target_os = "linux")]
pub(crate) use linux::x11;
#[cfg(target_os = "linux")]
pub use linux::{application_dirs, clipboard_sequence, scan_apps};
#[cfg(target_os = "macos")]
pub use macos::{application_dirs, clipboard_sequence, scan_apps};
#[cfg(windows)]
pub use windows::{application_dirs, clipboard_sequence, icon_png, scan_apps};

use crate::apps::AppEntry;
use crate::error::{APP_LAUNCH_FAILED, HostError, HostResult};

pub fn launch(entry: &AppEntry) -> HostResult<()> {
    #[cfg(windows)]
    {
        windows::launch_command(entry)?
            .spawn()
            .map(|_| ())
            .map_err(|error| HostError::io(APP_LAUNCH_FAILED, "应用启动失败", error))
    }
    #[cfg(target_os = "linux")]
    {
        linux::launch_command(entry)?
            .spawn()
            .map(|_| ())
            .map_err(|error| HostError::io(APP_LAUNCH_FAILED, "应用启动失败", error))
    }
    #[cfg(target_os = "macos")]
    {
        let output = macos::launch_command(entry)?
            .output()
            .map_err(|error| HostError::io(APP_LAUNCH_FAILED, "应用启动失败", error))?;
        if !output.status.success() {
            return Err(HostError::with_detail(
                APP_LAUNCH_FAILED,
                "Launch Services 无法启动应用",
                String::from_utf8_lossy(&output.stderr),
            ));
        }
        Ok(())
    }
}

/// 用系统默认程序打开路径或 http(s) 链接；参数独立传递，不经过 shell。
pub fn open_path(path: &std::path::Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        windows::open_path(path)
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("/usr/bin/open")
            .arg(path)
            .spawn()
            .map(|_| ())
    }
    #[cfg(target_os = "linux")]
    {
        std::process::Command::new("xdg-open")
            .arg(path)
            .spawn()
            .map(|_| ())
    }
}

/// 在文件管理器中定位目标。
pub fn reveal_path(path: &std::path::Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        windows::reveal_path(path)
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("/usr/bin/open")
            .arg("-R")
            .arg(path)
            .spawn()
            .map(|_| ())
    }
    #[cfg(target_os = "linux")]
    {
        let parent = path.parent().unwrap_or(path);
        std::process::Command::new("xdg-open")
            .arg(parent)
            .spawn()
            .map(|_| ())
    }
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
compile_error!("Sol 当前仅支持 Windows、macOS 与 Linux 桌面平台");

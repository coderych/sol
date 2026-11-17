use crate::error::HostResult;

pub fn install(window: &tauri::Window) -> HostResult<()> {
    #[cfg(windows)]
    {
        apply(window)?;
        let owner = window.clone();
        window.on_window_event(move |event| {
            if matches!(
                event,
                tauri::WindowEvent::Resized(_) | tauri::WindowEvent::ScaleFactorChanged { .. }
            ) && let Err(error) = apply(&owner)
            {
                log::warn!("插件窗口圆角更新失败：{}", error.code);
            }
        });
    }
    #[cfg(not(windows))]
    let _ = window; // Other platforms use the transparent shell and clipped page surfaces.
    Ok(())
}

pub fn update(window: &tauri::Window) -> HostResult<()> {
    #[cfg(windows)]
    return apply(window);
    #[cfg(not(windows))]
    {
        let _ = window;
        Ok(())
    }
}

#[cfg(windows)]
fn apply(window: &tauri::Window) -> HostResult<()> {
    use crate::error::HostError;
    use windows_sys::Win32::{
        Graphics::Gdi::{CreateRoundRectRgn, DeleteObject, SetWindowRgn},
        UI::WindowsAndMessaging::IsZoomed,
    };
    let hwnd = window
        .hwnd()
        .map_err(|_| HostError::new("IO_ERROR", "无法读取插件窗口"))?
        .0;
    let size = window
        .outer_size()
        .map_err(|_| HostError::new("IO_ERROR", "无法读取插件窗口尺寸"))?;
    let radius = (12. * window.scale_factor().unwrap_or(1.)).round() as i32;
    unsafe {
        if IsZoomed(hwnd) != 0 {
            SetWindowRgn(hwnd, std::ptr::null_mut(), 1);
            return Ok(());
        }
        let region = CreateRoundRectRgn(
            0,
            0,
            size.width as i32 + 1,
            size.height as i32 + 1,
            radius * 2,
            radius * 2,
        );
        if region.is_null() {
            return Err(HostError::new("IO_ERROR", "无法创建插件窗口圆角"));
        }
        if SetWindowRgn(hwnd, region, 1) == 0 {
            DeleteObject(region);
            return Err(HostError::new("IO_ERROR", "无法应用插件窗口圆角"));
        }
        // SetWindowRgn transfers ownership to Windows on success.
    }
    Ok(())
}

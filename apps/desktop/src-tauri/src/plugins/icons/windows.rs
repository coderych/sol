use super::{SystemObject, io};
use crate::error::{HostError, HostResult};
use std::path::PathBuf;
use windows_sys::Win32::{
    Graphics::Gdi::*,
    Storage::FileSystem::FILE_ATTRIBUTE_NORMAL,
    UI::{Shell::*, WindowsAndMessaging::*},
};

fn association(flags: u32, property: i32, source: &str) -> HostResult<String> {
    let source: Vec<u16> = source.encode_utf16().chain(Some(0)).collect();
    let mut output = vec![0u16; 32768];
    let mut length = output.len() as u32;
    if unsafe {
        AssocQueryStringW(
            flags,
            property,
            source.as_ptr(),
            std::ptr::null(),
            output.as_mut_ptr(),
            &mut length,
        )
    } != 0
        || length == 0
        || length as usize > output.len()
    {
        return Err(HostError::new(
            "NOT_FOUND",
            "系统未提供该对象的关联图标来源",
        ));
    }
    Ok(String::from_utf16_lossy(&output[..length as usize - 1]))
}
pub(super) fn default_browser() -> HostResult<PathBuf> {
    let executable = association(ASSOCF_IS_PROTOCOL, ASSOCSTR_EXECUTABLE, "http")?;
    super::super::files::checked(&PathBuf::from(executable))
}

struct Icon(HICON);
impl Drop for Icon {
    fn drop(&mut self) {
        unsafe {
            DestroyIcon(self.0);
        }
    }
}
fn raster(icon: Icon, size: u32) -> HostResult<Vec<u8>> {
    struct Canvas {
        dc: HDC,
        bitmap: HBITMAP,
        previous: HGDIOBJ,
    }
    impl Drop for Canvas {
        fn drop(&mut self) {
            unsafe {
                if !self.previous.is_null() && self.previous as isize != -1 {
                    SelectObject(self.dc, self.previous);
                }
                if !self.bitmap.is_null() {
                    DeleteObject(self.bitmap);
                }
                if !self.dc.is_null() {
                    DeleteDC(self.dc);
                }
            }
        }
    }
    let dc = unsafe { CreateCompatibleDC(std::ptr::null_mut()) };
    if dc.is_null() {
        return Err(io("dc"));
    }
    let mut canvas = Canvas {
        dc,
        bitmap: std::ptr::null_mut(),
        previous: std::ptr::null_mut(),
    };
    let mut info = BITMAPINFO::default();
    info.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    info.bmiHeader.biWidth = size as i32;
    info.bmiHeader.biHeight = -(size as i32);
    info.bmiHeader.biPlanes = 1;
    info.bmiHeader.biBitCount = 32;
    info.bmiHeader.biCompression = BI_RGB;
    let mut data = std::ptr::null_mut();
    canvas.bitmap = unsafe {
        CreateDIBSection(
            dc,
            &info,
            DIB_RGB_COLORS,
            &mut data,
            std::ptr::null_mut(),
            0,
        )
    };
    if canvas.bitmap.is_null() || data.is_null() {
        return Err(io("bitmap"));
    }
    canvas.previous = unsafe { SelectObject(dc, canvas.bitmap) };
    if canvas.previous.is_null() || canvas.previous as isize == -1 {
        return Err(io("select"));
    }
    let pixels = unsafe {
        std::slice::from_raw_parts_mut(data.cast::<u8>(), size as usize * size as usize * 4)
    };
    pixels.fill(0);
    if unsafe {
        DrawIconEx(
            dc,
            0,
            0,
            icon.0,
            size as i32,
            size as i32,
            0,
            std::ptr::null_mut(),
            DI_NORMAL,
        )
    } == 0
    {
        return Err(io("draw"));
    }
    unsafe {
        GdiFlush();
    }
    let opaque = pixels.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 0);
    let mut colors = pixels.to_vec();
    if opaque {
        pixels.fill(0);
        if unsafe {
            DrawIconEx(
                dc,
                0,
                0,
                icon.0,
                size as i32,
                size as i32,
                0,
                std::ptr::null_mut(),
                DI_MASK,
            )
        } == 0
        {
            return Err(io("mask"));
        }
        unsafe {
            GdiFlush();
        }
    }
    for (pixel, mask) in colors
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(pixels.as_chunks::<4>().0)
    {
        pixel.swap(0, 2);
        if opaque {
            pixel[3] = if mask[0] == 255 { 0 } else { 255 };
        } else if pixel[3] != 0 {
            let alpha = pixel[3] as u32;
            for channel in &mut pixel[..3] {
                *channel = ((*channel as u32 * 255) / alpha).min(255) as u8;
            }
        }
    }
    let image = image::RgbaImage::from_raw(size, size, colors).ok_or_else(|| io("pixels"))?;
    super::super::images::encode(
        &image::DynamicImage::ImageRgba8(image),
        image::ImageFormat::Png,
    )
}
fn associated_icon(extension: &str) -> HostResult<Icon> {
    let location = association(ASSOCF_NONE, ASSOCSTR_DEFAULTICON, extension)?;
    let (path, index) = location.rsplit_once(',').ok_or_else(|| io("location"))?;
    let index: i32 = index.trim().parse().map_err(io)?;
    let path = path.trim().trim_matches('"');
    let path: Vec<u16> = path.encode_utf16().chain(Some(0)).collect();
    let mut expanded = vec![0u16; 32768];
    let length = unsafe {
        windows_sys::Win32::System::Environment::ExpandEnvironmentStringsW(
            path.as_ptr(),
            expanded.as_mut_ptr(),
            expanded.len() as u32,
        )
    };
    if length == 0 || length as usize > expanded.len() {
        return Err(io("location"));
    }
    let mut icon = std::ptr::null_mut();
    if unsafe { ExtractIconExW(expanded.as_ptr(), index, &mut icon, std::ptr::null_mut(), 1) } != 1
        || icon.is_null()
    {
        return Err(io("resource"));
    }
    Ok(Icon(icon))
}
pub(super) fn file_type(name: &str, size: u32) -> HostResult<Vec<u8>> {
    let mut info: SHFILEINFOW = unsafe { std::mem::zeroed() };
    let path: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    let flags = SHGFI_ICON | SHGFI_LARGEICON | SHGFI_USEFILEATTRIBUTES;
    let result = unsafe {
        SHGetFileInfoW(
            path.as_ptr(),
            FILE_ATTRIBUTE_NORMAL,
            &mut info,
            std::mem::size_of::<SHFILEINFOW>() as u32,
            flags,
        )
    };
    if result == 0 || info.hIcon.is_null() {
        return Err(io("file-type"));
    }
    raster(Icon(info.hIcon), size)
}

pub(super) fn system(object: SystemObject, size: u32) -> HostResult<Vec<u8>> {
    let icon = match object {
        SystemObject::Text => associated_icon(".txt")?,
        SystemObject::Clipboard => associated_icon(".clp")
            .map_err(|_| HostError::new("UNSUPPORTED_FEATURE", "系统未注册剪贴板对象的实际图标"))?,
        SystemObject::File | SystemObject::Folder => {
            let mut info = SHSTOCKICONINFO {
                cbSize: std::mem::size_of::<SHSTOCKICONINFO>() as u32,
                ..Default::default()
            };
            let stock = if matches!(object, SystemObject::Folder) {
                SIID_FOLDER
            } else {
                SIID_DOCNOASSOC
            };
            if unsafe { SHGetStockIconInfo(stock, SHGSI_ICON | SHGSI_LARGEICON, &mut info) } != 0
                || info.hIcon.is_null()
            {
                return Err(io("stock"));
            }
            Icon(info.hIcon)
        }
    };
    raster(icon, size)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verified_extended_length_paths_use_the_same_shell_pixels() {
        let path = std::env::current_exe().unwrap();
        let canonical = path.canonicalize().unwrap();
        let render = |path: &std::path::Path| {
            crate::platform::icon_png(path.to_str().unwrap(), 56, false).unwrap()
        };
        let regular = render(&path);
        let verified = render(&canonical);
        assert_eq!(regular, verified);
        let image = image::load_from_memory(&verified).unwrap();
        assert!(image.width() > 0 && image.height() > 0);
    }

    #[test]
    fn raster_preserves_native_alpha_and_monochrome_transparency() {
        let root = super::super::super::tests::Fixture::new();
        let path = root.0.join("alpha.ico");
        let mut source = image::RgbaImage::new(16, 16);
        for (x, y, pixel) in source.enumerate_pixels_mut() {
            *pixel = if x < 8 {
                image::Rgba([240, 40, 20, 128])
            } else if y < 8 {
                image::Rgba([20, 200, 60, 255])
            } else {
                image::Rgba([0, 0, 0, 0])
            };
        }
        source.save(&path).unwrap();
        let name: Vec<u16> = path
            .to_string_lossy()
            .encode_utf16()
            .chain(Some(0))
            .collect();
        let handle = unsafe {
            LoadImageW(
                std::ptr::null_mut(),
                name.as_ptr(),
                IMAGE_ICON,
                16,
                16,
                LR_LOADFROMFILE,
            )
        };
        assert!(!handle.is_null());
        let decoded = image::load_from_memory(&raster(Icon(handle), 16).unwrap())
            .unwrap()
            .into_rgba8();
        for (x, y) in [(2, 2), (10, 2), (10, 10)] {
            for (actual, expected) in decoded
                .get_pixel(x, y)
                .0
                .into_iter()
                .zip(source.get_pixel(x, y).0)
            {
                assert!(
                    actual.abs_diff(expected) <= 2,
                    "native pixel ({x},{y}): {actual} != {expected}"
                );
            }
        }
        let mut and = [0u8; 32];
        and[..16].fill(255);
        let xor = [0u8; 32];
        let handle = unsafe {
            CreateIcon(
                std::ptr::null_mut(),
                16,
                16,
                1,
                1,
                and.as_ptr(),
                xor.as_ptr(),
            )
        };
        assert!(!handle.is_null());
        let decoded = image::load_from_memory(&raster(Icon(handle), 16).unwrap())
            .unwrap()
            .into_rgba8();
        assert_eq!(decoded.get_pixel(2, 2)[3], 0);
        assert_eq!(decoded.get_pixel(2, 12).0, [0, 0, 0, 255]);
    }
}

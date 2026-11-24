use super::SystemObject;
use crate::error::{HostError, HostResult};
use objc2::{AnyThread, ClassType, rc::autoreleasepool, sel};
use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSImage, NSWorkspace};
use objc2_foundation::{NSCopying, NSDictionary, NSSize, NSString, NSURL};
use std::path::{Path, PathBuf};

fn missing() -> HostError {
    HostError::new("NOT_FOUND", "macOS 未提供该实体的原生图标")
}

pub(super) fn default_browser() -> HostResult<PathBuf> {
    autoreleasepool(|_| {
        // 只查询 Launch Services，不打开网址或启动应用。
        let url = NSURL::URLWithString(&NSString::from_str("https://example.invalid/"))
            .ok_or_else(missing)?;
        let app = NSWorkspace::sharedWorkspace()
            .URLForApplicationToOpenURL(&url)
            .ok_or_else(missing)?;
        let path = app.path().ok_or_else(missing)?.to_string();
        PathBuf::from(path).canonicalize().map_err(|_| missing())
    })
}

fn render(image: &NSImage, size: u32) -> HostResult<Vec<u8>> {
    // NSWorkspace 可复用图像，改变尺寸前复制，避免修改系统缓存的实例。
    let image = image.copy();
    image.setSize(NSSize::new(f64::from(size), f64::from(size)));
    let data = image.TIFFRepresentation().ok_or_else(missing)?;
    if data.len() > 16 * 1024 * 1024 {
        return Err(HostError::new("QUOTA_EXCEEDED", "原生图标超过 16 MiB"));
    }
    let bitmap =
        NSBitmapImageRep::initWithData(NSBitmapImageRep::alloc(), &data).ok_or_else(missing)?;
    let png = unsafe {
        bitmap.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())
    }
    .ok_or_else(missing)?;
    if png.len() > 16 * 1024 * 1024 {
        return Err(HostError::new("QUOTA_EXCEEDED", "原生图标超过 16 MiB"));
    }
    // NSData 由本次调用独立持有；复制字节后再释放 Cocoa 对象。
    Ok(unsafe { png.as_bytes_unchecked() }.to_vec())
}

pub(super) fn file_type(name: &str, size: u32) -> HostResult<Vec<u8>> {
    autoreleasepool(|_| {
        let file_type = Path::new(name)
            .extension()
            .and_then(|value| value.to_str())
            .filter(|value| !value.is_empty())
            .unwrap_or("public.data");
        // 使用兼容入口向系统查询扩展名关联图标，不读取目标文件。
        #[allow(deprecated)]
        let image = NSWorkspace::sharedWorkspace().iconForFileType(&NSString::from_str(file_type));
        render(&image, size)
    })
}

pub(super) fn system(object: SystemObject, size: u32) -> HostResult<Vec<u8>> {
    autoreleasepool(|_| {
        let image = match object {
            SystemObject::Clipboard => {
                if NSImage::class()
                    .class_method(sel!(imageWithSystemSymbolName:accessibilityDescription:))
                    .is_none()
                {
                    return Err(HostError::new(
                        "UNSUPPORTED_FEATURE",
                        "原生剪贴板图标需要 macOS 11 或更新版本",
                    ));
                }
                NSImage::imageWithSystemSymbolName_accessibilityDescription(
                    &NSString::from_str("clipboard"),
                    None,
                )
                .ok_or_else(missing)?
            }
            _ => {
                let file_type = match object {
                    SystemObject::Text => "public.plain-text",
                    SystemObject::File => "public.data",
                    SystemObject::Folder => "public.folder",
                    SystemObject::Clipboard => unreachable!(),
                };
                // 使用兼容入口向系统查询类型图标，不提供静态备用图片。
                #[allow(deprecated)]
                NSWorkspace::sharedWorkspace().iconForFileType(&NSString::from_str(file_type))
            }
        };
        render(&image, size)
    })
}

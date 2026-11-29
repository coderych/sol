use crate::error::{HostError, HostResult};
use clipboard_rs::{ClipboardContent, common::RustImage};
use objc2::{rc::Retained, runtime::ProtocolObject};
use objc2_app_kit::{
    NSPasteboard, NSPasteboardItem, NSPasteboardTypeFileURL, NSPasteboardTypeHTML,
    NSPasteboardTypePNG, NSPasteboardTypeRTF, NSPasteboardTypeString,
};
use objc2_foundation::{NSArray, NSData, NSString, NSURL};

fn io() -> HostError {
    HostError::new("IO_ERROR", "原生剪贴板写入失败")
}
fn invalid() -> HostError {
    HostError::new("INVALID_ARGUMENT", "剪贴板内容或文件路径无效")
}

fn prepare(contents: Vec<ClipboardContent>) -> HostResult<Vec<Retained<NSPasteboardItem>>> {
    if contents.is_empty() {
        return Err(invalid());
    }
    let first = NSPasteboardItem::new();
    let mut items = vec![first.clone()];
    let mut urls = Vec::new();
    for content in contents {
        let accepted = match content {
            ClipboardContent::Text(text) => first
                .setString_forType(&NSString::from_str(&text), unsafe {
                    NSPasteboardTypeString
                }),
            ClipboardContent::Html(html) => {
                first.setString_forType(&NSString::from_str(&html), unsafe { NSPasteboardTypeHTML })
            }
            ClipboardContent::Rtf(rtf) => first
                .setData_forType(&NSData::with_bytes(rtf.as_bytes()), unsafe {
                    NSPasteboardTypeRTF
                }),
            ClipboardContent::Image(image) => {
                let png = image.to_png().map_err(|_| io())?;
                first.setData_forType(&NSData::with_bytes(png.get_bytes()), unsafe {
                    NSPasteboardTypePNG
                })
            }
            ClipboardContent::Files(paths) => {
                if paths.is_empty() {
                    return Err(invalid());
                }
                for path in paths {
                    if !std::path::Path::new(&path).is_absolute() || path.contains('\0') {
                        return Err(invalid());
                    }
                    let metadata = std::fs::metadata(&path)
                        .map_err(|_| HostError::new("NOT_FOUND", "剪贴板文件已不存在或不可访问"))?;
                    let url = NSURL::fileURLWithPath_isDirectory(
                        &NSString::from_str(&path),
                        metadata.is_dir(),
                    );
                    urls.push(url.absoluteString().ok_or_else(io)?);
                }
                true
            }
            ClipboardContent::Other(_, _) => {
                return Err(HostError::new("UNSUPPORTED_FORMAT", "不支持此剪贴板格式"));
            }
        };
        if !accepted {
            return Err(io());
        }
    }
    for (index, url) in urls.into_iter().enumerate() {
        let item = if index == 0 {
            first.clone()
        } else {
            let item = NSPasteboardItem::new();
            items.push(item.clone());
            item
        };
        if !item.setString_forType(&url, unsafe { NSPasteboardTypeFileURL }) {
            return Err(io());
        }
    }
    Ok(items)
}

pub(super) fn write(contents: Vec<ClipboardContent>) -> HostResult<()> {
    crate::platform::catch_exception("写入剪贴板", || {
        objc2::rc::autoreleasepool(|_| {
            // 准备全部表示和文件 URL 后才清空，一次提交所有 item；任何失败都反馈。
            let objects = NSArray::from_retained_slice(
                &prepare(contents)?
                    .into_iter()
                    .map(ProtocolObject::from_retained)
                    .collect::<Vec<_>>(),
            );
            let pasteboard = NSPasteboard::generalPasteboard();
            pasteboard.clearContents();
            if !pasteboard.writeObjects(&objects) {
                return Err(io());
            }
            Ok(())
        })
    })
    .unwrap_or_else(|| Err(io()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixed_representations_keep_every_file_and_encode_urls() {
        let directory = tempfile::tempdir().unwrap();
        let paths = ["空 格#%.txt", "second.txt"].map(|name| directory.path().join(name));
        for path in &paths {
            std::fs::write(path, b"fixture").unwrap();
        }
        let items = prepare(vec![
            ClipboardContent::Text("plain".into()),
            ClipboardContent::Html("<b>rich</b>".into()),
            ClipboardContent::Rtf("{\\rtf1 rich}".into()),
            ClipboardContent::Image(clipboard_rs::RustImageData::from_dynamic_image(
                image::DynamicImage::new_rgba8(2, 1),
            )),
            ClipboardContent::Files(
                paths
                    .iter()
                    .map(|path| path.to_str().unwrap().into())
                    .collect(),
            ),
        ])
        .unwrap();
        assert_eq!(items.len(), 2);
        for kind in unsafe {
            [
                NSPasteboardTypeString,
                NSPasteboardTypeHTML,
                NSPasteboardTypeRTF,
                NSPasteboardTypePNG,
            ]
        } {
            assert!(items[0].dataForType(kind).is_some());
        }
        for (item, path) in items.iter().zip(&paths) {
            let url = item
                .stringForType(unsafe { NSPasteboardTypeFileURL })
                .unwrap();
            let parsed = NSURL::URLWithString(&url).unwrap();
            assert_eq!(parsed.path().unwrap().to_string(), path.to_str().unwrap());
        }
        assert!(
            items[0]
                .stringForType(unsafe { NSPasteboardTypeFileURL })
                .unwrap()
                .to_string()
                .contains("%23%25")
        );
    }

    #[test]
    fn unavailable_file_rejects_the_entire_batch_before_commit() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("valid");
        std::fs::write(&file, b"fixture").unwrap();
        assert!(
            prepare(vec![
                ClipboardContent::Text("must not be committed".into()),
                ClipboardContent::Files(vec![
                    file.to_str().unwrap().into(),
                    directory.path().join("missing").to_str().unwrap().into(),
                ]),
            ])
            .is_err()
        );
        assert!(prepare(Vec::new()).is_err());
    }
}

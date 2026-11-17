use clipboard_rs::{
    ClipboardContent, ContentFormat, RustImageData,
    common::{Result, RustImage},
};
use image::ImageDecoder;
use std::collections::HashMap;
use std::sync::Arc;

pub(super) const MAX_BYTES: usize = 100 * 1024 * 1024;
pub(super) const MAX_TEXT_BYTES: usize = 16 * 1024 * 1024;
pub(super) type Payloads = HashMap<String, Arc<Vec<u8>>>;

pub(super) fn mime(format: &ContentFormat, available: &[String]) -> Option<String> {
    let choices: &[&str] = match format {
        ContentFormat::Text => &[
            "text/plain;charset=utf-8",
            "text/plain;charset=UTF-8",
            "text/plain",
            "UTF8_STRING",
        ],
        ContentFormat::Html => &["text/html"],
        ContentFormat::Rtf => &["text/rtf", "application/rtf"],
        ContentFormat::Files => &["text/uri-list"],
        ContentFormat::Image => &["image/png", "image/jpeg", "image/bmp", "image/tiff"],
        ContentFormat::Other(value) if value == "PNG" => &["image/png"],
        ContentFormat::Other(value) => return available.contains(value).then(|| value.clone()),
    };
    choices
        .iter()
        .find(|mime| available.iter().any(|value| value == **mime))
        .map(|mime| (*mime).to_owned())
}

pub(super) fn files(bytes: &[u8]) -> Result<Vec<String>> {
    let mut files = Vec::new();
    for line in std::str::from_utf8(bytes)?.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let url = url::Url::parse(line)?;
        // Remote URLs are not local filesystem grants.
        if url.scheme() != "file"
            || url
                .host_str()
                .is_some_and(|host| !host.eq_ignore_ascii_case("localhost"))
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err("剪贴板文件必须是本机 file URI".into());
        }
        let path = url
            .to_file_path()
            .map_err(|_| "剪贴板文件 URI 不属于本机")?;
        let path = path
            .to_str()
            .filter(|path| !path.contains('\0'))
            .ok_or("剪贴板文件路径不是有效文本")?;
        files.push(path.to_owned());
        if files.len() > 4096 {
            return Err("剪贴板文件数量超过限制".into());
        }
    }
    Ok(files)
}

pub(super) fn image(bytes: &[u8]) -> Result<RustImageData> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    let decoder = reader.into_decoder()?;
    let (width, height) = decoder.dimensions();
    if width == 0 || height == 0 || u64::from(width) * u64::from(height) > 32 * 1024 * 1024 {
        return Err("剪贴板图像尺寸超过限制".into());
    }
    Ok(RustImageData::from_dynamic_image(
        image::DynamicImage::from_decoder(decoder)?,
    ))
}

pub(super) fn encode(contents: Vec<ClipboardContent>) -> Result<Payloads> {
    let mut result = HashMap::new();
    let mut total = 0usize;
    for content in contents {
        let (mime, bytes, text) = match content {
            ClipboardContent::Text(text) => (
                "text/plain;charset=utf-8".to_owned(),
                text.into_bytes(),
                true,
            ),
            ClipboardContent::Html(text) => ("text/html".to_owned(), text.into_bytes(), true),
            ClipboardContent::Rtf(text) => ("text/rtf".to_owned(), text.into_bytes(), true),
            ClipboardContent::Files(paths) => {
                if paths.len() > 4096 {
                    return Err("剪贴板文件数量超过限制".into());
                }
                let mut uris = String::new();
                for path in paths {
                    let uri = url::Url::from_file_path(&path)
                        .map_err(|_| "剪贴板文件必须使用绝对路径")?;
                    if path.contains('\0') {
                        return Err("剪贴板文件路径包含空字符".into());
                    }
                    uris.push_str(uri.as_str());
                    uris.push_str("\r\n");
                }
                ("text/uri-list".to_owned(), uris.into_bytes(), true)
            }
            ClipboardContent::Image(image) => {
                let (width, height) = image.get_size();
                if width == 0
                    || height == 0
                    || u64::from(width) * u64::from(height) > 32 * 1024 * 1024
                {
                    return Err("剪贴板图像尺寸超过限制".into());
                }
                (
                    "image/png".to_owned(),
                    image.to_png()?.get_bytes().to_vec(),
                    false,
                )
            }
            ClipboardContent::Other(mime, bytes) => {
                if mime.len() > 256 || !mime.contains('/') || mime.contains('\0') {
                    return Err("剪贴板 MIME 无效".into());
                }
                let text = !mime.starts_with("image/");
                (mime, bytes, text)
            }
        };
        total = total.checked_add(bytes.len()).ok_or("剪贴板内容过大")?;
        if total > MAX_BYTES || (text && bytes.len() > MAX_TEXT_BYTES) {
            return Err("剪贴板内容超过容量限制".into());
        }
        if result.insert(mime, Arc::new(bytes)).is_some() {
            return Err("剪贴板格式重复".into());
        }
    }
    if result.is_empty() || result.len() > 128 {
        return Err("剪贴板格式数量无效".into());
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_file_uris_preserve_unicode_spaces_and_reserved_characters() {
        #[cfg(windows)]
        let path = "C:\\test\\中文 空格 # % .txt";
        #[cfg(not(windows))]
        let path = "/tmp/中文 空格 # % .txt";
        let encoded = encode(vec![ClipboardContent::Files(vec![path.into()])]).unwrap();
        assert_eq!(files(&encoded["text/uri-list"]).unwrap(), [path]);
        assert_eq!(files(b"#comment\r\n\r\n").unwrap(), Vec::<String>::new());
        for invalid in [
            "https://example.com/a",
            "file://remote/a",
            "file:///a?x=1",
            "file:///a#b",
            "file:///a%00b",
        ] {
            assert!(files(invalid.as_bytes()).is_err(), "{invalid}");
        }
    }
    #[test]
    fn formats_are_exact_and_prefer_utf8_and_lossless_images() {
        let available = vec![
            "text/plain".into(),
            "image/jpeg".into(),
            "image/png".into(),
            "text/plain;charset=utf-8".into(),
        ];
        assert_eq!(
            mime(&ContentFormat::Text, &available).as_deref(),
            Some("text/plain;charset=utf-8")
        );
        assert_eq!(
            mime(&ContentFormat::Image, &available).as_deref(),
            Some("image/png")
        );
        assert!(mime(&ContentFormat::Html, &available).is_none());
    }
    #[test]
    fn oversized_duplicate_and_invalid_payloads_reject_before_replacing_selection() {
        assert!(encode(vec![ClipboardContent::Text("x".repeat(MAX_TEXT_BYTES + 1))]).is_err());
        assert!(
            encode(vec![
                ClipboardContent::Text("a".into()),
                ClipboardContent::Text("b".into())
            ])
            .is_err()
        );
        assert!(encode(vec![ClipboardContent::Other("bad".into(), vec![])]).is_err());
        assert!(encode(vec![]).is_err());
        assert!(image(b"not an image").is_err());
    }
    #[test]
    fn image_dimensions_are_limited_before_expanding_the_compressed_payload() {
        let pixels = image::RgbaImage::new(16385, 1);
        let mut png = std::io::Cursor::new(Vec::new());
        pixels.write_to(&mut png, image::ImageFormat::Png).unwrap();
        assert_eq!(image(png.get_ref()).unwrap().get_size(), (16385, 1));
        assert!(encode(vec![ClipboardContent::Image(image(png.get_ref()).unwrap())]).is_ok());
        let mut bytes = png.into_inner();
        let width = 32 * 1024 * 1024 + 1u32;
        bytes[16..20].copy_from_slice(&width.to_be_bytes());
        // Keep the modified IHDR checksum valid: the rejection must be due to dimensions.
        let mut crc = !0u32;
        for byte in &bytes[12..29] {
            crc ^= u32::from(*byte);
            for _ in 0..8 {
                crc = (crc >> 1) ^ (0xedb88320 & 0u32.wrapping_sub(crc & 1));
            }
        }
        bytes[29..33].copy_from_slice(&(!crc).to_be_bytes());
        assert_eq!(
            image::ImageReader::with_format(std::io::Cursor::new(&bytes), image::ImageFormat::Png)
                .into_dimensions()
                .unwrap(),
            (width, 1)
        );
        assert!(image(&bytes).is_err());
    }
}

use super::{assets, bridge, images, sessions::Session};
use crate::{
    error::{HostError, HostResult},
    state::AppState,
};
use image::DynamicImage;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Manager};

#[cfg(any(target_os = "linux", test))]
#[path = "ocr/linux.rs"]
mod linux;
#[cfg(windows)]
#[path = "ocr/windows.rs"]
mod native;
#[cfg(target_os = "macos")]
#[path = "ocr/macos.rs"]
mod native;

fn grayscale(image: &DynamicImage) -> image::GrayImage {
    image::GrayImage::from_fn(image.width(), image.height(), |x, y| {
        use image::GenericImageView;
        let pixel = image.get_pixel(x, y);
        let luminance =
            (u32::from(pixel[0]) * 299 + u32::from(pixel[1]) * 587 + u32::from(pixel[2]) * 114)
                / 1000;
        image::Luma([
            ((luminance * u32::from(pixel[3]) + 255 * (255 - u32::from(pixel[3]))) / 255) as u8,
        ])
    })
}

#[cfg(any(target_os = "macos", target_os = "linux", test))]
fn png(image: &DynamicImage) -> HostResult<Vec<u8>> {
    use image::ImageEncoder;
    let image = grayscale(image);
    let mut bytes = Vec::new();
    image::codecs::png::PngEncoder::new(&mut bytes)
        .write_image(
            &image,
            image.width(),
            image.height(),
            image::ExtendedColorType::L8,
        )
        .map_err(|_| HostError::new("IO_ERROR", "无法准备本地 OCR 图像"))?;
    Ok(bytes)
}

fn invalid() -> HostError {
    HostError::new("INVALID_ARGUMENT", "OCR 语言或图像区域无效")
}

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Region {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}
impl Region {
    fn check(self, width: u32, height: u32) -> HostResult<()> {
        if self.width == 0
            || self.height == 0
            || self
                .x
                .checked_add(self.width)
                .is_none_or(|edge| edge > width)
            || self
                .y
                .checked_add(self.height)
                .is_none_or(|edge| edge > height)
        {
            return Err(invalid());
        }
        Ok(())
    }
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Options {
    language: Option<String>,
    region: Option<Region>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Input {
    asset_id: String,
    #[serde(default)]
    options: Options,
}

#[derive(Serialize)]
struct Bounds {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}
impl Bounds {
    fn check(&self, width: u32, height: u32) -> HostResult<()> {
        if ![self.x, self.y, self.width, self.height]
            .iter()
            .all(|value| value.is_finite())
            || self.x < 0.0
            || self.y < 0.0
            || self.width <= 0.0
            || self.height <= 0.0
            || self.x + self.width > width as f32
            || self.y + self.height > height as f32
        {
            Err(HostError::new("PROVIDER_ERROR", "OCR 引擎返回无效文字区域"))
        } else {
            Ok(())
        }
    }
}

#[cfg(any(target_os = "macos", test))]
fn vision_bounds(rect: [f64; 4], width: u32, height: u32) -> HostResult<Bounds> {
    let [x, y, w, h] = rect;
    if !rect.iter().all(|value| value.is_finite())
        || x < 0.0
        || y < 0.0
        || w <= 0.0
        || h <= 0.0
        || x + w > 1.0 + 1e-6
        || y + h > 1.0 + 1e-6
    {
        return Err(HostError::new("PROVIDER_ERROR", "Vision 返回无效文字区域"));
    }
    let bounds = Bounds {
        x: (x * f64::from(width)) as f32,
        y: ((1.0 - (y + h).min(1.0)) * f64::from(height)) as f32,
        width: (w.min(1.0 - x) * f64::from(width)) as f32,
        height: (h.min(1.0 - y) * f64::from(height)) as f32,
    };
    bounds.check(width, height)?;
    Ok(bounds)
}
#[derive(Serialize)]
struct Word {
    text: String,
    bounds: Bounds,
}
struct Recognition {
    text: String,
    language: String,
    words: Vec<Word>,
}

fn recognize(
    image: DynamicImage,
    language: Option<&str>,
    active: impl Fn() -> HostResult<()> + Sync,
) -> HostResult<Recognition> {
    #[cfg(any(windows, target_os = "macos"))]
    {
        native::recognize(image, language, active)
    }
    #[cfg(target_os = "linux")]
    {
        linux::recognize(image, language, active)
    }
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        let _ = (image, language, active);
        Err(HostError::new(
            "UNSUPPORTED_PLATFORM",
            "此平台尚未接入本地 OCR",
        ))
    }
}

/// 只识别宿主生成的样本，不读取桌面或插件内容。
pub(super) fn probe() -> HostResult<()> {
    let edit = serde_json::from_value(json!({"annotations":[{
        "kind":"text", "point":{"x":24,"y":24}, "text":"12345",
        "fontSize":64, "color":"#000000"
    }]}))
    .map_err(|_| invalid())?;
    let image = images::edit(
        DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            360,
            128,
            image::Rgba([255, 255, 255, 255]),
        )),
        edit,
    )?;
    let result = recognize(image, None, || Ok(()))?;
    if !result
        .text
        .replace(char::is_whitespace, "")
        .contains("12345")
        || result.words.is_empty()
    {
        return Err(HostError::new("PROVIDER_ERROR", "本地 OCR 样本识别未通过"));
    }
    Ok(())
}

pub(super) async fn execute(
    app: &AppHandle,
    session: &Session,
    request: &bridge::Request,
) -> HostResult<Value> {
    let input: Input = serde_json::from_value(request.params.clone()).map_err(|_| invalid())?;
    if input.options.language.as_ref().is_some_and(|language| {
        language.is_empty()
            || language.len() > 64
            || !language
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    }) {
        return Err(invalid());
    }
    let job = images::job()?;
    let metadata = assets::info(app, session, &input.asset_id)?;
    let bytes = assets::read(app, session, &input.asset_id)?;
    let asset_id = input.asset_id.clone();
    let worker_app = app.clone();
    let worker_session = session.clone();
    let worker_request = request.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        let _job = job;
        let active = || bridge::ensure_active(&worker_app, &worker_session.id, &worker_request);
        active()?;
        let image = images::decode(&bytes, &metadata.mime_type)?;
        if metadata.width != Some(image.width()) || metadata.height != Some(image.height()) {
            return Err(HostError::new("IO_ERROR", "OCR 图像尺寸与资产元数据不一致"));
        }
        let region = input.options.region.unwrap_or(Region {
            x: 0,
            y: 0,
            width: image.width(),
            height: image.height(),
        });
        region.check(image.width(), image.height())?;
        let result = recognize(
            image.crop_imm(region.x, region.y, region.width, region.height),
            input.options.language.as_deref(),
            active,
        )?;
        for word in &result.words {
            word.bounds.check(region.width, region.height)?;
        }
        let blocks = result
            .words
            .into_iter()
            .enumerate()
            .map(|(index, mut word)| {
                word.bounds.x += region.x as f32;
                word.bounds.y += region.y as f32;
                let identity = json!([
                    input.asset_id,
                    result.language,
                    index,
                    word.text,
                    word.bounds
                ]);
                let digest = Sha256::digest(identity.to_string().as_bytes())
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect::<String>();
                let id = format!("ocr-{digest}");
                json!({"id":id, "text":word.text, "bounds":word.bounds})
            })
            .collect::<Vec<_>>();
        Ok::<_, HostError>(json!({"text":result.text, "language":result.language, "blocks":blocks}))
    })
    .await
    .map_err(|_| HostError::new("IO_ERROR", "本地 OCR 任务失败"))??;
    let state = app.state::<AppState>();
    let _mutation = state.plugins.mutation.lock().await;
    bridge::ensure_active(app, &session.id, request)?;
    assets::info(app, session, &asset_id)?;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn transparent_ocr_pixels_are_composited_on_white() {
        let image = DynamicImage::ImageRgba8(image::RgbaImage::from_fn(3, 1, |x, _| {
            image::Rgba(match x {
                0 => [0, 0, 0, 0],
                1 => [0, 0, 0, 128],
                _ => [0, 0, 0, 255],
            })
        }));
        assert_eq!(grayscale(&image).as_raw(), &[255, 127, 0]);
        let decoded = image::load_from_memory(&png(&image).unwrap())
            .unwrap()
            .to_luma8();
        assert_eq!(decoded.as_raw(), &[255, 127, 0]);
    }
    #[test]
    fn vision_coordinates_flip_to_asset_origin_and_reject_invalid_boxes() {
        let bounds = vision_bounds([0.25, 0.5, 0.5, 0.25], 800, 400).unwrap();
        assert_eq!(
            [bounds.x, bounds.y, bounds.width, bounds.height],
            [200.0, 100.0, 400.0, 100.0]
        );
        for rect in [
            [-0.1, 0.0, 0.5, 0.5],
            [0.6, 0.0, 0.5, 0.5],
            [0.0, 0.0, f64::NAN, 0.5],
            [0.0, 0.0, 0.0, 0.5],
        ] {
            assert!(vision_bounds(rect, 800, 400).is_err());
        }
    }
    #[test]
    fn region_rejects_fractional_negative_overflow_and_outside_pixels() {
        assert!(
            Region {
                x: 10,
                y: 20,
                width: 30,
                height: 40
            }
            .check(40, 60)
            .is_ok()
        );
        for region in [
            Region {
                x: 11,
                y: 20,
                width: 30,
                height: 40,
            },
            Region {
                x: u32::MAX,
                y: 0,
                width: 1,
                height: 1,
            },
            Region::default(),
        ] {
            assert_eq!(region.check(40, 60).unwrap_err().code, "INVALID_ARGUMENT");
        }
        for value in [
            json!({"x":0.5,"y":0,"width":1,"height":1}),
            json!({"x":-1,"y":0,"width":1,"height":1}),
            json!({"x":0,"y":0,"width":1,"height":1,"targetId":"fake"}),
        ] {
            assert!(serde_json::from_value::<Region>(value).is_err());
        }
    }
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    #[test]
    fn native_ocr_probe_reads_real_local_model_pixels() {
        probe().unwrap();
    }
}

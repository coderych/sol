use crate::error::{HostError, HostResult};
use image::{DynamicImage, GenericImageView, ImageDecoder, Pixel, Rgba, RgbaImage};
use resvg::{tiny_skia, usvg};
use serde::Deserialize;
use serde_json::{Value, json};
use std::io::Cursor;
use std::sync::Arc;

pub fn job() -> HostResult<tokio::sync::SemaphorePermit<'static>> {
    static JOBS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
    JOBS.try_acquire()
        .map_err(|_| HostError::new("QUOTA_EXCEEDED", "已有两个图像处理任务，请稍后重试"))
}

fn invalid() -> HostError {
    HostError::new("INVALID_ARGUMENT", "图像编辑参数无效或超出图像边界")
}
fn quota() -> HostError {
    HostError::new("QUOTA_EXCEEDED", "图像处理超过限额")
}

#[derive(Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Point {
    x: f32,
    y: f32,
}
impl Point {
    fn check(self, width: u32, height: u32) -> HostResult<()> {
        if !self.x.is_finite()
            || !self.y.is_finite()
            || self.x < 0.0
            || self.y < 0.0
            || self.x >= width as f32
            || self.y >= height as f32
        {
            return Err(invalid());
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
struct Rect {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}
impl Rect {
    fn check(self, width: u32, height: u32) -> HostResult<()> {
        if [self.x, self.y, self.width, self.height]
            .iter()
            .any(|v| !v.is_finite())
            || self.x < 0.0
            || self.y < 0.0
            || self.width <= 0.0
            || self.height <= 0.0
            || self.x + self.width > width as f32
            || self.y + self.height > height as f32
        {
            return Err(invalid());
        }
        Ok(())
    }
    fn pixels(self, width: u32, height: u32) -> HostResult<(u32, u32, u32, u32)> {
        self.check(width, height)?;
        if [self.x, self.y, self.width, self.height]
            .iter()
            .any(|v| v.fract() != 0.0)
        {
            return Err(invalid());
        }
        Ok((
            self.x as u32,
            self.y as u32,
            self.width as u32,
            self.height as u32,
        ))
    }
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
enum Annotation {
    Pen {
        points: Vec<Point>,
        color: String,
        width: f32,
    },
    Line {
        from: Point,
        to: Point,
        color: String,
        width: f32,
    },
    Arrow {
        from: Point,
        to: Point,
        color: String,
        width: f32,
    },
    Rectangle {
        rect: Rect,
        color: String,
        width: f32,
    },
    Ellipse {
        rect: Rect,
        color: String,
        width: f32,
    },
    Text {
        point: Point,
        text: String,
        color: String,
        #[serde(rename = "fontSize")]
        font_size: f32,
    },
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum RedactionMode {
    Mosaic,
    Solid,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Redaction {
    rect: Rect,
    mode: RedactionMode,
    block_size: Option<u32>,
}
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Edit {
    crop: Option<Rect>,
    #[serde(default)]
    annotations: Vec<Annotation>,
    #[serde(default)]
    redactions: Vec<Redaction>,
}

pub fn decode(bytes: &[u8], mime: &str) -> HostResult<DynamicImage> {
    let format = match mime {
        "image/png" => image::ImageFormat::Png,
        "image/jpeg" => image::ImageFormat::Jpeg,
        "image/webp" => image::ImageFormat::WebP,
        _ => {
            return Err(HostError::new(
                "UNSUPPORTED_FORMAT",
                "只接受 PNG、JPEG、WebP 图像",
            ));
        }
    };
    if bytes.len() > super::assets::READ_LIMIT {
        return Err(quota());
    }
    if image::guess_format(bytes).ok() != Some(format) {
        return Err(HostError::new(
            "UNSUPPORTED_FORMAT",
            "图像内容与声明格式不符",
        ));
    }
    let dimensions = image::ImageReader::with_format(Cursor::new(bytes), format)
        .into_dimensions()
        .map_err(|_| HostError::new("UNSUPPORTED_FORMAT", "图像头无效"))?;
    if dimensions.0 == 0
        || dimensions.1 == 0
        || u64::from(dimensions.0) * u64::from(dimensions.1) > 32 * 1024 * 1024
    {
        return Err(quota());
    }
    let mut reader = image::ImageReader::with_format(Cursor::new(bytes), format);
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    let mut decoder = reader
        .into_decoder()
        .map_err(|_| HostError::new("UNSUPPORTED_FORMAT", "图像解码失败"))?;
    let orientation = decoder
        .orientation()
        .map_err(|_| HostError::new("UNSUPPORTED_FORMAT", "图像方向信息无效"))?;
    let mut image = DynamicImage::from_decoder(decoder)
        .map_err(|_| HostError::new("UNSUPPORTED_FORMAT", "图像解码失败"))?;
    image.apply_orientation(orientation);
    Ok(image)
}

pub fn encode(image: &DynamicImage, format: image::ImageFormat) -> HostResult<Vec<u8>> {
    // JPEG 没有 alpha；透明像素合成到白底，避免导出隐藏的 RGB 内容。
    let opaque;
    let image = if format == image::ImageFormat::Jpeg {
        let mut rgba = image.to_rgba8();
        for pixel in rgba.pixels_mut() {
            let mut white = Rgba([255, 255, 255, 255]);
            white.blend(pixel);
            *pixel = white;
        }
        opaque = DynamicImage::ImageRgba8(rgba).to_rgb8().into();
        &opaque
    } else {
        image
    };
    let mut output = Cursor::new(Vec::new());
    if format == image::ImageFormat::Png {
        let encoder = image::codecs::png::PngEncoder::new_with_quality(
            &mut output,
            image::codecs::png::CompressionType::Fast,
            image::codecs::png::FilterType::Sub,
        );
        image
            .write_with_encoder(encoder)
            .map_err(|_| HostError::new("IO_ERROR", "图像编码失败"))?;
    } else {
        image
            .write_to(&mut output, format)
            .map_err(|_| HostError::new("IO_ERROR", "图像编码失败"))?;
    }
    if output.get_ref().len() > super::assets::READ_LIMIT {
        return Err(quota());
    }
    Ok(output.into_inner())
}

fn color(value: &str) -> HostResult<String> {
    let color: svgtypes::Color = value.parse().map_err(|_| invalid())?;
    Ok(format!(
        "rgba({},{},{},{})",
        color.red,
        color.green,
        color.blue,
        f32::from(color.alpha) / 255.0
    ))
}
fn stroke(color_value: &str, width: f32) -> HostResult<String> {
    if !width.is_finite() || !(0.5..=256.0).contains(&width) {
        return Err(invalid());
    }
    Ok(format!(
        "fill=\"none\" stroke=\"{}\" stroke-width=\"{width}\" stroke-linecap=\"round\" stroke-linejoin=\"round\"",
        color(color_value)?
    ))
}

fn annotation_svg(annotation: &Annotation, width: u32, height: u32) -> HostResult<String> {
    Ok(match annotation {
        Annotation::Pen {
            points,
            color,
            width: weight,
        } => {
            if points.len() < 2 || points.len() > 8192 {
                return Err(invalid());
            }
            let mut coordinates = String::new();
            for point in points {
                point.check(width, height)?;
                coordinates.push_str(&format!("{},{} ", point.x, point.y));
            }
            format!(
                "<polyline points=\"{coordinates}\" {}/>",
                stroke(color, *weight)?
            )
        }
        Annotation::Line {
            from,
            to,
            color,
            width: weight,
        }
        | Annotation::Arrow {
            from,
            to,
            color,
            width: weight,
        } => {
            from.check(width, height)?;
            to.check(width, height)?;
            if from.x == to.x && from.y == to.y {
                return Err(invalid());
            }
            let mut path = format!("M{} {} L{} {}", from.x, from.y, to.x, to.y);
            if matches!(annotation, Annotation::Arrow { .. }) {
                let angle = (to.y - from.y).atan2(to.x - from.x);
                let length = (*weight * 4.0)
                    .max(8.0)
                    .min((to.x - from.x).hypot(to.y - from.y) * 0.5);
                for turn in [-0.5f32, 0.5] {
                    let tip = Point {
                        x: to.x - length * (angle + turn).cos(),
                        y: to.y - length * (angle + turn).sin(),
                    };
                    tip.check(width, height)?;
                    path.push_str(&format!(" M{} {} L{} {}", to.x, to.y, tip.x, tip.y));
                }
            }
            format!("<path d=\"{path}\" {}/>", stroke(color, *weight)?)
        }
        Annotation::Rectangle {
            rect,
            color,
            width: weight,
        }
        | Annotation::Ellipse {
            rect,
            color,
            width: weight,
        } => {
            rect.check(width, height)?;
            let style = stroke(color, *weight)?;
            if matches!(annotation, Annotation::Rectangle { .. }) {
                format!(
                    "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" {style}/>",
                    rect.x, rect.y, rect.width, rect.height
                )
            } else {
                format!(
                    "<ellipse cx=\"{}\" cy=\"{}\" rx=\"{}\" ry=\"{}\" {style}/>",
                    rect.x + rect.width / 2.0,
                    rect.y + rect.height / 2.0,
                    rect.width / 2.0,
                    rect.height / 2.0
                )
            }
        }
        Annotation::Text {
            point,
            text,
            color: value,
            font_size,
        } => {
            point.check(width, height)?;
            if !font_size.is_finite()
                || !(4.0..=256.0).contains(font_size)
                || text.trim().is_empty()
                || text.len() > 8192
                || text
                    .chars()
                    .any(|c| c.is_control() && c != '\n' && c != '\t')
                || text.lines().count() > 64
            {
                return Err(invalid());
            }
            let mut lines = String::new();
            for (index, line) in text.lines().enumerate() {
                lines.push_str(&format!(
                    "<tspan x=\"{}\" y=\"{}\">{}</tspan>",
                    point.x,
                    point.y + *font_size * 1.2 * index as f32,
                    quick_xml::escape::escape(line)
                ));
            }
            format!(
                "<text font-family=\"sans-serif\" font-size=\"{font_size}\" dominant-baseline=\"text-before-edge\" xml:space=\"preserve\" fill=\"{}\">{lines}</text>",
                color(value)?
            )
        }
    })
}

fn annotate(image: &mut RgbaImage, annotations: &[Annotation]) -> HostResult<()> {
    if annotations.is_empty() {
        return Ok(());
    }
    let (width, height) = image.dimensions();
    let mut svg =
        format!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}\" height=\"{height}\">");
    for (index, annotation) in annotations.iter().enumerate() {
        svg.push_str(&format!(
            "<g id=\"annotation-{index}\">{}</g>",
            annotation_svg(annotation, width, height)?
        ));
    }
    svg.push_str("</svg>");
    let mut options = usvg::Options::default();
    // 字体按需加载一次；SVG 全部由已校验结构生成，不接受外部资源或任意 SVG。
    if annotations
        .iter()
        .any(|a| matches!(a, Annotation::Text { .. }))
    {
        static FONTS: std::sync::Mutex<std::sync::Weak<usvg::fontdb::Database>> =
            std::sync::Mutex::new(std::sync::Weak::new());
        let fontdb = {
            let mut guard = FONTS.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(existing) = guard.upgrade() {
                existing
            } else {
                let mut fonts = usvg::fontdb::Database::new();
                fonts.load_system_fonts();
                #[cfg(windows)]
                fonts.set_sans_serif_family("Microsoft YaHei");
                let arc = Arc::new(fonts);
                *guard = Arc::downgrade(&arc);
                arc
            }
        };
        options.fontdb = fontdb;
        if options.fontdb.is_empty() {
            return Err(HostError::new("NOT_FOUND", "没有可用的系统字体"));
        }
    }
    let tree = usvg::Tree::from_str(&svg, &options).map_err(|_| invalid())?;
    for index in 0..annotations.len() {
        let node = tree
            .node_by_id(&format!("annotation-{index}"))
            .ok_or_else(invalid)?;
        let bounds = node.abs_stroke_bounding_box();
        if bounds.left() < 0.0
            || bounds.top() < 0.0
            || bounds.right() > width as f32
            || bounds.bottom() > height as f32
        {
            return Err(invalid());
        }
    }
    let mut overlay = tiny_skia::Pixmap::new(width, height).ok_or_else(quota)?;
    resvg::render(
        &tree,
        tiny_skia::Transform::identity(),
        &mut overlay.as_mut(),
    );
    for (base, pixel) in image.pixels_mut().zip(overlay.pixels()) {
        let pixel = pixel.demultiply();
        base.blend(&Rgba([
            pixel.red(),
            pixel.green(),
            pixel.blue(),
            pixel.alpha(),
        ]));
    }
    Ok(())
}

pub fn edit(source: DynamicImage, edit: Edit) -> HostResult<DynamicImage> {
    if edit.annotations.len() > 256 || edit.redactions.len() > 128 {
        return Err(quota());
    }
    let mut image = if let Some(crop) = edit.crop {
        let (x, y, width, height) = crop.pixels(source.width(), source.height())?;
        source.crop_imm(x, y, width, height).to_rgba8()
    } else {
        source.to_rgba8()
    };
    annotate(&mut image, &edit.annotations)?;
    // 打码最后合成，所有区域（包括 alpha 通道）都被实际替换。
    for redaction in edit.redactions {
        let (x, y, width, height) = redaction.rect.pixels(image.width(), image.height())?;
        let block = redaction.block_size.unwrap_or(12);
        if !(2..=256).contains(&block) {
            return Err(invalid());
        }
        if matches!(redaction.mode, RedactionMode::Solid) {
            for py in y..y + height {
                for px in x..x + width {
                    image.put_pixel(px, py, Rgba([0, 0, 0, 255]));
                }
            }
            continue;
        }
        for by in (y..y + height).step_by(block as usize) {
            for bx in (x..x + width).step_by(block as usize) {
                let end_x = (bx + block).min(x + width);
                let end_y = (by + block).min(y + height);
                let mut sum = [0u64; 3];
                for py in by..end_y {
                    for px in bx..end_x {
                        let pixel = image.get_pixel(px, py);
                        for channel in 0..3 {
                            sum[channel] += (u64::from(pixel[channel]) * u64::from(pixel[3])
                                + 255 * (255 - u64::from(pixel[3])))
                                / 255;
                        }
                    }
                }
                let count = u64::from((end_x - bx) * (end_y - by));
                let pixel = Rgba([
                    (sum[0] / count) as u8,
                    (sum[1] / count) as u8,
                    (sum[2] / count) as u8,
                    255,
                ]);
                for py in by..end_y {
                    for px in bx..end_x {
                        image.put_pixel(px, py, pixel);
                    }
                }
            }
        }
    }
    Ok(DynamicImage::ImageRgba8(image))
}

pub fn pick(source: &DynamicImage, point: Point) -> HostResult<Value> {
    point.check(source.width(), source.height())?;
    if point.x.fract() != 0.0 || point.y.fract() != 0.0 {
        return Err(invalid());
    }
    let Rgba([r, g, b, a]) = source.get_pixel(point.x as u32, point.y as u32);
    Ok(json!({"r":r,"g":g,"b":b,"a":f64::from(a) / 255.0,"hex":format!("#{r:02x}{g:02x}{b:02x}")}))
}

pub fn export(bytes: Vec<u8>, mime: &str, format: Option<&str>) -> HostResult<Vec<u8>> {
    let Some(format) = format else {
        return Ok(bytes);
    };
    let expected = match format {
        "png" => "image/png",
        "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "mp4" => "video/mp4",
        _ => return Err(HostError::new("UNSUPPORTED_FORMAT", "不支持该导出格式")),
    };
    if mime == expected {
        return Ok(bytes);
    }
    let format = match format {
        "png" => image::ImageFormat::Png,
        "jpeg" => image::ImageFormat::Jpeg,
        "webp" => image::ImageFormat::WebP,
        _ => return Err(HostError::new("UNSUPPORTED_FORMAT", "导出格式与资产不兼容")),
    };
    encode(&decode(&bytes, mime)?, format)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source() -> DynamicImage {
        RgbaImage::from_fn(120, 80, |x, y| Rgba([x as u8, y as u8, 80, 255])).into()
    }

    fn apply(value: Value) -> HostResult<DynamicImage> {
        edit(source(), serde_json::from_value(value).unwrap())
    }

    #[test]
    fn crop_redaction_and_color_use_result_pixels_and_preserve_source() {
        let original = source();
        let result = edit(
            original.clone(),
            serde_json::from_value(json!({
                "crop":{"x":10,"y":20,"width":40,"height":30},
                "redactions":[
                    {"rect":{"x":0,"y":0,"width":4,"height":4},"mode":"solid"},
                    {"rect":{"x":10,"y":10,"width":4,"height":4},"mode":"mosaic","blockSize":2}
                ]
            }))
            .unwrap(),
        )
        .unwrap();
        assert_eq!((result.width(), result.height()), (40, 30));
        assert_eq!(result.to_rgba8().get_pixel(0, 0), &Rgba([0, 0, 0, 255]));
        assert_eq!(
            result.to_rgba8().get_pixel(10, 10),
            result.to_rgba8().get_pixel(11, 11)
        );
        assert_eq!(result.to_rgba8().get_pixel(5, 5), &Rgba([15, 25, 80, 255]));
        assert_eq!(
            pick(&result, Point { x: 5.0, y: 5.0 }).unwrap(),
            json!({"r":15,"g":25,"b":80,"a":1.0,"hex":"#0f1950"})
        );
        assert_eq!(
            original.to_rgba8().get_pixel(10, 20),
            &Rgba([10, 20, 80, 255])
        );
    }

    #[test]
    fn every_annotation_is_rasterized_including_system_font_text() {
        let cases = [
            json!({"kind":"pen","points":[{"x":10,"y":10},{"x":20,"y":20},{"x":30,"y":10}],"color":"#ff0000","width":3}),
            json!({"kind":"line","from":{"x":10,"y":10},"to":{"x":40,"y":10},"color":"red","width":3}),
            json!({"kind":"arrow","from":{"x":10,"y":10},"to":{"x":40,"y":40},"color":"rgb(255,0,0)","width":3}),
            json!({"kind":"rectangle","rect":{"x":10,"y":10,"width":30,"height":30},"color":"#f00","width":3}),
            json!({"kind":"ellipse","rect":{"x":10,"y":10,"width":30,"height":30},"color":"#ff0000ff","width":3}),
            json!({"kind":"text","point":{"x":10,"y":10},"text":"Sol 文字","color":"red","fontSize":14}),
        ];
        for annotation in cases {
            let result = apply(json!({"annotations":[annotation.clone()]}))
                .unwrap_or_else(|e| panic!("{annotation}: {e:?}"));
            assert!(
                result.to_rgba8().pixels().any(|p| p[0] > 200 && p[1] < 20),
                "{annotation}"
            );
        }
    }

    #[test]
    fn invalid_or_outside_edits_do_not_silently_clip_or_parse_markup() {
        for value in [
            json!({"crop":{"x":119,"y":0,"width":2,"height":1}}),
            json!({"crop":{"x":0.5,"y":0,"width":2,"height":1}}),
            json!({"crop":{"x":0,"y":0,"width":0,"height":1}}),
            json!({"crop":{"x":0,"y":0,"width":10,"height":10},"annotations":[{"kind":"line","from":{"x":1,"y":1},"to":{"x":20,"y":1},"width":1,"color":"red"}]}),
            json!({"annotations":[{"kind":"line","from":{"x":0,"y":0},"to":{"x":20,"y":0},"width":3,"color":"red"}]}),
            json!({"annotations":[{"kind":"line","from":{"x":10,"y":10},"to":{"x":20,"y":10},"width":1,"color":"red\"/><image href=\"file:///private\"/>"}]}),
            json!({"annotations":[{"kind":"text","point":{"x":110,"y":70},"text":"too wide","color":"red","fontSize":30}]}),
            json!({"redactions":[{"rect":{"x":0,"y":0,"width":1,"height":1},"mode":"mosaic","blockSize":0}]}),
        ] {
            assert_eq!(apply(value).unwrap_err().code, "INVALID_ARGUMENT");
        }
        assert!(pick(&source(), Point { x: 120.0, y: 0.0 }).is_err());
        assert!(pick(&source(), Point { x: 0.5, y: 0.0 }).is_err());
        assert!(
            pick(
                &source(),
                Point {
                    x: f32::NAN,
                    y: 0.0
                }
            )
            .is_err()
        );
        assert!(apply(json!({"annotations":[{"kind":"text","point":{"x":2,"y":2},"text":"<&>\"","color":"red","fontSize":12}]})).is_ok());
    }

    #[test]
    fn export_transcodes_real_formats_and_composites_jpeg_alpha() {
        let image: DynamicImage = RgbaImage::from_pixel(8, 8, Rgba([255, 0, 0, 0])).into();
        let png = encode(&image, image::ImageFormat::Png).unwrap();
        for (name, format) in [
            ("png", image::ImageFormat::Png),
            ("jpeg", image::ImageFormat::Jpeg),
            ("webp", image::ImageFormat::WebP),
        ] {
            let output = export(png.clone(), "image/png", Some(name)).unwrap();
            assert_eq!(image::guess_format(&output).unwrap(), format);
            let decoded = image::load_from_memory(&output).unwrap();
            assert_eq!((decoded.width(), decoded.height()), (8, 8));
            if name == "jpeg" {
                assert!(
                    decoded
                        .to_rgb8()
                        .pixels()
                        .all(|p| p.0.iter().all(|v| *v >= 250))
                );
            }
        }
        assert!(export(png, "image/png", Some("mp4")).is_err());
        assert_eq!(
            export(vec![1, 2], "video/mp4", Some("mp4")).unwrap(),
            [1, 2]
        );
    }

    #[test]
    fn jpeg_orientation_matches_preview_coordinates_before_editing() {
        let jpeg = encode(&source(), image::ImageFormat::Jpeg).unwrap();
        // EXIF little-endian IFD: Orientation=6 (rotate 90 degrees clockwise).
        let exif = [
            b'E', b'x', b'i', b'f', 0, 0, b'I', b'I', 42, 0, 8, 0, 0, 0, 1, 0, 0x12, 1, 3, 0, 1, 0,
            0, 0, 6, 0, 0, 0, 0, 0, 0, 0,
        ];
        let mut oriented = vec![0xff, 0xd8, 0xff, 0xe1, 0, (exif.len() + 2) as u8];
        oriented.extend_from_slice(&exif);
        oriented.extend_from_slice(&jpeg[2..]);
        let decoded = decode(&oriented, "image/jpeg").unwrap();
        assert_eq!((decoded.width(), decoded.height()), (80, 120));
        let result = edit(
            decoded,
            serde_json::from_value(json!({"crop":{"x":0,"y":100,"width":20,"height":20}})).unwrap(),
        )
        .unwrap();
        assert_eq!((result.width(), result.height()), (20, 20));
        assert!(result.to_rgb8().get_pixel(10, 10)[0] > 100);
    }
}

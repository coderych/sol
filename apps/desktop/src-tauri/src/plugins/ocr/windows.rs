use super::{Bounds, Recognition, Word, grayscale, invalid};
use crate::error::{HostError, HostResult};
use image::DynamicImage;
use std::time::{Duration, Instant};
use windows::{
    Foundation::AsyncStatus,
    Globalization::Language,
    Graphics::Imaging::{BitmapAlphaMode, BitmapPixelFormat, SoftwareBitmap},
    Media::Ocr::OcrEngine,
    Storage::Streams::DataWriter,
    Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
    core::HSTRING,
};

fn io(_: windows::core::Error) -> HostError {
    HostError::new("PROVIDER_ERROR", "Windows 本地 OCR 识别失败")
}
fn missing() -> HostError {
    HostError::new(
        "NOT_FOUND",
        "没有所需的本地 OCR 语言模型，请在 Windows 语言设置中安装",
    )
}
struct Apartment(bool);
impl Apartment {
    fn new() -> HostResult<Self> {
        match unsafe { RoInitialize(RO_INIT_MULTITHREADED) } {
            Ok(()) => Ok(Self(true)),
            Err(error) if error.code() == windows::Win32::Foundation::RPC_E_CHANGED_MODE => {
                Ok(Self(false))
            }
            Err(error) => Err(io(error)),
        }
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        if self.0 {
            unsafe { RoUninitialize() };
        }
    }
}
struct Bitmap(SoftwareBitmap);
impl Drop for Bitmap {
    fn drop(&mut self) {
        let _ = self.0.Close();
    }
}

pub(super) fn recognize(
    image: DynamicImage,
    language: Option<&str>,
    active: impl Fn() -> HostResult<()>,
) -> HostResult<Recognition> {
    let _apartment = Apartment::new()?;
    active()?;
    let engine = if let Some(tag) = language {
        let language = Language::CreateLanguage(&HSTRING::from(tag)).map_err(|_| invalid())?;
        if !OcrEngine::IsLanguageSupported(&language).map_err(io)? {
            return Err(missing());
        }
        OcrEngine::TryCreateFromLanguage(&language).map_err(|_| missing())?
    } else {
        // 优先用户语言；没有匹配的首选语言时使用实际安装的第一个模型。
        OcrEngine::TryCreateFromUserProfileLanguages()
            .or_else(|_| {
                OcrEngine::TryCreateFromLanguage(
                    &OcrEngine::AvailableRecognizerLanguages()?.GetAt(0)?,
                )
            })
            .map_err(|_| missing())?
    };
    let max = OcrEngine::MaxImageDimension().map_err(io)?;
    if image.width() > max || image.height() > max {
        return Err(HostError::new(
            "QUOTA_EXCEEDED",
            format!("OCR 图像宽高不得超过 {max} 像素，请先裁剪"),
        ));
    }
    let width = image.width();
    let height = image.height();
    // 透明像素合成到白色再识别，避免隐形 RGB 被当作可见文字。
    let gray = grayscale(&image).into_raw();
    let writer = DataWriter::new().map_err(io)?;
    writer.WriteBytes(&gray).map_err(io)?;
    let buffer = writer.DetachBuffer().map_err(io)?;
    writer.Close().map_err(io)?;
    let bitmap = Bitmap(
        SoftwareBitmap::CreateCopyWithAlphaFromBuffer(
            &buffer,
            BitmapPixelFormat::Gray8,
            width as i32,
            height as i32,
            BitmapAlphaMode::Ignore,
        )
        .map_err(io)?,
    );
    active()?;
    let operation = engine.RecognizeAsync(&bitmap.0).map_err(io)?;
    let started = Instant::now();
    let result = (|| {
        loop {
            active()?;
            if started.elapsed() > Duration::from_secs(10) {
                return Err(HostError::new("TIMEOUT", "本地 OCR 超时"));
            }
            if operation.Status().map_err(io)? != AsyncStatus::Started {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let result = operation.GetResults().map_err(io)?;
        let mut words = Vec::new();
        for line in result.Lines().map_err(io)? {
            for word in line.Words().map_err(io)? {
                active()?;
                let rect = word.BoundingRect().map_err(io)?;
                if ![rect.X, rect.Y, rect.Width, rect.Height]
                    .iter()
                    .all(|value| value.is_finite())
                    || rect.X < 0.0
                    || rect.Y < 0.0
                    || rect.Width <= 0.0
                    || rect.Height <= 0.0
                    || rect.X + rect.Width > width as f32
                    || rect.Y + rect.Height > height as f32
                {
                    return Err(HostError::new("PROVIDER_ERROR", "OCR 引擎返回无效文字区域"));
                }
                words.push(Word {
                    text: word.Text().map_err(io)?.to_string(),
                    bounds: Bounds {
                        x: rect.X,
                        y: rect.Y,
                        width: rect.Width,
                        height: rect.Height,
                    },
                });
            }
        }
        Ok(Recognition {
            text: result.Text().map_err(io)?.to_string(),
            language: engine
                .RecognizerLanguage()
                .map_err(io)?
                .LanguageTag()
                .map_err(io)?
                .to_string(),
            words,
        })
    })();
    if result.is_err() {
        let _ = operation.Cancel();
    }
    let _ = operation.Close();
    result
}

use super::{Recognition, Word, vision_bounds};
use crate::error::{HostError, HostResult};
use image::DynamicImage;
use objc2::{
    rc::{Retained, autoreleasepool},
    runtime::AnyClass,
};
use objc2_foundation::{NSArray, NSData, NSString};
use objc2_vision::{
    VNRecognizeTextRequest, VNRequest, VNRequestTextRecognitionLevel, VNSequenceRequestHandler,
};
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

fn provider() -> HostError {
    HostError::new("PROVIDER_ERROR", "macOS Vision 本地识别失败")
}

// 只把 VNRequest 的 cancel 入口交给监视线程；配置、执行与结果始终留在原线程。
// Vision 的 cancel 用于中止正在其他队列执行的请求；持有引用直到监视线程退出。
struct Cancellation(Retained<VNRequest>);
unsafe impl Send for Cancellation {}
impl Cancellation {
    fn cancel(&self) {
        unsafe { self.0.cancel() };
    }
}

pub(super) fn recognize(
    image: DynamicImage,
    language: Option<&str>,
    active: impl Fn() -> HostResult<()> + Sync,
) -> HostResult<Recognition> {
    autoreleasepool(|_| {
        active()?;
        if AnyClass::get(c"VNRecognizeTextRequest").is_none() {
            return Err(HostError::new(
                "UNSUPPORTED_FEATURE",
                "本地 OCR 需要 macOS 10.15 或更新版本",
            ));
        }
        let request = VNRecognizeTextRequest::new();
        request.setRecognitionLevel(VNRequestTextRecognitionLevel::Accurate);
        // 兼容 macOS 10.15 的查询入口，按系统实际安装的模型选择，不自行下载。
        #[allow(deprecated)]
        let available = unsafe {
            VNRecognizeTextRequest::supportedRecognitionLanguagesForTextRecognitionLevel_revision_error(
                request.recognitionLevel(), request.revision(),
            )
        }.map_err(|_| provider())?;
        let tags: Vec<_> = available.iter().map(|tag| tag.to_string()).collect();
        let selected = if let Some(language) = language {
            tags.iter()
                .find(|tag| tag.eq_ignore_ascii_case(language))
                .or_else(|| {
                    (!language.contains('-'))
                        .then(|| {
                            tags.iter().find(|tag| {
                                tag.split('-')
                                    .next()
                                    .is_some_and(|prefix| prefix.eq_ignore_ascii_case(language))
                            })
                        })
                        .flatten()
                })
                .ok_or_else(|| HostError::new("NOT_FOUND", "Vision 没有所需的本地 OCR 语言模型"))?
        } else {
            let defaults = unsafe { request.recognitionLanguages() };
            let preferred: Vec<_> = defaults.iter().map(|tag| tag.to_string()).collect();
            tags.iter()
                .find(|tag| preferred.contains(tag))
                .or_else(|| tags.first())
                .ok_or_else(|| HostError::new("NOT_FOUND", "Vision 没有可用的本地 OCR 语言模型"))?
        };
        let recognition_language = NSString::from_str(selected);
        request.setRecognitionLanguages(&NSArray::from_slice(&[&*recognition_language]));
        let data = NSData::with_bytes(&super::png(&image)?);
        let handler = unsafe { VNSequenceRequestHandler::new() };
        let cancel = Cancellation(request.clone().into_super().into_super());
        let done = AtomicBool::new(false);
        std::thread::scope(|scope| {
            let finished = &done;
            let check = &active;
            let monitor = scope.spawn(move || {
                autoreleasepool(|_| {
                    let started = Instant::now();
                    while !finished.load(Ordering::Acquire) {
                        let status = check().and_then(|()| {
                            if started.elapsed() >= Duration::from_secs(10) {
                                Err(HostError::new("TIMEOUT", "本地 OCR 超时"))
                            } else {
                                Ok(())
                            }
                        });
                        if let Err(error) = status {
                            cancel.cancel();
                            return Err(error);
                        }
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    Ok(())
                })
            });
            let outcome = unsafe {
                handler.performRequests_onImageData_error(
                    &NSArray::from_slice(&[&request as &VNRequest]),
                    &data,
                )
            };
            done.store(true, Ordering::Release);
            monitor.join().map_err(|_| provider())??;
            outcome.map_err(|_| provider())?;
            active()?;
            let mut words = Vec::new();
            for observation in request.results().ok_or_else(provider)?.iter() {
                active()?;
                let candidate = observation
                    .topCandidates(1)
                    .firstObject()
                    .ok_or_else(provider)?;
                let text = candidate.string().to_string();
                if text.trim().is_empty() {
                    continue;
                }
                let rect = unsafe { observation.boundingBox() };
                let bounds = vision_bounds(
                    [
                        rect.origin.x,
                        rect.origin.y,
                        rect.size.width,
                        rect.size.height,
                    ],
                    image.width(),
                    image.height(),
                )?;
                words.push(Word { text, bounds });
            }
            let text = words
                .iter()
                .map(|word| word.text.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            if text.len() > 1024 * 1024 {
                return Err(HostError::new("QUOTA_EXCEEDED", "OCR 文本超过 1 MiB"));
            }
            Ok(Recognition {
                text,
                language: selected.clone(),
                words,
            })
        })
    })
}

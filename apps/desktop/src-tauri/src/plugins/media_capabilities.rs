use super::{record, screen};
use crate::error::HostError;
use crate::error::HostResult;
use std::collections::HashMap;

pub(super) fn is_media(feature: &str) -> bool {
    matches!(
        feature,
        "screen:capture"
            | "screen:scroll-auto"
            | "screen:scroll-manual"
            | "screen:record"
            | "record:mp4"
            | "record:gif"
            | "record:system-audio"
            | "record:microphone"
            | "record:pause"
    )
}
pub(super) fn probe(features: &[String]) -> HashMap<String, HostResult<()>> {
    if !cfg!(windows) {
        let capture = features
            .iter()
            .any(|feature| {
                matches!(
                    feature.as_str(),
                    "screen:capture" | "screen:scroll-auto" | "screen:scroll-manual"
                )
            })
            .then(screen::probe);
        let recording = features
            .iter()
            .any(|feature| matches!(feature.as_str(), "screen:record" | "record:pause"));
        let gif = (recording || features.iter().any(|feature| feature == "record:gif"))
            .then(|| record::probe(record::Format::Gif));
        let mp4 = (recording || features.iter().any(|feature| feature == "record:mp4"))
            .then(|| record::probe(record::Format::Mp4));
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        let native_record = recording.then(screen::probe_record);
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        let native_record: Option<HostResult<()>> = recording.then(|| {
            Err(HostError::new(
                "UNSUPPORTED_PLATFORM",
                "此平台尚未接入录制任务",
            ))
        });
        return features
            .iter()
            .filter(|feature| is_media(feature))
            .map(|feature| {
                (
                    feature.clone(),
                    match feature.as_str() {
                        "screen:capture" => capture.clone().unwrap(),
                        "screen:scroll-auto" | "screen:scroll-manual" => capture
                            .clone()
                            .unwrap()
                            .and_then(|_| screen::probe_scroll(feature == "screen:scroll-manual")),
                        "record:gif" => gif.clone().unwrap(),
                        "record:mp4" => mp4.clone().unwrap(),
                        "record:system-audio" | "record:microphone" => {
                            audio(feature == "record:microphone")
                        }
                        "screen:record" | "record:pause" => native_record
                            .clone()
                            .unwrap()
                            .and(mp4.clone().unwrap().or(gif.clone().unwrap())),
                        _ => Err(HostError::new(
                            "UNSUPPORTED_PLATFORM",
                            "此平台尚未接入完整屏幕与录制能力",
                        )),
                    },
                )
            })
            .collect();
    }
    let mut results = HashMap::new();
    let requested = |feature: &str| features.iter().any(|value| value == feature);
    let recording = requested("screen:record") || requested("record:pause");
    let capture = if recording
        || features
            .iter()
            .any(|feature| feature.starts_with("screen:") && is_media(feature))
    {
        screen::probe()
    } else {
        Ok(())
    };
    let mp4 = (recording || requested("record:mp4")).then(|| record::probe(record::Format::Mp4));
    let gif = (recording || requested("record:gif")).then(|| record::probe(record::Format::Gif));
    for feature in features.iter().filter(|feature| is_media(feature)) {
        if results.contains_key(feature) {
            continue;
        }
        let result = match feature.as_str() {
            "screen:capture" | "screen:scroll-auto" | "screen:scroll-manual" => capture.clone(),
            "record:mp4" => mp4.clone().unwrap(),
            "record:gif" => gif.clone().unwrap(),
            "screen:record" | "record:pause" => capture
                .clone()
                .and(mp4.clone().unwrap().or(gif.clone().unwrap())),
            "record:system-audio" | "record:microphone" => audio(feature == "record:microphone"),
            _ => unreachable!(),
        };
        results.insert(feature.clone(), result);
    }
    results
}
fn audio(microphone: bool) -> HostResult<()> {
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    {
        record::audio::probe(if microphone {
            record::audio::Kind::Microphone
        } else {
            record::audio::Kind::System
        })
    }
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        let _ = microphone;
        Err(HostError::new(
            "UNSUPPORTED_PLATFORM",
            "此平台尚未接入录制音源",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn codec_probes_decode_generated_samples() {
        record::probe(record::Format::Gif).unwrap();
        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
        record::probe(record::Format::Mp4).unwrap();
    }
}

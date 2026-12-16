use super::{Bounds, Recognition, Word};
use crate::error::{HostError, HostResult};

fn provider() -> HostError {
    HostError::new("PROVIDER_ERROR", "Tesseract 本地识别失败或返回无效结果")
}

fn model(language: Option<&str>, available: &[&str]) -> HostResult<(String, String)> {
    let requested = language.unwrap_or("en");
    let lower = requested.to_ascii_lowercase();
    let name = match lower.as_str() {
        "zh" | "zh-cn" | "zh-sg" | "zh-hans" => "chi_sim",
        "zh-tw" | "zh-hk" | "zh-mo" | "zh-hant" => "chi_tra",
        _ => match lower.split('-').next().unwrap_or("") {
            "en" => "eng",
            "ja" => "jpn",
            "ko" => "kor",
            "fr" => "fra",
            "de" => "deu",
            "es" => "spa",
            "it" => "ita",
            "pt" => "por",
            "ru" => "rus",
            "ar" => "ara",
            _ => lower.as_str(),
        },
    };
    let selected = available
        .iter()
        .copied()
        .find(|item| *item == name)
        .or_else(|| {
            language
                .is_none()
                .then(|| available.iter().copied().find(|item| *item != "osd"))
                .flatten()
        })
        .ok_or_else(|| {
            HostError::new(
                "NOT_FOUND",
                "没有所需的本地 OCR 模型，请安装 Tesseract 语言数据",
            )
        })?;
    let tag = if language.is_some() {
        requested
    } else {
        match selected {
            "eng" => "en",
            "chi_sim" => "zh-Hans",
            "chi_tra" => "zh-Hant",
            "jpn" => "ja",
            "kor" => "ko",
            "fra" => "fr",
            "deu" => "de",
            "spa" => "es",
            "ita" => "it",
            "por" => "pt",
            "rus" => "ru",
            "ara" => "ar",
            other => other,
        }
    };
    Ok((selected.into(), tag.into()))
}

fn parse(bytes: &[u8], width: u32, height: u32, language: String) -> HostResult<Recognition> {
    let tsv = std::str::from_utf8(bytes).map_err(|_| provider())?;
    let mut lines = tsv.lines();
    if lines.next()
        != Some(
            "level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext",
        )
    {
        return Err(provider());
    }
    let mut words = Vec::new();
    let mut text = String::new();
    let mut last_line = None;
    for line in lines {
        let fields: Vec<_> = line.splitn(12, '\t').collect();
        if fields.len() != 12 {
            return Err(provider());
        }
        let mut numbers = [0u32; 10];
        for (number, field) in numbers.iter_mut().zip(&fields[..10]) {
            *number = field.parse().map_err(|_| provider())?;
        }
        if !(1..=5).contains(&numbers[0]) {
            return Err(provider());
        }
        if numbers[0] != 5 {
            continue;
        }
        let confidence: f32 = fields[10].parse().map_err(|_| provider())?;
        if !confidence.is_finite() || !(-1.0..=100.0).contains(&confidence) {
            return Err(provider());
        }
        if fields[11].trim().is_empty() {
            continue;
        }
        let bounds = Bounds {
            x: numbers[6] as f32,
            y: numbers[7] as f32,
            width: numbers[8] as f32,
            height: numbers[9] as f32,
        };
        bounds.check(width, height)?;
        let current = [numbers[1], numbers[2], numbers[3], numbers[4]];
        if !text.is_empty() {
            text.push(if last_line == Some(current) {
                ' '
            } else {
                '\n'
            });
        }
        text.push_str(fields[11]);
        last_line = Some(current);
        words.push(Word {
            text: fields[11].into(),
            bounds,
        });
    }
    Ok(Recognition {
        text,
        language,
        words,
    })
}

#[cfg(target_os = "linux")]
fn run(args: &[&str], input: &[u8], active: &impl Fn() -> HostResult<()>) -> HostResult<Vec<u8>> {
    use std::{
        io::{Read, Write},
        process::{Command, Stdio},
        time::{Duration, Instant},
    };
    active()?;
    let mut child = Command::new("/usr/bin/tesseract")
        .args(args)
        .env("OMP_THREAD_LIMIT", "2")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| HostError::new("NOT_FOUND", "请安装本地 Tesseract 5 及语言模型"))?;
    let mut stdin = child.stdin.take().ok_or_else(provider)?;
    let stdout = child.stdout.take().ok_or_else(provider)?;
    std::thread::scope(|scope| {
        let writer = scope.spawn(move || stdin.write_all(input));
        let reader = scope.spawn(move || {
            let mut bytes = Vec::new();
            stdout
                .take(1024 * 1024 + 1)
                .read_to_end(&mut bytes)
                .map_err(|_| provider())?;
            if bytes.len() > 1024 * 1024 {
                return Err(HostError::new("QUOTA_EXCEEDED", "OCR 文本超过 1 MiB"));
            }
            Ok(bytes)
        });
        let started = Instant::now();
        let status = loop {
            let state = active().and_then(|()| {
                if started.elapsed() >= Duration::from_secs(10) {
                    Err(HostError::new("TIMEOUT", "本地 OCR 超时"))
                } else {
                    child.try_wait().map_err(|_| provider())
                }
            });
            match state {
                Ok(Some(status)) => break Ok(status),
                Ok(None) => std::thread::sleep(Duration::from_millis(10)),
                Err(error) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break Err(error);
                }
            }
        };
        let written = writer.join().map_err(|_| provider());
        let bytes = reader.join().map_err(|_| provider());
        let status = status?;
        let bytes = bytes??;
        if !status.success() {
            return Err(provider());
        }
        written?.map_err(|_| provider())?;
        Ok(bytes)
    })
}

#[cfg(target_os = "linux")]
static TESSERACT_LANGS: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();

#[cfg(target_os = "linux")]
fn list_langs(active: &impl Fn() -> HostResult<()>) -> HostResult<&'static [String]> {
    if let Some(langs) = TESSERACT_LANGS.get() {
        return Ok(langs.as_slice());
    }
    let listing = run(&["--list-langs"], &[], active)?;
    let listing = std::str::from_utf8(&listing).map_err(|_| provider())?;
    let available: Vec<String> = listing
        .lines()
        .filter(|line| {
            !line.is_empty()
                && line.len() <= 64
                && line.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        })
        .map(str::to_owned)
        .collect();
    let _ = TESSERACT_LANGS.set(available);
    Ok(TESSERACT_LANGS.get().map(Vec::as_slice).unwrap_or(&[]))
}

#[cfg(target_os = "linux")]
pub(super) fn recognize(
    image: image::DynamicImage,
    language: Option<&str>,
    active: impl Fn() -> HostResult<()>,
) -> HostResult<Recognition> {
    let cached = list_langs(&active)?;
    let available: Vec<&str> = cached.iter().map(String::as_str).collect();
    let (model, language) = model(language, &available)?;
    let output = run(
        &["stdin", "stdout", "-l", &model, "--psm", "3", "tsv"],
        &super::png(&image)?,
        &active,
    )?;
    active()?;
    parse(&output, image.width(), image.height(), language)
}

#[cfg(test)]
mod tests {
    use super::*;
    const HEADER: &str = "level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext\n";
    #[test]
    fn tesseract_boxes_preserve_lines_and_asset_coordinates() {
        let output = format!(
            "{HEADER}5\t1\t1\t1\t1\t1\t10\t20\t30\t10\t95.5\tHello\n5\t1\t1\t1\t1\t2\t45\t20\t30\t10\t80\tworld\n5\t1\t1\t1\t2\t1\t10\t40\t30\t10\t99\t下一行\n"
        );
        let result = parse(output.as_bytes(), 100, 60, "en".into()).unwrap();
        assert_eq!(result.text, "Hello world\n下一行");
        assert_eq!(result.language, "en");
        assert_eq!(result.words.len(), 3);
        assert_eq!(result.words[2].bounds.y, 40.0);
        for row in [
            "5\t1\t1\t1\t1\t1\t90\t0\t20\t10\t95\tout",
            "5\t1\t1\t1\t1\t1\t0\t0\t20\t10\tNaN\tbad",
            "5\t1\t1\t1\t1\t1\t-1\t0\t20\t10\t99\tbad",
            "garbage",
        ] {
            assert!(parse(format!("{HEADER}{row}").as_bytes(), 100, 60, "en".into()).is_err());
        }
        assert!(parse(b"not tsv", 100, 60, "en".into()).is_err());
    }
    #[test]
    fn requested_model_never_falls_back_to_another_language() {
        assert_eq!(
            model(Some("zh-Hant"), &["eng", "chi_sim", "chi_tra"]).unwrap(),
            ("chi_tra".into(), "zh-Hant".into())
        );
        assert!(model(Some("zh-Hant"), &["eng", "chi_sim"]).is_err());
        assert_eq!(
            model(None, &["osd", "chi_sim"]).unwrap(),
            ("chi_sim".into(), "zh-Hans".into())
        );
        assert!(model(None, &["osd"]).is_err());
        assert!(model(Some("en;anything"), &["eng"]).is_err());
    }
}

use crate::error::{HostError, HostResult};
use image::RgbaImage;

fn mismatch() -> HostError {
    HostError::new(
        "PROVIDER_ERROR",
        "滚动图像无法唯一配准，请选择静态内容区域并减小滚动距离",
    )
}
fn quota() -> HostError {
    HostError::new("QUOTA_EXCEEDED", "长图达到高度或 32 Mi 像素限制")
}

pub(super) struct Stitcher {
    pub image: RgbaImage,
    previous: RgbaImage,
    fixed: Option<(u32, u32)>,
    max_height: u32,
    pub frames: u32,
}
impl Stitcher {
    pub fn new(image: RgbaImage, max_height: u32) -> HostResult<Self> {
        if image.width() == 0
            || image.height() < 64
            || max_height < image.height()
            || u64::from(image.width()) * u64::from(max_height) > 32 * 1024 * 1024
        {
            return Err(quota());
        }
        Ok(Self {
            previous: image.clone(),
            image,
            fixed: None,
            max_height,
            frames: 1,
        })
    }
    pub fn append(&mut self, next: RgbaImage) -> HostResult<bool> {
        if next.dimensions() != self.previous.dimensions() {
            return Err(mismatch());
        }
        let (width, height) = next.dimensions();
        let before = rows(&self.previous);
        let after = rows(&next);
        if before == after {
            let (left, right) = margins(width);
            if (0..height).all(|y| {
                let start = ((y * width + left) * 4) as usize;
                let end = ((y * width + right) * 4) as usize;
                self.previous.as_raw()[start..end] == next.as_raw()[start..end]
            }) {
                return Ok(false);
            }
            return Err(mismatch());
        }
        let (top, bottom) = self.fixed.unwrap_or_else(|| {
            let top = before
                .iter()
                .zip(&after)
                .take((height / 4) as usize)
                .take_while(|(a, b)| a == b)
                .count() as u32;
            let bottom = before
                .iter()
                .rev()
                .zip(after.iter().rev())
                .take((height / 4) as usize)
                .take_while(|(a, b)| a == b)
                .count() as u32;
            (top, bottom)
        });
        if before[..top as usize] != after[..top as usize]
            || before[(height - bottom) as usize..] != after[(height - bottom) as usize..]
        {
            return Err(mismatch());
        }
        let previous = &before[top as usize..(height - bottom) as usize];
        let current = &after[top as usize..(height - bottom) as usize];
        let mut displacement = None;
        for offset in 1..previous.len().saturating_sub(31) {
            if previous[offset..] == current[..current.len() - offset] {
                if displacement.is_some() {
                    return Err(mismatch());
                }
                displacement = Some(offset as u32);
            }
        }
        if displacement.is_none() {
            let output = rows(&self.image);
            let (left, right) = margins(width);
            if output
                .windows(current.len())
                .enumerate()
                .any(|(offset, rows)| {
                    rows == current
                        && (0..current.len()).all(|y| {
                            let start = ((top as usize + y) * width as usize + left as usize) * 4;
                            let target = ((offset + y) * width as usize + left as usize) * 4;
                            let count = ((right - left) * 4) as usize;
                            next.as_raw()[start..start + count]
                                == self.image.as_raw()[target..target + count]
                        })
                })
            {
                return Ok(false);
            }
        }
        let offset = displacement.ok_or_else(mismatch)?;
        // 哈希只用于搜索；提交前逐字节核对重叠区域，不能因哈希碰撞拼错像素。
        let (left, right) = margins(width);
        for y in top..height - bottom - offset {
            let start = ((y * width + left) * 4) as usize;
            let end = ((y * width + right) * 4) as usize;
            let source = (offset * width * 4) as usize;
            if next.as_raw()[start..end] != self.previous.as_raw()[start + source..end + source] {
                return Err(mismatch());
            }
        }
        let output_height = self.image.height().checked_add(offset).ok_or_else(quota)?;
        if output_height > self.max_height
            || u64::from(width) * u64::from(output_height) > 32 * 1024 * 1024
        {
            return Err(quota());
        }
        let mut output = RgbaImage::new(width, output_height);
        let retained = ((self.image.height() - bottom) * width * 4) as usize;
        output.as_mut()[..retained].copy_from_slice(&self.image.as_raw()[..retained]);
        let added = ((height - bottom - offset) * width * 4) as usize;
        output.as_mut()[retained..].copy_from_slice(&next.as_raw()[added..]);
        self.image = output;
        self.previous = next;
        self.fixed = Some((top, bottom));
        self.frames += 1;
        Ok(true)
    }
}

fn margins(width: u32) -> (u32, u32) {
    // 留出原生边框和滚动条；成图仍保留原始宽度与像素。
    if width > 64 {
        (8, width - 24)
    } else {
        (0, width)
    }
}
fn rows(image: &RgbaImage) -> Vec<u64> {
    let (left, right) = margins(image.width());
    (0..image.height())
        .map(|y| {
            let start = ((y * image.width() + left) * 4) as usize;
            let end = ((y * image.width() + right) * 4) as usize;
            image.as_raw()[start..end]
                .iter()
                .fold(0xcbf29ce484222325u64, |hash, byte| {
                    (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3)
                })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn content() -> RgbaImage {
        RgbaImage::from_fn(96, 500, |x, y| {
            image::Rgba([
                (y % 251) as u8,
                ((x * 17 + y * 7) % 253) as u8,
                (y / 251) as u8,
                255,
            ])
        })
    }
    fn viewport(source: &RgbaImage, offset: u32) -> RgbaImage {
        let mut frame = RgbaImage::from_pixel(96, 160, image::Rgba([9, 8, 7, 255]));
        for y in 12..148 {
            for x in 0..96 {
                frame.put_pixel(x, y, *source.get_pixel(x, offset + y - 12));
            }
        }
        frame
    }
    #[test]
    fn moving_pixels_preserve_single_header_footer_and_remove_overlap() {
        let source = content();
        let first = viewport(&source, 0);
        let mut stitch = Stitcher::new(first.clone(), 500).unwrap();
        assert!(!stitch.append(first).unwrap());
        assert!(stitch.append(viewport(&source, 60)).unwrap());
        assert!(stitch.append(viewport(&source, 120)).unwrap());
        assert!(!stitch.append(viewport(&source, 0)).unwrap());
        assert!(!stitch.append(viewport(&source, 60)).unwrap());
        assert_eq!(stitch.frames, 3);
        assert_eq!(stitch.image.dimensions(), (96, 280));
        for y in 12..268 {
            for x in 0..96 {
                assert_eq!(stitch.image.get_pixel(x, y), source.get_pixel(x, y - 12));
            }
        }
        assert_eq!(
            *stitch.image.get_pixel(30, 279),
            image::Rgba([9, 8, 7, 255])
        );
    }
    #[test]
    fn failed_alignment_ambiguity_and_quota_do_not_change_previous_result() {
        let source = content();
        let mut stitch = Stitcher::new(viewport(&source, 0), 180).unwrap();
        let original = stitch.image.clone();
        assert_eq!(
            stitch.append(viewport(&source, 60)).unwrap_err().code,
            "QUOTA_EXCEEDED"
        );
        assert_eq!(stitch.image, original);
        let mut dynamic = viewport(&source, 30);
        dynamic.put_pixel(30, 20, image::Rgba([255, 0, 0, 255]));
        assert_eq!(stitch.append(dynamic).unwrap_err().code, "PROVIDER_ERROR");
        assert_eq!(stitch.image, original);
        let stripes = RgbaImage::from_fn(96, 160, |_, y| image::Rgba([(y % 8) as u8, 0, 0, 255]));
        let shifted = RgbaImage::from_fn(96, 160, |_, y| {
            image::Rgba([((y + 1) % 8) as u8, 0, 0, 255])
        });
        let mut ambiguous = Stitcher::new(stripes, 500).unwrap();
        assert_eq!(
            ambiguous.append(shifted).unwrap_err().code,
            "PROVIDER_ERROR"
        );
        assert!(Stitcher::new(RgbaImage::new(8192, 64), 8192).is_err());
    }
}

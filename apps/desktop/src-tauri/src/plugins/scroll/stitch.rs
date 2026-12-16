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
        self.frames += 1;
        Ok(true)
    }

    /// Tolerant fallback for real-world desktop apps where ClearType antialiasing,
    /// fading scrollbars, or hover states differ by a few RGB units between frames.
    pub fn append_tolerant(&mut self, next: RgbaImage) -> HostResult<bool> {
        match self.append(next.clone()) {
            Ok(changed) => return Ok(changed),
            Err(err) if err.code != "PROVIDER_ERROR" => return Err(err),
            Err(_) => {}
        }
        if next.dimensions() != self.previous.dimensions() {
            return Err(mismatch());
        }
        let (width, height) = next.dimensions();
        let (left, right) = margins(width);
        let usable_w = right.saturating_sub(left);
        if usable_w < 8 || height < 64 {
            return Err(mismatch());
        }
        let col_step = (usable_w / 48).max(1);

        let row_mad = |img_a: &RgbaImage, ya: u32, img_b: &RgbaImage, yb: u32| -> f32 {
            let raw_a = img_a.as_raw();
            let raw_b = img_b.as_raw();
            let base_a = (ya * width) as usize;
            let base_b = (yb * width) as usize;
            let mut sum = 0u64;
            let mut count = 0u64;
            let mut x = left;
            while x < right {
                let ia = (base_a + x as usize) * 4;
                let ib = (base_b + x as usize) * 4;
                sum += u64::from(raw_a[ia].abs_diff(raw_b[ib]))
                    + u64::from(raw_a[ia + 1].abs_diff(raw_b[ib + 1]))
                    + u64::from(raw_a[ia + 2].abs_diff(raw_b[ib + 2]));
                count += 3;
                x += col_step;
            }
            if count == 0 {
                255.0
            } else {
                sum as f32 / count as f32
            }
        };

        // Check if virtually identical to previous frame (reached end of scroll)
        let mut frame_sum = 0.0f32;
        let mut frame_rows = 0u32;
        let mut y = 0;
        while y < height {
            frame_sum += row_mad(&self.previous, y, &next, y);
            frame_rows += 1;
            y += 4;
        }
        if frame_rows > 0 && (frame_sum / frame_rows as f32) < 2.0 {
            return Ok(false);
        }

        // Detect static top header / bottom footer per-frame (without permanently locking
        // blank dark margins across future frames).
        let max_fixed = height / 4;
        let mut top = 0u32;
        while top < max_fixed && row_mad(&self.previous, top, &next, top) < 2.5 {
            top += 1;
        }
        let mut bottom = 0u32;
        while bottom < max_fixed
            && row_mad(
                &self.previous,
                height - 1 - bottom,
                &next,
                height - 1 - bottom,
            ) < 2.5
        {
            bottom += 1;
        }
        let scroll_h = height.saturating_sub(top + bottom);
        if scroll_h < 48 {
            return Err(mismatch());
        }
        let max_offset = scroll_h.saturating_sub(32);
        let eval_offset = |offset: u32| -> f32 {
            let overlap = scroll_h - offset;
            let row_step = (overlap / 28).max(1);
            let mut sum = 0.0f32;
            let mut cnt = 0u32;
            let mut r = 0;
            while r < overlap {
                sum += row_mad(&self.previous, top + offset + r, &next, top + r);
                cnt += 1;
                r += row_step;
            }
            if cnt == 0 { 255.0 } else { sum / cnt as f32 }
        };
        let eval_up_offset = |offset: u32| -> f32 {
            let overlap = scroll_h - offset;
            let row_step = (overlap / 28).max(1);
            let mut sum = 0.0f32;
            let mut cnt = 0u32;
            let mut r = 0;
            while r < overlap {
                sum += row_mad(&self.previous, top + r, &next, top + offset + r);
                cnt += 1;
                r += row_step;
            }
            if cnt == 0 { 255.0 } else { sum / cnt as f32 }
        };

        // Coarse search (step 2) then fine search (±2) for downward and upward scroll
        let mut best_offset = 0u32;
        let mut best_mad = f32::MAX;
        let mut best_up_mad = f32::MAX;
        let mut best_up_offset = 0u32;
        let mut cand = 2u32;
        while cand <= max_offset {
            let m = eval_offset(cand);
            if m < best_mad {
                best_mad = m;
                best_offset = cand;
            }
            let mu = eval_up_offset(cand);
            if mu < best_up_mad {
                best_up_mad = mu;
                best_up_offset = cand;
            }
            cand += 2;
        }
        if best_offset > 0 {
            let lo = best_offset.saturating_sub(2).max(1);
            let hi = (best_offset + 2).min(max_offset);
            for c in lo..=hi {
                let m = eval_offset(c);
                if m < best_mad {
                    best_mad = m;
                    best_offset = c;
                }
            }
        }
        if best_up_offset > 0 {
            let lo = best_up_offset.saturating_sub(2).max(1);
            let hi = (best_up_offset + 2).min(max_offset);
            for c in lo..=hi {
                let mu = eval_up_offset(c);
                if mu < best_up_mad {
                    best_up_mad = mu;
                }
            }
        }

        // If user scrolled upward relative to the last stitched frame, ignore without duplicating.
        if best_up_mad < 15.0 && best_up_mad <= best_mad {
            return Ok(false);
        }

        // Also check if `next`'s scrollable region already exists in `self.image`
        // (e.g. user scrolled up multiple screens and then back down).
        let min_y = top;
        let max_y = self.image.height().saturating_sub(bottom + scroll_h);
        if max_y >= min_y {
            let eval_existing = |img_y: u32| -> f32 {
                let row_step = (scroll_h / 20).max(1);
                let mut sum = 0.0f32;
                let mut cnt = 0u32;
                let mut r = 0;
                while r < scroll_h {
                    sum += row_mad(&self.image, img_y + r, &next, top + r);
                    cnt += 1;
                    r += row_step;
                }
                if cnt == 0 { 255.0 } else { sum / cnt as f32 }
            };
            let mut best_existing_y = min_y;
            let mut best_existing_mad = f32::MAX;
            let mut y_cand = min_y;
            while y_cand <= max_y {
                let m = eval_existing(y_cand);
                if m < best_existing_mad {
                    best_existing_mad = m;
                    best_existing_y = y_cand;
                }
                y_cand += 4;
            }
            let lo = best_existing_y.saturating_sub(3).max(min_y);
            let hi = (best_existing_y + 3).min(max_y);
            for y_c in lo..=hi {
                let m = eval_existing(y_c);
                if m < best_existing_mad {
                    best_existing_mad = m;
                }
            }
            if best_existing_mad < 12.0 {
                return Ok(false);
            }
        }

        if best_offset == 0 || best_mad >= 16.0 {
            return Err(mismatch());
        }

        let offset = best_offset;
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
    #[test]
    fn tolerant_stitching_handles_subpixel_noise_without_provider_error() {
        let source = content();
        let first = viewport(&source, 0);
        let mut stitch = Stitcher::new(first, 500).unwrap();
        let mut noisy = viewport(&source, 60);
        // Simulate minor ClearType / hover pixel perturbation
        noisy.put_pixel(30, 20, image::Rgba([255, 0, 0, 255]));
        assert!(stitch.append_tolerant(noisy).unwrap());
        assert_eq!(stitch.frames, 2);
        assert_eq!(stitch.image.dimensions(), (96, 220));
    }
    #[test]
    fn tolerant_stitching_ignores_upward_and_already_captured_scroll() {
        let source = content();
        let mut stitch = Stitcher::new(viewport(&source, 0), 600).unwrap();
        assert!(stitch.append_tolerant(viewport(&source, 60)).unwrap());
        assert!(stitch.append_tolerant(viewport(&source, 120)).unwrap());
        assert_eq!(stitch.frames, 3);
        assert_eq!(stitch.image.dimensions(), (96, 280));

        // Scroll back up with minor subpixel noise -> must not duplicate
        let mut up_noisy = viewport(&source, 60);
        up_noisy.put_pixel(30, 20, image::Rgba([255, 0, 0, 255]));
        assert!(!stitch.append_tolerant(up_noisy).unwrap());
        assert_eq!(stitch.frames, 3);
        assert_eq!(stitch.image.dimensions(), (96, 280));

        // Scroll all the way back up to 0 with noise -> must not duplicate
        let mut top_noisy = viewport(&source, 0);
        top_noisy.put_pixel(30, 20, image::Rgba([255, 0, 0, 255]));
        assert!(!stitch.append_tolerant(top_noisy).unwrap());
        assert_eq!(stitch.frames, 3);
        assert_eq!(stitch.image.dimensions(), (96, 280));

        // Resume scrolling down past 120 -> continues cleanly
        assert!(stitch.append_tolerant(viewport(&source, 180)).unwrap());
        assert_eq!(stitch.frames, 4);
        assert_eq!(stitch.image.dimensions(), (96, 340));
    }
}

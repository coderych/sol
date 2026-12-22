use crate::error::{HostError, HostResult};
use image::RgbaImage;

pub(in crate::plugins) struct Format {
    pub bytes_per_pixel: usize,
    pub stride: usize,
    pub little_endian: bool,
    pub masks: [u32; 4],
}

#[cfg(target_os = "linux")]
pub(in crate::plugins) fn gstreamer(sample: &::gstreamer::Sample) -> HostResult<RgbaImage> {
    use gstreamer_video::{VideoFrameExt, VideoFrameRef, VideoInfo};
    let invalid = || HostError::new("PROVIDER_ERROR", "GStreamer 图像布局无效");
    let info = VideoInfo::from_caps(sample.caps().ok_or_else(invalid)?).map_err(|_| invalid())?;
    let frame =
        VideoFrameRef::from_buffer_ref_readable(sample.buffer().ok_or_else(invalid)?, &info)
            .map_err(|_| invalid())?;
    if frame.format() != gstreamer_video::VideoFormat::Rgba {
        return Err(invalid());
    }
    let data = frame.plane_data(0).map_err(|_| invalid())?;
    let stride = usize::try_from(frame.plane_stride()[0]).map_err(|_| invalid())?;
    rgba_rows(data, (frame.width(), frame.height()), stride)
}
#[cfg(any(target_os = "linux", test))]
fn rgba_rows(data: &[u8], (width, height): (u32, u32), stride: usize) -> HostResult<RgbaImage> {
    let invalid = || HostError::new("PROVIDER_ERROR", "GStreamer 图像布局无效");
    if width == 0 || height == 0 || u64::from(width) * u64::from(height) > 32 * 1024 * 1024 {
        return Err(invalid());
    }
    let row = width as usize * 4;
    if stride < row
        || data.len()
            < stride
                .checked_mul(height as usize - 1)
                .and_then(|bytes| bytes.checked_add(row))
                .ok_or_else(invalid)?
    {
        return Err(invalid());
    }
    let mut image = RgbaImage::new(width, height);
    for (index, output) in image.as_mut().chunks_exact_mut(row).enumerate() {
        output.copy_from_slice(&data[index * stride..index * stride + row]);
    }
    Ok(image)
}
// BGRA 与 RGBA 互换。返回不透明前缀的像素数，透明像素和行尾由调用方处理。
pub(in crate::plugins) fn swap_opaque(row: &[u8], output: &mut [u8]) -> usize {
    let mut start = 0;
    const ALPHA: u128 = 0xff000000_ff000000_ff000000_ff000000;
    fn swap_rb(pixels: u128) -> [u8; 16] {
        let swap = (pixels ^ (pixels >> 16)) & (ALPHA >> 24);
        (pixels ^ swap ^ (swap << 16)).to_le_bytes()
    }
    let (src, _) = row.as_chunks::<16>();
    let (dst, _) = output.as_chunks_mut::<16>();
    let (blocks, _) = src.as_chunks::<4>();
    let (outputs, _) = dst.as_chunks_mut::<4>();
    for (input, out) in blocks.iter().zip(outputs) {
        let a = u128::from_le_bytes(input[0]);
        let b = u128::from_le_bytes(input[1]);
        let c = u128::from_le_bytes(input[2]);
        let d = u128::from_le_bytes(input[3]);
        if a & b & c & d & ALPHA != ALPHA {
            break;
        }
        out[0] = swap_rb(a);
        out[1] = swap_rb(b);
        out[2] = swap_rb(c);
        out[3] = swap_rb(d);
        start += 16;
    }
    start
}

pub(in crate::plugins) fn decode(
    bytes: &[u8],
    size: (u32, u32),
    format: Format,
) -> HostResult<RgbaImage> {
    let invalid = || HostError::new("PROVIDER_ERROR", "屏幕像素布局无效");
    let (width, height) = size;
    if width == 0
        || height == 0
        || u64::from(width) * u64::from(height) > 32 * 1024 * 1024
        || !(2..=4).contains(&format.bytes_per_pixel)
        || format.stride < width as usize * format.bytes_per_pixel
        || bytes.len()
            < format
                .stride
                .checked_mul(height as usize)
                .ok_or_else(invalid)?
    {
        return Err(invalid());
    }
    let mut used = 0;
    for (index, mask) in format.masks.iter().copied().enumerate() {
        if index < 3 && mask == 0 {
            return Err(invalid());
        }
        if mask != 0 {
            let field = mask >> mask.trailing_zeros();
            if field & field.wrapping_add(1) != 0 || field > 65535 || used & mask != 0 {
                return Err(invalid());
            }
            used |= mask;
        }
    }
    if u64::from(used) >= 1u64 << (format.bytes_per_pixel * 8) {
        return Err(invalid());
    }
    let mut image = RgbaImage::new(width, height);
    let bgra = format.bytes_per_pixel == 4
        && format.little_endian
        && format.masks == [0xff0000, 0xff00, 0xff, 0xff000000];
    for y in 0..height as usize {
        let row = &bytes[y * format.stride..];
        let start = if bgra {
            let len = width as usize * 4;
            swap_opaque(&row[..len], &mut image.as_mut()[y * len..(y + 1) * len])
        } else {
            0
        };
        for x in start..width as usize {
            let mut word = [0; 4];
            let pixel = &row[x * format.bytes_per_pixel..(x + 1) * format.bytes_per_pixel];
            let value = if format.little_endian {
                word[..format.bytes_per_pixel].copy_from_slice(pixel);
                u32::from_le_bytes(word)
            } else {
                word[4 - format.bytes_per_pixel..].copy_from_slice(pixel);
                u32::from_be_bytes(word)
            };
            let mut rgba = [0; 4];
            for (channel, mask) in rgba.iter_mut().zip(format.masks) {
                *channel = if mask == 0 {
                    255
                } else {
                    let shift = mask.trailing_zeros();
                    let max = u64::from(mask >> shift);
                    ((u64::from((value & mask) >> shift) * 255 + max / 2) / max) as u8
                };
            }
            // Composited ARGB windows use premultiplied channels.
            if format.masks[3] != 0 {
                let alpha = u32::from(rgba[3]);
                for channel in &mut rgba[..3] {
                    *channel = (u32::from(*channel) * 255)
                        .checked_div(alpha)
                        .unwrap_or(0)
                        .min(255) as u8;
                }
            }
            image.put_pixel(x as u32, y as u32, image::Rgba(rgba));
        }
    }
    Ok(image)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "手动测量 Retina 整屏转换耗时"]
    fn retina_frame_latency() {
        let bytes = [17, 33, 99, 255].repeat(2880 * 1800);
        let start = std::time::Instant::now();
        let frame = decode(
            &bytes,
            (2880, 1800),
            Format {
                bytes_per_pixel: 4,
                stride: 2880 * 4,
                little_endian: true,
                masks: [0xff0000, 0xff00, 0xff, 0xff000000],
            },
        )
        .unwrap();
        let elapsed = start.elapsed();
        eprintln!("2880×1800 BGRA → RGBA: {elapsed:?}");
        assert_eq!(frame.get_pixel(2879, 1799).0, [99, 33, 17, 255]);
        assert!(elapsed < std::time::Duration::from_millis(100));
    }

    #[test]
    fn bgra_blocks_preserve_padding_tails_and_mixed_alpha() {
        let mut bytes = [17, 33, 99, 255].repeat(36 * 2);
        bytes[33 * 4..36 * 4].fill(0);
        bytes[53 * 4..54 * 4].copy_from_slice(&[32, 64, 128, 128]);
        let image = decode(
            &bytes,
            (33, 2),
            Format {
                bytes_per_pixel: 4,
                stride: 36 * 4,
                little_endian: true,
                masks: [0xff0000, 0xff00, 0xff, 0xff000000],
            },
        )
        .unwrap();
        for (x, y, pixel) in image.enumerate_pixels() {
            let expected = if (x, y) == (17, 1) {
                [255, 127, 63, 128]
            } else {
                [99, 33, 17, 255]
            };
            assert_eq!(pixel.0, expected);
        }
    }

    #[test]
    fn rgba_padding_preserves_straight_alpha_and_allows_unpadded_last_row() {
        let image = rgba_rows(
            &[
                255, 20, 10, 128, 9, 8, 7, 0, 99, 99, 1, 2, 3, 255, 4, 5, 6, 64,
            ],
            (2, 2),
            10,
        )
        .unwrap();
        assert_eq!(
            image.as_raw(),
            &[255, 20, 10, 128, 9, 8, 7, 0, 1, 2, 3, 255, 4, 5, 6, 64]
        );
    }
    #[test]
    fn rgba_rejects_truncation_bad_stride_and_invalid_dimensions() {
        for (data, size, stride) in [
            (&[0u8; 7][..], (2, 1), 8),
            (&[0; 16][..], (2, 2), 7),
            (&[0; 17][..], (2, 2), 10),
            (&[][..], (0, 1), 0),
            (&[][..], (1, 0), 4),
            (&[][..], (8192, 8192), 32768),
            (&[][..], (1, 2), usize::MAX),
        ] {
            assert_eq!(
                rgba_rows(data, size, stride).unwrap_err().code,
                "PROVIDER_ERROR"
            );
        }
    }
    #[test]
    fn row_padding_and_both_byte_orders_preserve_pixels() {
        let little = decode(
            &[0, 0, 255, 0, 255, 0, 7, 7, 255, 0, 0, 255, 255, 255, 7, 7],
            (2, 2),
            Format {
                bytes_per_pixel: 3,
                stride: 8,
                little_endian: true,
                masks: [0xff0000, 0xff00, 0xff, 0],
            },
        )
        .unwrap();
        let big = decode(
            &[255, 0, 0, 0, 255, 0, 7, 7, 0, 0, 255, 255, 255, 255, 7, 7],
            (2, 2),
            Format {
                bytes_per_pixel: 3,
                stride: 8,
                little_endian: false,
                masks: [0xff0000, 0xff00, 0xff, 0],
            },
        )
        .unwrap();
        assert_eq!(little, big);
        assert_eq!(little.get_pixel(0, 1).0, [0, 0, 255, 255]);
    }
    #[test]
    fn rgb565_and_composited_alpha_are_converted_to_straight_rgba() {
        let rgb = decode(
            &[0, 0xf8],
            (1, 1),
            Format {
                bytes_per_pixel: 2,
                stride: 2,
                little_endian: true,
                masks: [0xf800, 0x7e0, 0x1f, 0],
            },
        )
        .unwrap();
        assert_eq!(rgb.get_pixel(0, 0).0, [255, 0, 0, 255]);
        let argb = decode(
            &[0, 0, 128, 128, 50, 40, 30, 0],
            (2, 1),
            Format {
                bytes_per_pixel: 4,
                stride: 8,
                little_endian: true,
                masks: [0xff0000, 0xff00, 0xff, 0xff000000],
            },
        )
        .unwrap();
        assert_eq!(argb.get_pixel(0, 0).0, [255, 0, 0, 128]);
        assert_eq!(argb.get_pixel(1, 0).0, [0, 0, 0, 0]);
    }
    #[test]
    fn truncated_rows_and_overlapping_masks_are_rejected() {
        assert!(
            decode(
                &[0; 7],
                (2, 1),
                Format {
                    bytes_per_pixel: 4,
                    stride: 8,
                    little_endian: true,
                    masks: [0xff0000, 0xff00, 0xff, 0]
                }
            )
            .is_err()
        );
        assert!(
            decode(
                &[0; 4],
                (1, 1),
                Format {
                    bytes_per_pixel: 4,
                    stride: 4,
                    little_endian: true,
                    masks: [0xff, 0xff, 0xff00, 0]
                }
            )
            .is_err()
        );
    }
}

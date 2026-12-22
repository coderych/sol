use super::{Writer, invalid, io, key};
use crate::error::{HostError, HostResult};
use objc2::{AllocAnyThread, rc::Retained, runtime::AnyObject};
use objc2_av_foundation::{AVAssetWriterInput, AVMediaTypeAudio};
use objc2_avf_audio::*;
use objc2_core_audio_types::*;
use objc2_core_foundation::CFRetained;
use objc2_core_media::*;
use objc2_foundation::{NSDictionary, NSNumber, NSString};
use std::{mem::size_of_val, ptr::NonNull};

pub(in crate::plugins::record) fn settings(
    decoded: bool,
) -> HostResult<Retained<NSDictionary<NSString, AnyObject>>> {
    let format = NSNumber::new_u32(if decoded {
        kAudioFormatLinearPCM
    } else {
        kAudioFormatMPEG4AAC
    });
    let rate = NSNumber::new_u32(48000);
    let channels = NSNumber::new_u32(2);
    let bitrate = NSNumber::new_u32(128000);
    let bits = NSNumber::new_u32(32);
    let yes = NSNumber::new_bool(true);
    let no = NSNumber::new_bool(false);
    let mut keys = vec![
        key(unsafe { AVFormatIDKey })?,
        key(unsafe { AVSampleRateKey })?,
        key(unsafe { AVNumberOfChannelsKey })?,
    ];
    let mut values: Vec<&AnyObject> = vec![&*format, &*rate, &*channels];
    if decoded {
        keys.extend([
            key(unsafe { AVLinearPCMBitDepthKey })?,
            key(unsafe { AVLinearPCMIsBigEndianKey })?,
            key(unsafe { AVLinearPCMIsFloatKey })?,
            key(unsafe { AVLinearPCMIsNonInterleaved })?,
        ]);
        values.extend([&*bits as &AnyObject, &*no, &*yes, &*no]);
    } else {
        keys.push(key(unsafe { AVEncoderBitRateKey })?);
        values.push(&*bitrate);
    }
    Ok(NSDictionary::from_slices(&keys, &values))
}
fn format() -> HostResult<CFRetained<CMFormatDescription>> {
    let mut description = AudioStreamBasicDescription {
        mSampleRate: 48000.,
        mFormatID: kAudioFormatLinearPCM,
        mFormatFlags: kAudioFormatFlagIsFloat | kAudioFormatFlagIsPacked,
        mBytesPerPacket: 8,
        mFramesPerPacket: 1,
        mBytesPerFrame: 8,
        mChannelsPerFrame: 2,
        mBitsPerChannel: 32,
        mReserved: 0,
    };
    let mut output = std::ptr::null();
    if unsafe {
        CMAudioFormatDescriptionCreate(
            None,
            NonNull::from(&mut description),
            0,
            std::ptr::null(),
            0,
            std::ptr::null(),
            None,
            NonNull::from(&mut output),
        )
    } != 0
    {
        return Err(io("create PCM format"));
    }
    Ok(unsafe {
        CFRetained::from_raw(NonNull::new(output.cast_mut()).ok_or_else(|| io("null PCM format"))?)
    })
}
fn sample(
    format: &CMFormatDescription,
    samples: &[f32],
    frames: u64,
) -> HostResult<CFRetained<CMSampleBuffer>> {
    if samples.is_empty()
        || !samples.len().is_multiple_of(2)
        || samples.len() > 96000
        || samples.iter().any(|value| !value.is_finite())
    {
        return Err(invalid());
    }
    let mut block = std::ptr::null_mut();
    let length = size_of_val(samples);
    if unsafe {
        CMBlockBuffer::create_with_memory_block(
            None,
            std::ptr::null_mut(),
            length,
            None,
            std::ptr::null(),
            0,
            length,
            kCMBlockBufferAssureMemoryNowFlag,
            NonNull::from(&mut block),
        )
    } != 0
    {
        return Err(io("allocate PCM buffer"));
    }
    let block =
        unsafe { CFRetained::from_raw(NonNull::new(block).ok_or_else(|| io("null PCM buffer"))?) };
    let bytes = NonNull::new(samples.as_ptr().cast_mut())
        .ok_or_else(invalid)?
        .cast();
    if unsafe { CMBlockBuffer::replace_data_bytes(bytes, &block, 0, length) } != 0 {
        return Err(io("copy PCM samples"));
    }
    let timing = CMSampleTimingInfo {
        duration: unsafe { CMTime::new(1, 48000) },
        presentationTimeStamp: unsafe {
            CMTime::new(i64::try_from(frames).map_err(|_| invalid())?, 48000)
        },
        decodeTimeStamp: unsafe { kCMTimeInvalid },
    };
    let bytes_per_frame = 8usize;
    let mut output = std::ptr::null_mut();
    if unsafe {
        CMSampleBuffer::create_ready(
            None,
            Some(&block),
            Some(format),
            (samples.len() / 2) as isize,
            1,
            &timing,
            1,
            &bytes_per_frame,
            NonNull::from(&mut output),
        )
    } != 0
    {
        return Err(io("create PCM sample"));
    }
    Ok(unsafe { CFRetained::from_raw(NonNull::new(output).ok_or_else(|| io("null PCM sample"))?) })
}
pub(super) struct Audio {
    pub input: Retained<AVAssetWriterInput>,
    format: CFRetained<CMFormatDescription>,
    pub frames: u64,
}
impl Audio {
    pub fn new(writer: &Writer) -> HostResult<Self> {
        let settings = settings(false)?;
        let media = key(unsafe { AVMediaTypeAudio })?;
        if !unsafe {
            writer
                .0
                .canApplyOutputSettings_forMediaType(Some(&settings), media)
        } {
            return Err(HostError::new(
                "UNSUPPORTED_FEATURE",
                "系统不支持 48 kHz 双声道 AAC 编码",
            ));
        }
        let format = format()?;
        let input = unsafe {
            AVAssetWriterInput::initWithMediaType_outputSettings_sourceFormatHint(
                AVAssetWriterInput::alloc(),
                media,
                Some(&settings),
                Some(&format),
            )
        };
        unsafe {
            input.setExpectsMediaDataInRealTime(true);
        }
        Ok(Self {
            input,
            format,
            frames: 0,
        })
    }
    pub fn append(&mut self, writer: &Writer, samples: &[f32], timestamp: u64) -> HostResult<()> {
        if u128::from(timestamp) != u128::from(self.frames) * 10_000_000 / 48000 {
            return Err(invalid());
        }
        let next = self
            .frames
            .checked_add((samples.len() / 2) as u64)
            .ok_or_else(invalid)?;
        let sample = sample(&self.format, samples, self.frames)?;
        writer.ready(&self.input, &|| Ok(()))?;
        if !unsafe { self.input.appendSampleBuffer(&sample) } {
            return Err(io("append AAC input"));
        }
        self.frames = next;
        Ok(())
    }
}
pub(in crate::plugins::record) fn description(
    sample: &CMSampleBuffer,
) -> HostResult<AudioStreamBasicDescription> {
    let format =
        unsafe { sample.format_description() }.ok_or_else(|| io("missing audio format"))?;
    unsafe { CMAudioFormatDescriptionGetStreamBasicDescription(&format).as_ref() }
        .copied()
        .ok_or_else(|| io("invalid audio format"))
}
pub(in crate::plugins::record) fn decode(sample: &CMSampleBuffer) -> HostResult<Vec<f32>> {
    let description = description(sample)?;
    let flags = kAudioFormatFlagIsFloat | kAudioFormatFlagIsPacked;
    if description.mFormatID != kAudioFormatLinearPCM
        || description.mSampleRate != 48000.
        || description.mChannelsPerFrame != 2
        || description.mBitsPerChannel != 32
        || description.mBytesPerFrame
            != if description.mFormatFlags & kAudioFormatFlagIsNonInterleaved != 0 {
                4
            } else {
                8
            }
        || description.mFramesPerPacket != 1
        || description.mFormatFlags & flags != flags
        || description.mFormatFlags & kAudioFormatFlagIsBigEndian != 0
    {
        return Err(io("decoded audio format"));
    }
    let frames = usize::try_from(unsafe { sample.num_samples() }).map_err(io)?;
    if frames == 0 || frames > 48000 {
        return Err(io("decoded audio buffer limit"));
    }
    #[repr(C)]
    struct Buffers {
        count: u32,
        buffers: [AudioBuffer; 2],
    }
    let mut list = std::mem::MaybeUninit::<Buffers>::zeroed();
    let mut block = std::ptr::null_mut();
    let planar = description.mFormatFlags & kAudioFormatFlagIsNonInterleaved != 0;
    let list_size = if planar {
        size_of::<Buffers>()
    } else {
        size_of::<AudioBufferList>()
    };
    if unsafe {
        sample.audio_buffer_list_with_retained_block_buffer(
            std::ptr::null_mut(),
            list.as_mut_ptr().cast(),
            list_size,
            None,
            None,
            0,
            &mut block,
        )
    } != 0
    {
        return Err(io("decoded audio buffer list"));
    }
    let _block = unsafe {
        CFRetained::from_raw(NonNull::new(block).ok_or_else(|| io("decoded audio buffer missing"))?)
    };
    let list = unsafe { list.assume_init() };
    if list.count != if planar { 2 } else { 1 } {
        return Err(io("decoded audio plane count"));
    }
    let mut planes = Vec::new();
    for buffer in &list.buffers[..list.count as usize] {
        let channels = if planar { 1 } else { 2 };
        if buffer.mNumberChannels != channels
            || buffer.mDataByteSize as usize != frames * channels as usize * 4
            || buffer.mData.is_null()
        {
            return Err(io("decoded audio byte count"));
        }
        let bytes = unsafe {
            std::slice::from_raw_parts(buffer.mData.cast::<u8>(), buffer.mDataByteSize as usize)
        };
        planes.push(
            bytes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|bytes| f32::from_le_bytes(*bytes))
                .collect::<Vec<_>>(),
        );
    }
    let values = if planar {
        planes[0]
            .iter()
            .zip(&planes[1])
            .flat_map(|(left, right)| [*left, *right])
            .collect()
    } else {
        planes.pop().unwrap()
    };
    if values.iter().any(|value| !value.is_finite()) {
        return Err(io("decoded audio sample"));
    }
    Ok(values)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_pcm_buffers_own_their_data_and_preserve_exact_sample_time_and_stereo() {
        let format = format().unwrap();
        let mut data = vec![0.25, -0.25, 0.5, -0.5];
        let buffer = sample(&format, &data, 48001).unwrap();
        data.fill(0.);
        assert_eq!(decode(&buffer).unwrap(), [0.25, -0.25, 0.5, -0.5]);
        let timestamp = unsafe { buffer.presentation_time_stamp() };
        let value = timestamp.value;
        assert_eq!(value, 48001);
        assert_eq!(timestamp.timescale, 48000);
        assert!(sample(&format, &[], 0).is_err());
        assert!(sample(&format, &[f32::NAN, 0.], 0).is_err());
        assert!(sample(&format, &[0.], 0).is_err());
    }
    #[test]
    fn native_planar_pcm_is_interleaved_into_owned_stereo_samples() {
        let original = format().unwrap();
        let mut description =
            unsafe { CMAudioFormatDescriptionGetStreamBasicDescription(&original).as_ref() }
                .copied()
                .unwrap();
        description.mFormatFlags |= kAudioFormatFlagIsNonInterleaved;
        description.mBytesPerFrame = 4;
        description.mBytesPerPacket = 4;
        let mut pointer = std::ptr::null();
        assert_eq!(
            unsafe {
                CMAudioFormatDescriptionCreate(
                    None,
                    NonNull::from(&mut description),
                    0,
                    std::ptr::null(),
                    0,
                    std::ptr::null(),
                    None,
                    NonNull::from(&mut pointer),
                )
            },
            0
        );
        let format = unsafe { CFRetained::from_raw(NonNull::new(pointer.cast_mut()).unwrap()) };
        let timing = CMSampleTimingInfo {
            duration: unsafe { CMTime::new(1, 48000) },
            presentationTimeStamp: unsafe { CMTime::new(0, 48000) },
            decodeTimeStamp: unsafe { kCMTimeInvalid },
        };
        let mut pointer = std::ptr::null_mut();
        assert_eq!(
            unsafe {
                CMSampleBuffer::create(
                    None,
                    None,
                    false,
                    None,
                    std::ptr::null_mut(),
                    Some(&format),
                    2,
                    1,
                    &timing,
                    0,
                    std::ptr::null(),
                    NonNull::from(&mut pointer),
                )
            },
            0
        );
        let sample = unsafe { CFRetained::from_raw(NonNull::new(pointer).unwrap()) };
        #[repr(C)]
        struct Buffers {
            count: u32,
            buffers: [AudioBuffer; 2],
        }
        let mut left = [0.25f32, 0.5];
        let mut right = [-0.25f32, -0.5];
        let mut buffers = Buffers {
            count: 2,
            buffers: [
                AudioBuffer {
                    mNumberChannels: 1,
                    mDataByteSize: 8,
                    mData: left.as_mut_ptr().cast(),
                },
                AudioBuffer {
                    mNumberChannels: 1,
                    mDataByteSize: 8,
                    mData: right.as_mut_ptr().cast(),
                },
            ],
        };
        assert_eq!(
            unsafe {
                sample.set_data_buffer_from_audio_buffer_list(
                    None,
                    None,
                    0,
                    NonNull::from(&mut buffers).cast(),
                )
            },
            0
        );
        assert_eq!(unsafe { sample.set_data_ready() }, 0);
        left.fill(0.);
        right.fill(0.);
        assert_eq!(decode(&sample).unwrap(), [0.25, -0.25, 0.5, -0.5]);
    }
}

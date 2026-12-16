use crate::error::{HostError, HostResult};
use std::ptr;
use windows::{
    Win32::{
        Media::Audio::*,
        System::Com::{
            CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
        },
    },
    core::{Interface, PCWSTR},
};

pub use super::mix::{Packet, Track as Kind};
fn error(value: windows::core::Error) -> HostError {
    match value.code().0 as u32 {
        0x80070005 => HostError::new("OS_PERMISSION_DENIED", "Windows 拒绝录制所选音源"),
        0x88890004 | 0x80070490 => HostError::new("TARGET_UNAVAILABLE", "所选音源已断开或不存在"),
        0x88890008 => HostError::new("UNSUPPORTED_FEATURE", "所选音源不支持 48 kHz 双声道录制"),
        _ => HostError::new("IO_ERROR", "Windows 音源采集失败"),
    }
}
struct Apartment(bool);
impl Apartment {
    fn new() -> HostResult<Self> {
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if hr.is_ok() {
            Ok(Self(true))
        } else if hr == windows::Win32::Foundation::RPC_E_CHANGED_MODE {
            Ok(Self(false))
        } else {
            Err(error(windows::core::Error::from(hr)))
        }
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}
fn format() -> WAVEFORMATEX {
    WAVEFORMATEX {
        wFormatTag: 3,
        nChannels: 2,
        nSamplesPerSec: 48000,
        nAvgBytesPerSec: 384000,
        nBlockAlign: 8,
        wBitsPerSample: 32,
        cbSize: 0,
    }
}
fn endpoint(kind: Kind, id: Option<&str>) -> HostResult<IMMDevice> {
    let enumerator: IMMDeviceEnumerator =
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }.map_err(error)?;
    let flow = match kind {
        Kind::System => eRender,
        Kind::Microphone => eCapture,
    };
    let device = if let Some(id) = id {
        if id.is_empty() || id.len() > 1024 || id.contains('\0') {
            return Err(HostError::new("INVALID_ARGUMENT", "音源设备 ID 无效"));
        }
        let name: Vec<u16> = id.encode_utf16().chain(Some(0)).collect();
        unsafe { enumerator.GetDevice(PCWSTR(name.as_ptr())) }.map_err(error)?
    } else {
        unsafe { enumerator.GetDefaultAudioEndpoint(flow, eMultimedia) }.map_err(error)?
    };
    let actual: IMMEndpoint = device.cast().map_err(error)?;
    if unsafe { device.GetState() }.map_err(error)? != DEVICE_STATE_ACTIVE
        || unsafe { actual.GetDataFlow() }.map_err(error)? != flow
    {
        return Err(HostError::new(
            "TARGET_UNAVAILABLE",
            "音源类型不匹配或已不可用",
        ));
    }
    Ok(device)
}
pub struct Capture {
    capture: IAudioCaptureClient,
    client: IAudioClient,
    device: IMMDevice,
    _apartment: Apartment,
}
impl Capture {
    pub fn new(kind: Kind, id: Option<&str>) -> HostResult<Self> {
        let apartment = Apartment::new()?;
        let device = endpoint(kind, id)?;
        let client: IAudioClient = unsafe { device.Activate(CLSCTX_ALL, None) }.map_err(error)?;
        let flags = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
            | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY
            | if matches!(kind, Kind::System) {
                AUDCLNT_STREAMFLAGS_LOOPBACK
            } else {
                0
            };
        unsafe {
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                flags,
                1_000_000,
                0,
                &format(),
                None,
            )
        }
        .map_err(error)?;
        let capture = unsafe { client.GetService() }.map_err(error)?;
        unsafe { client.Start() }.map_err(error)?;
        Ok(Self {
            capture,
            client,
            device,
            _apartment: apartment,
        })
    }
    pub fn read(&self) -> HostResult<Vec<Packet>> {
        if unsafe { self.device.GetState() }.map_err(error)? != DEVICE_STATE_ACTIVE {
            return Err(HostError::new("TARGET_UNAVAILABLE", "音源已断开"));
        }
        let mut output = Vec::new();
        let mut total = 0u32;
        while unsafe { self.capture.GetNextPacketSize() }.map_err(error)? != 0 {
            let mut data = ptr::null_mut();
            let mut frames = 0;
            let mut flags = 0;
            let mut timestamp = 0;
            unsafe {
                self.capture.GetBuffer(
                    &mut data,
                    &mut frames,
                    &mut flags,
                    None,
                    Some(&mut timestamp),
                )
            }
            .map_err(error)?;
            let result = (|| {
                if flags & AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR.0 as u32 != 0 || timestamp == 0 {
                    return Err(HostError::new(
                        "PROVIDER_ERROR",
                        "音源时间戳不可用，无法保持音画同步",
                    ));
                }
                if frames > 48000 || total.saturating_add(frames) > 48000 {
                    return Err(HostError::new("QUOTA_EXCEEDED", "音频采集积压超过一秒"));
                }
                let samples = if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 {
                    vec![0.; frames as usize * 2]
                } else {
                    if data.is_null() {
                        return Err(HostError::new("IO_ERROR", "音源返回了空样本"));
                    }
                    // WASAPI 按请求的 float32/48kHz/stereo 输出；非对齐指针用字节读取。
                    let bytes = unsafe { std::slice::from_raw_parts(data, frames as usize * 8) };
                    let samples: Vec<f32> = bytes
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .map(|bytes| f32::from_le_bytes(*bytes))
                        .collect();
                    if samples.iter().any(|value| !value.is_finite()) {
                        return Err(HostError::new("PROVIDER_ERROR", "音源返回了无效样本"));
                    }
                    samples
                };
                Ok(Packet {
                    timestamp,
                    samples,
                    discontinuity: flags & AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY.0 as u32 != 0,
                })
            })();
            let released = unsafe { self.capture.ReleaseBuffer(frames) }.map_err(error);
            let packet = result?;
            released?;
            total += frames;
            output.push(packet);
        }
        Ok(output)
    }
}
impl Drop for Capture {
    fn drop(&mut self) {
        let _ = unsafe { self.client.Stop() };
    }
}

pub(crate) fn probe(kind: Kind) -> HostResult<()> {
    let _apartment = Apartment::new()?;
    let capture = Capture::new(kind, None)?;
    // 无声播放保证空闲播放端点也产生真实 loopback 包，不播放测试音。
    let render = if matches!(kind, Kind::System) {
        let device = endpoint(kind, None)?;
        let client: IAudioClient = unsafe { device.Activate(CLSCTX_ALL, None) }.map_err(error)?;
        unsafe {
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
                2_000_000,
                0,
                &format(),
                None,
            )
        }
        .map_err(error)?;
        let stream: IAudioRenderClient = unsafe { client.GetService() }.map_err(error)?;
        let frames = unsafe { client.GetBufferSize() }.map_err(error)?;
        unsafe { stream.GetBuffer(frames) }.map_err(error)?;
        unsafe { stream.ReleaseBuffer(frames, AUDCLNT_BUFFERFLAGS_SILENT.0 as u32) }
            .map_err(error)?;
        unsafe { client.Start() }.map_err(error)?;
        Some(client)
    } else {
        None
    };
    let result = (|| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(500);
        while std::time::Instant::now() < deadline {
            if capture
                .read()?
                .iter()
                .any(|packet| !packet.samples.is_empty())
            {
                return Ok(());
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        Err(HostError::new("TIMEOUT", "音源未返回有效采集样本"))
    })();
    if let Some(client) = render {
        let _ = unsafe { client.Stop() };
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_loopback_collects_real_render_samples_with_qpc_timestamps() {
        let _apartment = Apartment::new().unwrap();
        let device = endpoint(Kind::System, None).unwrap();
        let client: IAudioClient = unsafe { device.Activate(CLSCTX_ALL, None) }.unwrap();
        unsafe {
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
                2_000_000,
                0,
                &format(),
                None,
            )
        }
        .unwrap();
        let render: IAudioRenderClient = unsafe { client.GetService() }.unwrap();
        let frames = unsafe { client.GetBufferSize() }.unwrap();
        let data = unsafe { render.GetBuffer(frames) }.unwrap();
        let samples =
            unsafe { std::slice::from_raw_parts_mut(data.cast::<f32>(), frames as usize * 2) };
        for (index, channels) in samples.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let value = (index as f32 / 48000. * 440. * std::f32::consts::TAU).sin() * 0.05;
            *channels = [value, value];
        }
        unsafe { render.ReleaseBuffer(frames, 0) }.unwrap();
        let capture = Capture::new(Kind::System, None).unwrap();
        unsafe { client.Start() }.unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(1);
        let mut packets = Vec::new();
        while std::time::Instant::now() < deadline {
            packets.extend(capture.read().unwrap());
            if packets
                .iter()
                .any(|packet| packet.samples.iter().any(|value| value.abs() > 0.001))
            {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        unsafe { client.Stop() }.unwrap();
        assert!(
            packets
                .iter()
                .all(|packet| packet.timestamp > 0 && packet.samples.len().is_multiple_of(2))
        );
        assert!(
            packets
                .iter()
                .flat_map(|packet| &packet.samples)
                .any(|value| value.abs() > 0.001),
            "系统音必须包含本机实际播放的样本"
        );
    }
    #[test]
    fn native_microphone_returns_packets_independently_of_system_capture() {
        let system = Capture::new(Kind::System, None).unwrap();
        let microphone = Capture::new(Kind::Microphone, None).unwrap();
        drop(system);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(1);
        let mut samples = 0;
        let mut previous = 0;
        while std::time::Instant::now() < deadline {
            for packet in microphone.read().unwrap() {
                assert!(packet.timestamp >= previous);
                previous = packet.timestamp;
                samples += packet.samples.len();
            }
            if samples >= 960 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(samples >= 960, "关闭系统音不能停止麦克风的真实采集流");
    }
}

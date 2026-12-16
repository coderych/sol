use super::Device;
use crate::error::{HostError, HostResult};
use windows::{
    Win32::{
        Devices::FunctionDiscovery::PKEY_Device_FriendlyName,
        Media::Audio::{
            DEVICE_STATE_ACTIVE, IMMDeviceEnumerator, MMDeviceEnumerator, eCapture, eRender,
        },
        System::Com::{
            CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
            CoUninitialize, STGM_READ,
            StructuredStorage::{PROPVARIANT, PropVariantClear, PropVariantToStringAlloc},
        },
    },
    core::PWSTR,
};

fn io(error: windows::core::Error) -> HostError {
    if error.code().0 == 0x80070005u32 as i32 {
        HostError::new("OS_PERMISSION_DENIED", "Windows 拒绝查询录制音源")
    } else {
        HostError::new("IO_ERROR", "Windows 音源查询失败")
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
            Err(io(windows::core::Error::from(hr)))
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
struct Property(PROPVARIANT);
impl Drop for Property {
    fn drop(&mut self) {
        let _ = unsafe { PropVariantClear(&mut self.0) };
    }
}
struct Text(PWSTR);
impl Text {
    fn value(&self) -> HostResult<String> {
        unsafe { self.0.to_string() }
            .map_err(|_| HostError::new("IO_ERROR", "系统音源名称或标识编码无效"))
    }
}
impl Drop for Text {
    fn drop(&mut self) {
        unsafe { CoTaskMemFree(Some(self.0.0.cast())) };
    }
}

pub(super) fn devices() -> HostResult<Vec<Device>> {
    let _apartment = Apartment::new()?;
    let enumerator: IMMDeviceEnumerator =
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }.map_err(io)?;
    let mut devices = Vec::new();
    for (flow, kind) in [(eRender, "system"), (eCapture, "microphone")] {
        let endpoints =
            unsafe { enumerator.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE) }.map_err(io)?;
        for index in 0..unsafe { endpoints.GetCount() }.map_err(io)? {
            let endpoint = unsafe { endpoints.Item(index) }.map_err(io)?;
            // 设备可能在枚举与读取之间拔出；不发布已失效的端点。
            if unsafe { endpoint.GetState() }.map_err(io)? != DEVICE_STATE_ACTIVE {
                continue;
            }
            let id = Text(unsafe { endpoint.GetId() }.map_err(io)?);
            let properties = unsafe { endpoint.OpenPropertyStore(STGM_READ) }.map_err(io)?;
            let name =
                Property(unsafe { properties.GetValue(&PKEY_Device_FriendlyName) }.map_err(io)?);
            let name = Text(unsafe { PropVariantToStringAlloc(&name.0) }.map_err(io)?);
            let device = Device {
                id: id.value()?,
                name: name.value()?,
                kind,
            };
            if unsafe { endpoint.GetState() }.map_err(io)? == DEVICE_STATE_ACTIVE {
                devices.push(device);
            }
        }
    }
    devices.sort_by(|left, right| left.kind.cmp(right.kind).then(left.id.cmp(&right.id)));
    Ok(devices)
}

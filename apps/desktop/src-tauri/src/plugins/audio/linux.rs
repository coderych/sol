use super::Device;
use crate::error::HostResult;
use crate::plugins::record::audio::{self, Kind};

pub(super) fn devices() -> HostResult<Vec<Device>> {
    let mut devices: Vec<_> = audio::devices()?
        .into_iter()
        .map(|device| Device {
            id: device.id,
            name: device.name,
            kind: match device.kind {
                Kind::System => "system",
                Kind::Microphone => "microphone",
            },
        })
        .collect();
    devices.sort_by(|left, right| left.kind.cmp(right.kind).then(left.id.cmp(&right.id)));
    Ok(devices)
}

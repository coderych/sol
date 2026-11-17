use super::Device;
use crate::error::HostResult;
use crate::plugins::record::audio::{SYSTEM_ID, microphones};
use crate::plugins::screen::at_least;

pub(super) fn devices() -> HostResult<Vec<Device>> {
    let mut devices = Vec::new();
    if at_least(13, 0) {
        devices.push(Device {
            id: SYSTEM_ID.into(),
            name: "系统输出（不含 Sol）".into(),
            kind: "system",
        });
    }
    devices.extend(microphones()?.into_iter().map(|(id, name)| Device {
        id,
        name,
        kind: "microphone",
    }));
    devices.sort_by(|left, right| left.kind.cmp(right.kind).then(left.id.cmp(&right.id)));
    Ok(devices)
}

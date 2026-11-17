use super::{SourceData, State};
use ext::{
    ext_data_control_device_v1::ExtDataControlDeviceV1 as ExtDevice,
    ext_data_control_manager_v1::ExtDataControlManagerV1 as ExtManager,
    ext_data_control_offer_v1::ExtDataControlOfferV1 as ExtOffer,
    ext_data_control_source_v1::ExtDataControlSourceV1 as ExtSource,
};
use std::os::fd::BorrowedFd;
use wayland_client::protocol::{wl_registry::WlRegistry, wl_seat::WlSeat};
use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle, delegate_noop, event_created_child,
};
use wayland_protocols::ext::data_control::v1::client as ext;
use wayland_protocols_wlr::data_control::v1::client as wlr;
use wlr::{
    zwlr_data_control_device_v1::ZwlrDataControlDeviceV1 as WlrDevice,
    zwlr_data_control_manager_v1::ZwlrDataControlManagerV1 as WlrManager,
    zwlr_data_control_offer_v1::ZwlrDataControlOfferV1 as WlrOffer,
    zwlr_data_control_source_v1::ZwlrDataControlSourceV1 as WlrSource,
};

pub(super) enum Manager {
    Ext(ExtManager),
    Wlr(WlrManager),
}
pub(super) enum Device {
    Ext(ExtDevice),
    Wlr(WlrDevice),
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) enum Offer {
    Ext(ExtOffer),
    Wlr(WlrOffer),
}
#[derive(Clone, PartialEq, Eq)]
pub(super) enum Source {
    Ext(ExtSource),
    Wlr(WlrSource),
}

impl Manager {
    pub(super) fn bind(
        registry: &WlRegistry,
        globals: &[(u32, String, u32)],
        qh: &QueueHandle<State>,
    ) -> Option<(Self, u32)> {
        if let Some((id, _, _)) = globals
            .iter()
            .find(|(_, name, _)| name == ExtManager::interface().name)
        {
            return Some((Self::Ext(registry.bind(*id, 1, qh, ())), *id));
        }
        globals
            .iter()
            .find(|(_, name, _)| name == WlrManager::interface().name)
            .map(|(id, _, version)| {
                (
                    Self::Wlr(registry.bind(*id, (*version).min(2), qh, ())),
                    *id,
                )
            })
    }
    pub(super) fn device(&self, seat: &WlSeat, qh: &QueueHandle<State>) -> Device {
        match self {
            Self::Ext(manager) => Device::Ext(manager.get_data_device(seat, qh, ())),
            Self::Wlr(manager) => Device::Wlr(manager.get_data_device(seat, qh, ())),
        }
    }
    pub(super) fn source(&self, qh: &QueueHandle<State>, data: SourceData) -> Source {
        match self {
            Self::Ext(manager) => Source::Ext(manager.create_data_source(qh, data)),
            Self::Wlr(manager) => Source::Wlr(manager.create_data_source(qh, data)),
        }
    }
}
impl Device {
    pub(super) fn set(&self, source: &Source) {
        match (self, source) {
            (Self::Ext(device), Source::Ext(source)) => device.set_selection(Some(source)),
            (Self::Wlr(device), Source::Wlr(source)) => device.set_selection(Some(source)),
            _ => unreachable!("source and device use the same manager"),
        }
    }
    pub(super) fn clear(&self) {
        match self {
            Self::Ext(device) => device.set_selection(None),
            Self::Wlr(device) => device.set_selection(None),
        }
    }
}
impl Source {
    pub(super) fn offer(&self, mime: String) {
        match self {
            Self::Ext(source) => source.offer(mime),
            Self::Wlr(source) => source.offer(mime),
        }
    }
    pub(super) fn destroy(&self) {
        match self {
            Self::Ext(source) => source.destroy(),
            Self::Wlr(source) => source.destroy(),
        }
    }
}
impl Offer {
    pub(super) fn receive(&self, mime: String, fd: BorrowedFd<'_>) {
        match self {
            Self::Ext(offer) => offer.receive(mime, fd),
            Self::Wlr(offer) => offer.receive(mime, fd),
        }
    }
    pub(super) fn destroy(&self) {
        match self {
            Self::Ext(offer) => offer.destroy(),
            Self::Wlr(offer) => offer.destroy(),
        }
    }
}
delegate_noop!(State: ignore WlSeat);
delegate_noop!(State: ignore ExtManager);
delegate_noop!(State: ignore WlrManager);

macro_rules! dispatch_device {
    ($device:ty, $offer:ty, $variant:ident, $opcode:path) => {
        impl Dispatch<$device, ()> for State {
            fn event(state: &mut Self, _: &$device, event: <$device as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
                type Event = <$device as Proxy>::Event;
                match event {
                    Event::DataOffer { id } => state.add_offer(Offer::$variant(id)),
                    Event::Selection { id } => state.select(id.map(Offer::$variant)),
                    Event::PrimarySelection { id: Some(id) } => {
                        let offer = Offer::$variant(id);
                        state.offers.remove(&offer);
                        offer.destroy();
                    }
                    Event::Finished => state.failure = Some(super::unavailable()),
                    _ => {}
                }
            }
            event_created_child!(State, $device, [$opcode => ($offer, ())]);
        }
    };
}
dispatch_device!(
    ExtDevice,
    ExtOffer,
    Ext,
    ext::ext_data_control_device_v1::EVT_DATA_OFFER_OPCODE
);
dispatch_device!(
    WlrDevice,
    WlrOffer,
    Wlr,
    wlr::zwlr_data_control_device_v1::EVT_DATA_OFFER_OPCODE
);

macro_rules! dispatch_offer {
    ($offer:ty, $variant:ident) => {
        impl Dispatch<$offer, ()> for State {
            fn event(
                state: &mut Self,
                offer: &$offer,
                event: <$offer as Proxy>::Event,
                _: &(),
                _: &Connection,
                _: &QueueHandle<Self>,
            ) {
                type Event = <$offer as Proxy>::Event;
                if let Event::Offer { mime_type } = event {
                    if let Some(mimes) = state.offers.get_mut(&Offer::$variant(offer.clone())) {
                        if mimes.len() >= 128 || mime_type.len() > 256 || mime_type.contains('\0') {
                            state.failure = Some(super::unavailable());
                        } else if !mimes.contains(&mime_type) {
                            mimes.push(mime_type);
                        }
                    }
                }
            }
        }
    };
}
dispatch_offer!(ExtOffer, Ext);
dispatch_offer!(WlrOffer, Wlr);

macro_rules! dispatch_source {
    ($source:ty, $variant:ident) => {
        impl Dispatch<$source, SourceData> for State {
            fn event(
                state: &mut Self,
                source: &$source,
                event: <$source as Proxy>::Event,
                data: &SourceData,
                _: &Connection,
                _: &QueueHandle<Self>,
            ) {
                type Event = <$source as Proxy>::Event;
                let source = Source::$variant(source.clone());
                match event {
                    Event::Send { mime_type, fd } => state.send(source, data, &mime_type, fd),
                    Event::Cancelled => {
                        state.sends.retain(|send| send.source != source);
                        if state.source.as_ref() == Some(&source) {
                            state.source = None;
                        }
                        source.destroy();
                    }
                    _ => {}
                }
            }
        }
    };
}
dispatch_source!(ExtSource, Ext);
dispatch_source!(WlrSource, Wlr);

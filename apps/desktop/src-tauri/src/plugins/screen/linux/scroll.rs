use super::{Desktop, Identity, Source, io, unavailable};
use crate::{
    error::{HostError, HostResult},
    plugins::screen::Rect,
};
use std::sync::Mutex;
use x11rb::{
    connection::Connection,
    protocol::{
        Event,
        xinput::{self, ConnectionExt as _},
        xproto::*,
    },
};

fn inside(rect: Rect, x: i32, y: i32) -> bool {
    x >= rect.x
        && y >= rect.y
        && i64::from(x) < i64::from(rect.x) + i64::from(rect.width)
        && i64::from(y) < i64::from(rect.y) + i64::from(rect.height)
}
fn top(desktop: &Desktop, x: i32, y: i32) -> HostResult<Source> {
    for window in desktop.clients()?.into_iter().rev() {
        if let Ok(source) = desktop.window(window)
            && inside(source.bounds, x, y)
        {
            return Ok(source);
        }
    }
    Err(unavailable())
}
pub(in crate::plugins) struct ScrollTarget {
    source: Source,
    rect: Rect,
}
impl ScrollTarget {
    pub(in crate::plugins::screen) fn new(source: &Source, rect: Rect) -> HostResult<Self> {
        source.verify()?;
        let desktop = Desktop::new()?;
        let target = top(
            &desktop,
            rect.x + (rect.width / 2) as i32,
            rect.y + (rect.height / 2) as i32,
        )?;
        if matches!(target.identity,Identity::Window { process,.. } if process==std::process::id())
            || (matches!(source.identity, Identity::Window { .. }) && !target.same(source))
        {
            return Err(unavailable());
        }
        rect.contained(target.bounds)?;
        Ok(Self {
            source: target,
            rect,
        })
    }
    pub fn scroll(&self) -> HostResult<()> {
        let desktop = Desktop::new()?;
        desktop.verify(&self.source)?;
        let x = self.rect.x + (self.rect.width / 2) as i32;
        let y = self.rect.y + (self.rect.height / 2) as i32;
        if !top(&desktop, x, y)?.same(&self.source) {
            return Err(unavailable());
        }
        let Identity::Window { window, .. } = self.source.identity else {
            return Err(unavailable());
        };
        // Deliver to the deepest child at the selected point without moving the
        // user's pointer or globally injecting a click into a different window.
        let mut child = window;
        let mut position = desktop
            .connection
            .translate_coordinates(
                desktop.root,
                child,
                i16::try_from(x).map_err(io)?,
                i16::try_from(y).map_err(io)?,
            )
            .map_err(io)?
            .reply()
            .map_err(io)?;
        for _ in 0..32 {
            if position.child == x11rb::NONE {
                break;
            }
            child = position.child;
            position = desktop
                .connection
                .translate_coordinates(
                    desktop.root,
                    child,
                    i16::try_from(x).map_err(io)?,
                    i16::try_from(y).map_err(io)?,
                )
                .map_err(io)?
                .reply()
                .map_err(io)?;
        }
        for response_type in [BUTTON_PRESS_EVENT, BUTTON_RELEASE_EVENT] {
            let event = ButtonPressEvent {
                response_type,
                detail: 5,
                sequence: 0,
                time: x11rb::CURRENT_TIME,
                root: desktop.root,
                event: child,
                child: x11rb::NONE,
                root_x: i16::try_from(x).map_err(io)?,
                root_y: i16::try_from(y).map_err(io)?,
                event_x: position.dst_x,
                event_y: position.dst_y,
                state: KeyButMask::default(),
                same_screen: true,
            };
            desktop
                .connection
                .send_event(
                    true,
                    child,
                    if response_type == BUTTON_PRESS_EVENT {
                        EventMask::BUTTON_PRESS
                    } else {
                        EventMask::BUTTON_RELEASE
                    },
                    event,
                )
                .map_err(io)?
                .check()
                .map_err(io)?;
        }
        desktop.connection.flush().map_err(io)?;
        desktop.verify(&self.source)
    }
}
struct Events {
    desktop: Desktop,
    source: Source,
    rect: Rect,
    dragging: bool,
    keys: Vec<(u8, u32)>,
}
pub(in crate::plugins) struct Wheel(Mutex<Events>);
impl Wheel {
    pub(in crate::plugins::screen) fn new(source: &Source, rect: Rect) -> HostResult<Self> {
        source.verify()?;
        let desktop = Desktop::new()?;
        desktop
            .connection
            .xinput_xi_query_version(2, 0)
            .map_err(io)?
            .reply()
            .map_err(io)?;
        let masks = xinput::XIEventMask::RAW_BUTTON_PRESS
            | xinput::XIEventMask::RAW_BUTTON_RELEASE
            | xinput::XIEventMask::RAW_MOTION
            | xinput::XIEventMask::RAW_KEY_PRESS;
        desktop
            .connection
            .xinput_xi_select_events(
                desktop.root,
                &[xinput::EventMask {
                    deviceid: 1,
                    mask: vec![masks],
                }],
            )
            .map_err(io)?
            .check()
            .map_err(io)?;
        desktop.connection.flush().map_err(io)?;
        let setup = desktop.connection.setup();
        let count = setup
            .max_keycode
            .checked_sub(setup.min_keycode)
            .and_then(|count| count.checked_add(1))
            .ok_or_else(unavailable)?;
        let mapping = desktop
            .connection
            .get_keyboard_mapping(setup.min_keycode, count)
            .map_err(io)?
            .reply()
            .map_err(io)?;
        if mapping.keysyms_per_keycode == 0 {
            return Err(unavailable());
        }
        let keys = mapping
            .keysyms
            .chunks(usize::from(mapping.keysyms_per_keycode))
            .enumerate()
            .filter_map(|(index, symbols)| {
                let symbol = *symbols.first()?;
                matches!(
                    symbol,
                    0xff1b | 0xff52 | 0xff54 | 0xff55 | 0xff56 | 0xff50 | 0xff57 | 0x20
                )
                .then_some((setup.min_keycode + index as u8, symbol))
            })
            .collect();
        Ok(Self(Mutex::new(Events {
            desktop,
            source: source.clone(),
            rect,
            dragging: false,
            keys,
        })))
    }
    pub fn pending(&self) -> HostResult<bool> {
        let mut events = self.0.lock().unwrap_or_else(|error| error.into_inner());
        events
            .desktop
            .connection
            .stream()
            .arm(std::time::Instant::now() + std::time::Duration::from_secs(3));
        events.desktop.verify(&events.source)?;
        let mut changed = false;
        for _ in 0..256 {
            let Some(event) = events.desktop.connection.poll_for_event().map_err(io)? else {
                break;
            };
            match event {
                Event::XinputRawButtonPress(event) | Event::XinputRawButtonRelease(event) => {
                    let pointer = events
                        .desktop
                        .connection
                        .query_pointer(events.desktop.root)
                        .map_err(io)?
                        .reply()
                        .map_err(io)?;
                    let relevant = if matches!(events.source.identity, Identity::Window { .. }) {
                        top(
                            &events.desktop,
                            i32::from(pointer.root_x),
                            i32::from(pointer.root_y),
                        )
                        .is_ok_and(|target| target.same(&events.source))
                    } else {
                        inside(
                            events.rect,
                            i32::from(pointer.root_x),
                            i32::from(pointer.root_y),
                        )
                    };
                    if event.event_type == xinput::RAW_BUTTON_PRESS_EVENT && event.detail == 1 {
                        events.dragging = relevant;
                    }
                    if relevant
                        && ((matches!(event.detail, 4 | 5)
                            && event.event_type == xinput::RAW_BUTTON_PRESS_EVENT)
                            || (event.detail == 1 && events.dragging))
                    {
                        changed = true;
                    }
                    if event.event_type == xinput::RAW_BUTTON_RELEASE_EVENT && event.detail == 1 {
                        events.dragging = false;
                    }
                }
                Event::XinputRawMotion(_) if events.dragging => {
                    changed = true;
                }
                Event::XinputRawKeyPress(event) => {
                    let active = events
                        .desktop
                        .property(
                            events.desktop.root,
                            "_NET_ACTIVE_WINDOW",
                            AtomEnum::WINDOW,
                            1,
                        )?
                        .value32()
                        .and_then(|mut values| values.next());
                    let relevant = active.and_then(|window|events.desktop.window(window).ok()).is_some_and(|active| {
                        if matches!(events.source.identity,Identity::Window {..}) {active.same(&events.source)} else {
                            i64::from(active.bounds.x)<i64::from(events.rect.x)+i64::from(events.rect.width)
                            && i64::from(active.bounds.y)<i64::from(events.rect.y)+i64::from(events.rect.height)
                            && i64::from(active.bounds.x)+i64::from(active.bounds.width)>i64::from(events.rect.x)
                            && i64::from(active.bounds.y)+i64::from(active.bounds.height)>i64::from(events.rect.y)
                            && !matches!(active.identity,Identity::Window {process,..} if process==std::process::id())
                        }
                    });
                    if relevant
                        && let Some((_, symbol)) = events
                            .keys
                            .iter()
                            .find(|(code, _)| u32::from(*code) == event.detail)
                    {
                        if *symbol == 0xff1b {
                            return Err(HostError::new("CANCELLED", "长图已取消"));
                        }
                        changed = true;
                    }
                }
                _ => {}
            }
        }
        Ok(changed)
    }
}

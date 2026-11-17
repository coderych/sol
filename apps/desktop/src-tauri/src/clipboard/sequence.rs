use crate::error::{HostError, HostResult};
use crate::platform::x11::{self, NativeConnection, error as io};
use std::{
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
use x11rb::{
    connection::Connection,
    protocol::{
        Event,
        xfixes::{self, ConnectionExt as _},
        xproto::{Atom, ConnectionExt as _},
    },
};

struct Observer {
    connection: NativeConnection,
    clipboard: Atom,
    sequence: u64,
}
impl Observer {
    fn new() -> HostResult<Self> {
        let display = std::env::var("DISPLAY").map_err(io)?;
        let (connection, screen) = x11::connect(&display)?;
        let root = connection.setup().roots[screen].root;
        let version = connection
            .xfixes_query_version(2, 0)
            .map_err(io)?
            .reply()
            .map_err(io)?;
        if version.major_version < 2 {
            return Err(HostError::new(
                "NOT_SUPPORTED",
                "X11 剪贴板监听需要 XFixes 2",
            ));
        }
        let clipboard = connection
            .intern_atom(false, b"CLIPBOARD")
            .map_err(io)?
            .reply()
            .map_err(io)?
            .atom;
        connection
            .xfixes_select_selection_input(
                root,
                clipboard,
                xfixes::SelectionEventMask::SET_SELECTION_OWNER
                    | xfixes::SelectionEventMask::SELECTION_CLIENT_CLOSE
                    | xfixes::SelectionEventMask::SELECTION_WINDOW_DESTROY,
            )
            .map_err(io)?
            .check()
            .map_err(io)?;
        Ok(Self {
            connection,
            clipboard,
            sequence: next_version(),
        })
    }
    fn current(&mut self) -> HostResult<u64> {
        self.connection
            .stream()
            .arm(Instant::now() + Duration::from_secs(3));
        // The reply orders queued selection events before the snapshot check;
        // querying the version itself must not create a new version.
        self.connection
            .get_selection_owner(self.clipboard)
            .map_err(io)?
            .reply()
            .map_err(io)?;
        while let Some(event) = self.connection.poll_for_event().map_err(io)? {
            if let Event::XfixesSelectionNotify(event) = event
                && event.selection == self.clipboard
            {
                self.sequence = next_version();
            }
        }
        Ok(self.sequence)
    }
}
static OBSERVER: Mutex<Option<Observer>> = Mutex::new(None);
static VERSION: AtomicU64 = AtomicU64::new(0);
pub(super) fn next_version() -> u64 {
    VERSION
        .fetch_add(1, Ordering::Relaxed)
        .wrapping_add(1)
        .max(1)
}
pub(crate) fn current() -> u64 {
    let mut observer = OBSERVER.lock().unwrap_or_else(|error| error.into_inner());
    if observer.is_none() {
        *observer = Observer::new().ok();
    }
    if let Some(current) = observer.as_mut()
        && let Ok(sequence) = current.current()
    {
        return sequence;
    }
    // Zero means unavailable, so a failed observer cannot approve a snapshot.
    *observer = None;
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use x11rb::protocol::xproto::{CreateWindowAux, WindowClass};
    #[test]
    #[ignore = "requires a dedicated Xvfb/Xephyr and SOL_M2_X11_TEST_DISPLAY=DISPLAY"]
    fn native_clipboard_versions_are_stable_between_real_selection_changes() {
        let display = std::env::var("DISPLAY").unwrap();
        assert_eq!(std::env::var("SOL_M2_X11_TEST_DISPLAY").unwrap(), display);
        let (connection, screen) = x11::connect(&display).unwrap();
        let root = connection.setup().roots[screen].root;
        let clipboard = connection
            .intern_atom(false, b"CLIPBOARD")
            .unwrap()
            .reply()
            .unwrap()
            .atom;
        assert_eq!(
            connection
                .get_selection_owner(clipboard)
                .unwrap()
                .reply()
                .unwrap()
                .owner,
            0,
            "the isolated server must have an empty clipboard"
        );
        let window = connection.generate_id().unwrap();
        connection
            .create_window(
                0,
                window,
                root,
                0,
                0,
                1,
                1,
                0,
                WindowClass::INPUT_ONLY,
                0,
                &CreateWindowAux::new(),
            )
            .unwrap()
            .check()
            .unwrap();
        let initial = current();
        assert_ne!(initial, 0);
        for _ in 0..10 {
            assert_eq!(current(), initial);
        }
        connection
            .set_selection_owner(window, clipboard, x11rb::CURRENT_TIME)
            .unwrap()
            .check()
            .unwrap();
        let first = current();
        assert!(first > initial);
        for _ in 0..10 {
            assert_eq!(current(), first);
        }
        connection
            .set_selection_owner(window, clipboard, x11rb::CURRENT_TIME)
            .unwrap()
            .check()
            .unwrap();
        let second = current();
        assert!(
            second > first,
            "the same owner can publish new clipboard contents"
        );
        connection
            .set_selection_owner(window, 1u32, x11rb::CURRENT_TIME)
            .unwrap()
            .check()
            .unwrap();
        assert_eq!(current(), second, "the primary selection is separate");
        connection.destroy_window(window).unwrap().check().unwrap();
        let destroyed = current();
        assert!(destroyed > second);
        *OBSERVER.lock().unwrap() = None;
        let reconnected = current();
        assert!(
            reconnected > destroyed,
            "reconnecting invalidates old snapshots"
        );
        assert_eq!(current(), reconnected);
    }
}

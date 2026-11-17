use crate::error::{HostError, HostResult};
use clipboard_rs::{Clipboard, ClipboardContent, ContentFormat, RustImageData, common::Result};
use std::{
    collections::HashMap,
    fs::File,
    io::{Read, Write},
    os::{
        fd::{AsFd, AsRawFd, FromRawFd, OwnedFd},
        unix::{ffi::OsStrExt, net::UnixStream},
    },
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use wayland_client::protocol::{
    wl_callback::WlCallback,
    wl_registry::{self, WlRegistry},
    wl_seat::WlSeat,
};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle};
#[path = "wayland/formats.rs"]
mod formats;
#[path = "wayland/protocol.rs"]
mod protocol;
use protocol::{Device, Manager, Offer, Source};
type SourceData = Arc<formats::Payloads>;
const TIMEOUT: Duration = Duration::from_secs(3);
static BACKEND: Mutex<Option<Backend>> = Mutex::new(None);

pub(crate) fn active() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some_and(|value| !value.is_empty())
        || std::env::var("XDG_SESSION_TYPE")
            .is_ok_and(|value| value.eq_ignore_ascii_case("wayland"))
}
fn unavailable() -> HostError {
    HostError::new(
        "NOT_SUPPORTED",
        "当前 Wayland 桌面未提供可用的 ext/wlr-data-control 后台剪贴板协议",
    )
}
fn io(_: impl std::fmt::Display) -> HostError {
    HostError::new("IO_ERROR", "Wayland 剪贴板连接或传输失败")
}
fn timeout() -> HostError {
    HostError::new("TIMEOUT", "Wayland 剪贴板未及时响应")
}
fn changed() -> HostError {
    HostError::new("TARGET_UNAVAILABLE", "剪贴板内容在读取期间已改变")
}

struct PendingSend {
    source: Source,
    file: File,
    bytes: Arc<Vec<u8>>,
    offset: usize,
    deadline: Instant,
}
#[derive(Default)]
struct State {
    globals: Vec<(u32, String, u32)>,
    watched_globals: Vec<u32>,
    offers: HashMap<Offer, Vec<String>>,
    selection: Option<(Offer, Vec<String>)>,
    sequence: u64,
    barrier: u64,
    source: Option<Source>,
    sends: Vec<PendingSend>,
    failure: Option<HostError>,
}
impl State {
    fn add_offer(&mut self, offer: Offer) {
        if self.offers.len() >= 64 {
            offer.destroy();
            self.failure = Some(unavailable());
        } else {
            self.offers.insert(offer, Vec::new());
        }
    }
    fn select(&mut self, offer: Option<Offer>) {
        if let Some((previous, _)) = self.selection.take() {
            previous.destroy();
        }
        self.selection = offer.map(|offer| {
            let mimes = self.offers.remove(&offer).unwrap_or_default();
            (offer, mimes)
        });
        // Every selection event changes the version, including two images with identical MIME types.
        self.sequence = super::sequence::next_version();
    }
    fn send(&mut self, source: Source, data: &SourceData, mime: &str, fd: OwnedFd) {
        if self.source.as_ref() != Some(&source) || self.sends.len() >= 8 {
            return;
        }
        let Some(bytes) = data.get(mime) else {
            return;
        };
        if nonblocking(&fd).is_err() {
            return;
        }
        self.sends.push(PendingSend {
            source,
            file: fd.into(),
            bytes: bytes.clone(),
            offset: 0,
            deadline: Instant::now() + TIMEOUT,
        });
    }
    fn serve(&mut self) {
        self.sends.retain_mut(|send| {
            if Instant::now() >= send.deadline {
                return false;
            }
            let end = (send.offset + 64 * 1024).min(send.bytes.len());
            match send.file.write(&send.bytes[send.offset..end]) {
                Ok(0) => false,
                Ok(written) => {
                    send.offset += written;
                    send.offset < send.bytes.len()
                }
                Err(error) => matches!(
                    error.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted
                ),
            }
        });
    }
}
impl Dispatch<WlRegistry, ()> for State {
    fn event(
        state: &mut Self,
        _: &WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_registry::Event::Global {
                name,
                interface,
                version,
            } => {
                if state.globals.len() >= 1024 {
                    state.failure = Some(unavailable());
                } else {
                    state.globals.push((name, interface, version));
                }
            }
            wl_registry::Event::GlobalRemove { name } => {
                state.globals.retain(|(id, _, _)| *id != name);
                if state.watched_globals.contains(&name) {
                    state.failure = Some(unavailable());
                }
            }
            _ => {}
        }
    }
}
impl Dispatch<WlCallback, u64> for State {
    fn event(
        state: &mut Self,
        _: &WlCallback,
        _: <WlCallback as Proxy>::Event,
        ticket: &u64,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        state.barrier = *ticket;
    }
}

struct Backend {
    connection: Connection,
    queue: EventQueue<State>,
    state: State,
    manager: Option<Manager>,
    device: Option<Device>,
}
impl Backend {
    fn new() -> HostResult<Self> {
        let deadline = Instant::now() + TIMEOUT;
        let connection = Connection::from_socket(connect(deadline)?).map_err(io)?;
        let queue = connection.new_event_queue();
        let registry = connection.display().get_registry(&queue.handle(), ());
        let mut backend = Self {
            connection,
            queue,
            state: State::default(),
            manager: None,
            device: None,
        };
        backend.sync(deadline)?;
        let (manager, manager_id) =
            Manager::bind(&registry, &backend.state.globals, &backend.queue.handle())
                .ok_or_else(unavailable)?;
        // Bind the first advertised seat deterministically; never combine selections from different seats.
        let (seat_id, _, version) = backend
            .state
            .globals
            .iter()
            .find(|(_, name, _)| name == WlSeat::interface().name)
            .ok_or_else(unavailable)?;
        let seat: WlSeat = registry.bind(*seat_id, (*version).min(2), &backend.queue.handle(), ());
        backend.state.watched_globals = vec![manager_id, *seat_id];
        backend.device = Some(manager.device(&seat, &backend.queue.handle()));
        backend.manager = Some(manager);
        backend.sync(deadline)?;
        if backend.state.sequence == 0 {
            backend.state.sequence = super::sequence::next_version();
        }
        Ok(backend)
    }
    fn pulse(&mut self, deadline: Instant, reader: Option<i32>) -> HostResult<()> {
        if Instant::now() >= deadline {
            return Err(timeout());
        }
        self.queue.dispatch_pending(&mut self.state).map_err(io)?;
        if let Some(error) = &self.state.failure {
            return Err(error.clone());
        }
        self.state.serve();
        let writable = match self.connection.flush() {
            Ok(()) => false,
            Err(error)
                if std::error::Error::source(&error)
                    .and_then(|cause| cause.downcast_ref::<std::io::Error>())
                    .is_some_and(|error| error.kind() == std::io::ErrorKind::WouldBlock) =>
            {
                true
            }
            Err(error) => return Err(io(error)),
        };
        let Some(guard) = self.queue.prepare_read() else {
            return Ok(());
        };
        let fd = self.connection.backend().poll_fd().as_raw_fd();
        let mut descriptors = vec![libc::pollfd {
            fd,
            events: libc::POLLIN | if writable { libc::POLLOUT } else { 0 },
            revents: 0,
        }];
        descriptors.extend(self.state.sends.iter().map(|send| libc::pollfd {
            fd: send.file.as_raw_fd(),
            events: libc::POLLOUT,
            revents: 0,
        }));
        if let Some(fd) = reader {
            descriptors.push(libc::pollfd {
                fd,
                events: libc::POLLIN,
                revents: 0,
            });
        }
        poll(&mut descriptors, deadline)?;
        if descriptors[0].revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0 {
            return Err(io("disconnected"));
        }
        if descriptors[0].revents & libc::POLLIN != 0 {
            guard.read().map_err(io)?;
        } else {
            drop(guard);
        }
        // Dropping an unread guard cancels prepare_read, including pipe-only readiness.
        self.queue.dispatch_pending(&mut self.state).map_err(io)?;
        if let Some(error) = &self.state.failure {
            return Err(error.clone());
        }
        self.state.serve();
        Ok(())
    }
    fn sync(&mut self, deadline: Instant) -> HostResult<()> {
        let ticket = self.state.barrier.wrapping_add(1);
        self.connection.display().sync(&self.queue.handle(), ticket);
        while self.state.barrier != ticket {
            self.pulse(deadline, None)?;
        }
        Ok(())
    }
    fn read(&mut self, sequence: u64, mime: String) -> HostResult<Vec<u8>> {
        let deadline = Instant::now() + TIMEOUT;
        self.sync(deadline)?;
        if self.state.sequence != sequence {
            return Err(changed());
        }
        let (offer, mimes) = self.state.selection.as_ref().ok_or_else(changed)?;
        if !mimes.contains(&mime) {
            return Err(changed());
        }
        let (reader, writer) = pipe()?;
        let mut reader = File::from(reader);
        offer.receive(mime.clone(), writer.as_fd());
        drop(writer);
        let limit = if mime.starts_with("image/") {
            formats::MAX_BYTES
        } else {
            formats::MAX_TEXT_BYTES
        };
        let mut bytes = Vec::new();
        let mut buffer = [0u8; 64 * 1024];
        loop {
            self.pulse(deadline, Some(reader.as_raw_fd()))?;
            if self.state.sequence != sequence {
                return Err(changed());
            }
            match reader.read(&mut buffer) {
                Ok(0) => return Ok(bytes),
                Ok(count) => {
                    if bytes.len() + count > limit {
                        return Err(HostError::new("QUOTA_EXCEEDED", "剪贴板内容超过容量限制"));
                    }
                    bytes.extend_from_slice(&buffer[..count]);
                }
                Err(error)
                    if matches!(
                        error.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted
                    ) => {}
                Err(error) => return Err(io(error)),
            }
        }
    }
    fn write(&mut self, data: SourceData) -> HostResult<()> {
        let deadline = Instant::now() + TIMEOUT;
        self.sync(deadline)?;
        let source = self
            .manager
            .as_ref()
            .ok_or_else(unavailable)?
            .source(&self.queue.handle(), data.clone());
        for mime in data.keys() {
            source.offer(mime.clone());
        }
        self.device.as_ref().ok_or_else(unavailable)?.set(&source);
        if let Some(old) = self.state.source.replace(source) {
            old.destroy();
        }
        self.state.sends.clear();
        // The barrier makes self-write suppression refer to the actual selection event.
        self.sync(deadline)
    }
}

fn poll(descriptors: &mut [libc::pollfd], deadline: Instant) -> HostResult<()> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return Err(timeout());
    }
    let wait = remaining.as_millis().clamp(1, 20) as i32;
    let result = unsafe {
        libc::poll(
            descriptors.as_mut_ptr(),
            descriptors.len() as libc::nfds_t,
            wait,
        )
    };
    if result < 0 && std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
        return Err(io("poll"));
    }
    Ok(())
}
fn nonblocking(fd: &impl AsRawFd) -> HostResult<()> {
    let flags = unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_GETFL) };
    if flags < 0
        || unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0
    {
        return Err(io("fcntl"));
    }
    Ok(())
}
fn pipe() -> HostResult<(OwnedFd, OwnedFd)> {
    let mut fds = [-1; 2];
    if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
        return Err(io("pipe"));
    }
    let reader = unsafe { OwnedFd::from_raw_fd(fds[0]) };
    let writer = unsafe { OwnedFd::from_raw_fd(fds[1]) };
    nonblocking(&reader)?;
    Ok((reader, writer))
}
fn connect(deadline: Instant) -> HostResult<UnixStream> {
    let display = PathBuf::from(std::env::var_os("WAYLAND_DISPLAY").ok_or_else(unavailable)?);
    let path = if display.is_absolute() {
        display
    } else {
        let runtime = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").ok_or_else(unavailable)?);
        if !runtime.is_absolute() {
            return Err(unavailable());
        }
        runtime.join(display)
    };
    let path = path.as_os_str().as_bytes();
    let mut address: libc::sockaddr_un = unsafe { std::mem::zeroed() };
    if path.len() >= address.sun_path.len() || path.contains(&0) {
        return Err(unavailable());
    }
    address.sun_family = libc::AF_UNIX as _;
    for (target, source) in address.sun_path.iter_mut().zip(path) {
        *target = *source as libc::c_char;
    }
    let fd = unsafe {
        libc::socket(
            libc::AF_UNIX,
            libc::SOCK_STREAM | libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK,
            0,
        )
    };
    if fd < 0 {
        return Err(io("socket"));
    }
    let fd = unsafe { OwnedFd::from_raw_fd(fd) };
    let length =
        (std::mem::offset_of!(libc::sockaddr_un, sun_path) + path.len() + 1) as libc::socklen_t;
    if unsafe {
        libc::connect(
            fd.as_raw_fd(),
            (&address as *const libc::sockaddr_un).cast(),
            length,
        )
    } != 0
    {
        let error = std::io::Error::last_os_error();
        if error.raw_os_error() != Some(libc::EINPROGRESS) {
            return Err(io(error));
        }
        let mut descriptors = [libc::pollfd {
            fd: fd.as_raw_fd(),
            events: libc::POLLOUT,
            revents: 0,
        }];
        while descriptors[0].revents == 0 {
            poll(&mut descriptors, deadline)?;
        }
        let mut error = 0i32;
        let mut size = std::mem::size_of_val(&error) as libc::socklen_t;
        if unsafe {
            libc::getsockopt(
                fd.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_ERROR,
                (&mut error as *mut i32).cast(),
                &mut size,
            )
        } != 0
            || error != 0
        {
            return Err(io("connect"));
        }
    }
    Ok(fd.into())
}

fn with_backend<T>(action: impl FnOnce(&mut Backend) -> HostResult<T>) -> HostResult<T> {
    let mut backend = BACKEND.lock().unwrap_or_else(|error| error.into_inner());
    if backend.is_none() {
        *backend = Some(Backend::new()?);
    }
    let result = action(backend.as_mut().expect("initialized Wayland clipboard"));
    if result.as_ref().is_err_and(|error| {
        matches!(
            error.code.as_str(),
            "TIMEOUT" | "IO_ERROR" | "NOT_SUPPORTED"
        )
    }) {
        // Closing the connection also drops every outstanding transfer and published source.
        *backend = None;
    }
    result
}
pub(crate) fn current() -> HostResult<u64> {
    with_backend(|backend| {
        let deadline = Instant::now() + TIMEOUT;
        backend.sync(deadline)?;
        // Keep servicing a large publication while the receiver drains its pipe.
        // A stalled receiver loses only its transfer, not the clipboard source.
        while !backend.state.sends.is_empty() && Instant::now() < deadline {
            if let Err(error) = backend.pulse(deadline, None) {
                if error.code != "TIMEOUT" {
                    return Err(error);
                }
                backend.state.sends.clear();
                break;
            }
        }
        backend.state.serve();
        Ok(backend.state.sequence)
    })
}

pub(crate) struct Context {
    sequence: u64,
    mimes: Vec<String>,
}
impl Context {
    pub(super) fn new() -> HostResult<Self> {
        with_backend(|backend| {
            backend.sync(Instant::now() + TIMEOUT)?;
            Ok(Self {
                sequence: backend.state.sequence,
                mimes: backend
                    .state
                    .selection
                    .as_ref()
                    .map(|(_, mimes)| mimes.clone())
                    .unwrap_or_default(),
            })
        })
    }
    fn read(&self, format: ContentFormat) -> Result<Vec<u8>> {
        let mime = formats::mime(&format, &self.mimes).ok_or("剪贴板不存在此格式")?;
        with_backend(|backend| backend.read(self.sequence, mime)).map_err(Into::into)
    }
}
impl Clipboard for Context {
    fn available_formats(&self) -> Result<Vec<String>> {
        Ok(self.mimes.clone())
    }
    fn has(&self, format: ContentFormat) -> bool {
        formats::mime(&format, &self.mimes).is_some()
    }
    fn get_buffer(&self, format: &str) -> Result<Vec<u8>> {
        let bytes = self.read(ContentFormat::Other(format.into()))?;
        if format == "PNG" {
            formats::image(&bytes)?;
        }
        Ok(bytes)
    }
    fn get_text(&self) -> Result<String> {
        Ok(String::from_utf8(self.read(ContentFormat::Text)?)?)
    }
    fn get_html(&self) -> Result<String> {
        Ok(String::from_utf8(self.read(ContentFormat::Html)?)?)
    }
    fn get_rich_text(&self) -> Result<String> {
        Ok(String::from_utf8(self.read(ContentFormat::Rtf)?)?)
    }
    fn get_files(&self) -> Result<Vec<String>> {
        formats::files(&self.read(ContentFormat::Files)?)
    }
    fn get_image(&self) -> Result<RustImageData> {
        formats::image(&self.read(ContentFormat::Image)?)
    }
    fn get(&self, formats: &[ContentFormat]) -> Result<Vec<ClipboardContent>> {
        formats
            .iter()
            .map(|format| {
                Ok(match format {
                    ContentFormat::Text => ClipboardContent::Text(self.get_text()?),
                    ContentFormat::Html => ClipboardContent::Html(self.get_html()?),
                    ContentFormat::Rtf => ClipboardContent::Rtf(self.get_rich_text()?),
                    ContentFormat::Files => ClipboardContent::Files(self.get_files()?),
                    ContentFormat::Image => ClipboardContent::Image(self.get_image()?),
                    ContentFormat::Other(mime) => {
                        ClipboardContent::Other(mime.clone(), self.get_buffer(mime)?)
                    }
                })
            })
            .collect()
    }
    fn set(&self, contents: Vec<ClipboardContent>) -> Result<()> {
        let data = Arc::new(formats::encode(contents)?);
        with_backend(|backend| backend.write(data)).map_err(Into::into)
    }
    fn clear(&self) -> Result<()> {
        with_backend(|backend| {
            backend.device.as_ref().ok_or_else(unavailable)?.clear();
            backend.sync(Instant::now() + TIMEOUT)
        })
        .map_err(Into::into)
    }
    fn set_text(&self, text: String) -> Result<()> {
        self.set(vec![ClipboardContent::Text(text)])
    }
    fn set_html(&self, text: String) -> Result<()> {
        self.set(vec![ClipboardContent::Html(text)])
    }
    fn set_rich_text(&self, text: String) -> Result<()> {
        self.set(vec![ClipboardContent::Rtf(text)])
    }
    fn set_files(&self, files: Vec<String>) -> Result<()> {
        self.set(vec![ClipboardContent::Files(files)])
    }
    fn set_image(&self, image: RustImageData) -> Result<()> {
        self.set(vec![ClipboardContent::Image(image)])
    }
    fn set_buffer(&self, mime: &str, bytes: Vec<u8>) -> Result<()> {
        self.set(vec![ClipboardContent::Other(mime.into(), bytes)])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn an_unresponsive_wayland_peer_expires_and_releases_its_connection() {
        let (client, mut peer) = UnixStream::pair().unwrap();
        let connection = Connection::from_socket(client).unwrap();
        let queue = connection.new_event_queue();
        let mut backend = Backend {
            connection,
            queue,
            state: State::default(),
            manager: None,
            device: None,
        };
        assert_eq!(
            backend
                .sync(Instant::now() + Duration::from_millis(20))
                .unwrap_err()
                .code,
            "TIMEOUT"
        );
        drop(backend);
        peer.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
        let mut requests = Vec::new();
        peer.read_to_end(&mut requests).unwrap();
        assert!(
            !requests.is_empty(),
            "the peer received a real display sync request"
        );
    }
    #[test]
    fn stalled_and_excessive_readers_release_only_their_transfers() {
        use wayland_protocols::ext::data_control::v1::client::ext_data_control_manager_v1::ExtDataControlManagerV1;
        let (client, _peer) = UnixStream::pair().unwrap();
        let connection = Connection::from_socket(client).unwrap();
        let queue = connection.new_event_queue::<State>();
        let registry = connection.display().get_registry(&queue.handle(), ());
        let manager: ExtDataControlManagerV1 = registry.bind(7, 1, &queue.handle(), ());
        let data = Arc::new(HashMap::from([(
            "text/plain".into(),
            Arc::new(vec![42; 1024 * 1024]),
        )]));
        let source = Source::Ext(manager.create_data_source(&queue.handle(), data.clone()));
        let mut state = State {
            source: Some(source.clone()),
            ..Default::default()
        };
        let mut readers = Vec::new();
        for _ in 0..9 {
            let (reader, writer) = pipe().unwrap();
            state.send(source.clone(), &data, "text/plain", writer);
            readers.push(File::from(reader));
        }
        assert_eq!(state.sends.len(), 8);
        let mut bytes = [0; 65536];
        assert_eq!(
            readers[8].read(&mut bytes).unwrap(),
            0,
            "excess readers are closed immediately"
        );
        for _ in 0..32 {
            state.serve();
        }
        assert_eq!(
            state.sends.len(),
            8,
            "full pipes never block the event loop"
        );
        for send in &mut state.sends {
            send.deadline = Instant::now();
        }
        state.serve();
        assert!(state.sends.is_empty());
        assert!(
            state.source.as_ref() == Some(&source),
            "a slow receiver does not revoke the publication"
        );
    }
}

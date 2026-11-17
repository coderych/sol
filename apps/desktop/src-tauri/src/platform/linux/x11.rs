use crate::error::{HostError, HostResult};
use std::{
    io::{self, IoSlice},
    os::fd::AsRawFd,
    sync::Mutex,
    time::{Duration, Instant},
};
use x11rb::{
    reexports::x11rb_protocol::{parse_display::parse_display, xauth::get_auth},
    rust_connection::{DefaultStream, PollMode, RustConnection, Stream},
    utils::RawFdContainer,
};

pub(crate) type NativeConnection = RustConnection<TimedStream>;
pub(crate) struct TimedStream {
    stream: DefaultStream,
    deadline: Mutex<Instant>,
}
impl TimedStream {
    pub(crate) fn arm(&self, deadline: Instant) {
        *self
            .deadline
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = deadline;
    }
    fn remaining(&self) -> io::Result<Duration> {
        self.deadline
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .checked_duration_since(Instant::now())
            .filter(|duration| !duration.is_zero())
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::TimedOut, "X11 response deadline exceeded")
            })
    }
}
impl Stream for TimedStream {
    fn poll(&self, mode: PollMode) -> io::Result<()> {
        let flags = (if mode.readable() { libc::POLLIN } else { 0 })
            | (if mode.writable() { libc::POLLOUT } else { 0 });
        let mut descriptor = libc::pollfd {
            fd: self.stream.as_raw_fd(),
            events: flags,
            revents: 0,
        };
        loop {
            let timeout = self.remaining()?.as_millis().clamp(1, 100) as i32;
            let result = unsafe { libc::poll(&mut descriptor, 1, timeout) };
            if result > 0 {
                return Ok(());
            }
            if result < 0 {
                let error = io::Error::last_os_error();
                if error.kind() != io::ErrorKind::Interrupted {
                    return Err(error);
                }
            }
        }
    }
    fn read(&self, bytes: &mut [u8], fds: &mut Vec<RawFdContainer>) -> io::Result<usize> {
        self.remaining()?;
        self.stream.read(bytes, fds)
    }
    fn write(&self, bytes: &[u8], fds: &mut Vec<RawFdContainer>) -> io::Result<usize> {
        self.remaining()?;
        self.stream.write(bytes, fds)
    }
    fn write_vectored(
        &self,
        bytes: &[IoSlice<'_>],
        fds: &mut Vec<RawFdContainer>,
    ) -> io::Result<usize> {
        self.remaining()?;
        self.stream.write_vectored(bytes, fds)
    }
}
pub(crate) fn error(error: impl std::error::Error + 'static) -> HostError {
    let mut cause: Option<&(dyn std::error::Error + 'static)> = Some(&error);
    while let Some(error) = cause {
        if error
            .downcast_ref::<io::Error>()
            .is_some_and(|error| error.kind() == io::ErrorKind::TimedOut)
        {
            return HostError::new("TIMEOUT", "X11 桌面服务未及时响应");
        }
        cause = error.source();
    }
    HostError::new("IO_ERROR", "X11 桌面服务调用失败")
}
pub(crate) fn connect(display: &str) -> HostResult<(NativeConnection, usize)> {
    let parsed = parse_display(Some(display)).map_err(error)?;
    let screen = usize::from(parsed.screen);
    let deadline = Instant::now() + Duration::from_secs(3);
    for address in parsed.connect_instruction() {
        if let Ok((stream, (family, address))) = DefaultStream::connect(&address) {
            let (name, data) = get_auth(family, &address, parsed.display)
                .map_err(error)?
                .unwrap_or_default();
            let stream = TimedStream {
                stream,
                deadline: Mutex::new(deadline),
            };
            let connection =
                RustConnection::connect_to_stream_with_auth_info(stream, screen, name, data)
                    .map_err(error)?;
            return Ok((connection, screen));
        }
    }
    Err(HostError::new(
        "TARGET_UNAVAILABLE",
        "无法连接当前 X11 桌面",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unresponsive_x11_peer_expires_and_can_be_rearmed() {
        use std::os::unix::net::UnixStream;
        let (client, peer) = UnixStream::pair().unwrap();
        let (stream, _) = DefaultStream::from_unix_stream(client).unwrap();
        let stream = TimedStream {
            stream,
            deadline: Mutex::new(Instant::now() + Duration::from_millis(20)),
        };
        assert_eq!(
            stream.poll(PollMode::Readable).unwrap_err().kind(),
            io::ErrorKind::TimedOut
        );
        stream.arm(Instant::now() + Duration::from_secs(1));
        std::io::Write::write_all(&mut &peer, b"x").unwrap();
        stream.poll(PollMode::Readable).unwrap();
        let mut byte = [0];
        assert_eq!(stream.read(&mut byte, &mut Vec::new()).unwrap(), 1);
        assert_eq!(byte, [b'x']);
    }
}

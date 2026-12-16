use crate::error::{HostError, HostResult};
use crate::platform::x11::{self, NativeConnection, error as io};
use std::time::Duration;
use x11rb::{
    connection::Connection,
    protocol::{xproto::*, xtest::ConnectionExt as _},
};

#[derive(Clone, Debug)]
pub struct Target {
    window: Window,
    process: u32,
    birth: String,
    root: Window,
    display: String,
}
fn unavailable() -> HostError {
    HostError::new(
        "TARGET_UNAVAILABLE",
        "唤起前的目标窗口已关闭、改变或无法恢复",
    )
}
fn connect() -> HostResult<(NativeConnection, Window, String)> {
    if std::env::var("XDG_SESSION_TYPE").is_ok_and(|value| value.eq_ignore_ascii_case("wayland"))
        || std::env::var_os("WAYLAND_DISPLAY").is_some_and(|value| !value.is_empty())
    {
        return Err(HostError::new(
            "UNSUPPORTED_FEATURE",
            "当前 Wayland 会话未提供目标窗口回贴接口",
        ));
    }
    let display = std::env::var("DISPLAY").map_err(io)?;
    let (connection, screen) = x11::connect(&display)?;
    let root = connection.setup().roots[screen].root;
    Ok((connection, root, display))
}
fn atom(connection: &NativeConnection, name: &str) -> HostResult<Atom> {
    Ok(connection
        .intern_atom(false, name.as_bytes())
        .map_err(io)?
        .reply()
        .map_err(io)?
        .atom)
}
fn property(
    connection: &NativeConnection,
    window: Window,
    name: &str,
    kind: AtomEnum,
) -> HostResult<u32> {
    let reply = connection
        .get_property(false, window, atom(connection, name)?, kind, 0, 1)
        .map_err(io)?
        .reply()
        .map_err(io)?;
    reply
        .value32()
        .and_then(|mut values| values.next())
        .filter(|value| *value != 0)
        .ok_or_else(unavailable)
}
fn birth(pid: u32) -> HostResult<String> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).map_err(|_| unavailable())?;
    let fields = stat
        .rsplit_once(')')
        .ok_or_else(unavailable)?
        .1
        .split_whitespace()
        .collect::<Vec<_>>();
    if fields
        .first()
        .is_none_or(|state| matches!(*state, "Z" | "X"))
    {
        return Err(unavailable());
    }
    let ticks = fields
        .get(19)
        .and_then(|value| value.parse::<u64>().ok())
        .ok_or_else(unavailable)?;
    let status =
        std::fs::read_to_string(format!("/proc/{pid}/status")).map_err(|_| unavailable())?;
    let uid = status
        .lines()
        .find_map(|line| line.strip_prefix("Uid:"))
        .and_then(|value| value.split_whitespace().nth(1))
        .and_then(|value| value.parse::<u32>().ok())
        .ok_or_else(unavailable)?;
    if uid != unsafe { libc::geteuid() } {
        return Err(unavailable());
    }
    let boot =
        std::fs::read_to_string("/proc/sys/kernel/random/boot_id").map_err(|_| unavailable())?;
    Ok(format!("{}:{ticks}", boot.trim()))
}
fn verify(connection: &NativeConnection, target: &Target) -> HostResult<()> {
    if property(connection, target.window, "_NET_WM_PID", AtomEnum::CARDINAL)? != target.process
        || birth(target.process)? != target.birth
    {
        return Err(unavailable());
    }
    connection
        .get_window_attributes(target.window)
        .map_err(io)?
        .reply()
        .map_err(io)?;
    Ok(())
}
pub(super) fn remember() -> HostResult<Option<Target>> {
    let (connection, root, display) = connect()?;
    let window = property(&connection, root, "_NET_ACTIVE_WINDOW", AtomEnum::WINDOW)?;
    let process = property(&connection, window, "_NET_WM_PID", AtomEnum::CARDINAL)?;
    if process == std::process::id() {
        return Ok(None);
    }
    let target = Target {
        window,
        process,
        birth: birth(process)?,
        root,
        display,
    };
    verify(&connection, &target)?;
    Ok(Some(target))
}
/// 当前活动的 X11 窗口；Wayland 会话没有可跟踪的目标，返回 None。
pub(super) fn foreground_id() -> Option<u32> {
    let (connection, root, _) = connect().ok()?;
    property(&connection, root, "_NET_ACTIVE_WINDOW", AtomEnum::WINDOW).ok()
}
/// 每个阶段重新计时的连接期限：修饰键与前台恢复可能各消耗近 1 秒，
/// 不能让最初 3 秒的固定预算提前耗尽，把后续校验/按键误报为超时。
const CONNECTION_DEADLINE: Duration = Duration::from_secs(3);
fn arm(connection: &NativeConnection) {
    connection
        .stream()
        .arm(std::time::Instant::now() + CONNECTION_DEADLINE);
}
fn modifiers_down(connection: &NativeConnection, root: Window) -> bool {
    connection
        .query_pointer(root)
        .map_err(io)
        .and_then(|cookie| cookie.reply().map_err(io))
        .map(|reply| {
            reply.mask.intersects(
                KeyButMask::SHIFT | KeyButMask::CONTROL | KeyButMask::MOD1 | KeyButMask::MOD4,
            )
        })
        // 读取不到修饰位（含连接期限超时）按“仍按下”处理：等待结束后统一报告
        // 修饰键未松开，而不是把等待期间的超时误报成“目标不可用”。
        .unwrap_or(true)
}
/// 用户仍按着快捷键时等待松开，避免输入被组合成其他系统操作。
fn wait_modifiers(
    connection: &NativeConnection,
    root: Window,
    timeout: Duration,
) -> HostResult<()> {
    if super::wait_modifiers_released(timeout, Duration::from_millis(20), || {
        modifiers_down(connection, root)
    }) {
        Ok(())
    } else {
        Err(HostError::new(
            "TARGET_UNAVAILABLE",
            "组合键仍按下，请松开修饰键后重试",
        ))
    }
}
fn keys(connection: &NativeConnection) -> HostResult<(u8, u8)> {
    let setup = connection.setup();
    let count = setup
        .max_keycode
        .checked_sub(setup.min_keycode)
        .and_then(|count| count.checked_add(1))
        .ok_or_else(unavailable)?;
    let mapping = connection
        .get_keyboard_mapping(setup.min_keycode, count)
        .map_err(io)?
        .reply()
        .map_err(io)?;
    if mapping.keysyms_per_keycode == 0 {
        return Err(unavailable());
    }
    let key = |symbol: u32| {
        mapping
            .keysyms
            .chunks(usize::from(mapping.keysyms_per_keycode))
            .position(|symbols| symbols.contains(&symbol))
            .and_then(|index| setup.min_keycode.checked_add(index as u8))
            .ok_or_else(unavailable)
    };
    Ok((key(0xffe3)?, key(u32::from(b'v'))?))
}
pub(super) fn target_usable(target: &Target) -> bool {
    let Ok((connection, root, display)) = connect() else {
        return false;
    };
    target.root == root && target.display == display && verify(&connection, target).is_ok()
}

pub(super) fn restore_focus(target: Target) {
    let Ok((connection, root, display)) = connect() else {
        return;
    };
    if target.root != root || target.display != display || verify(&connection, &target).is_err() {
        return;
    }
    if property(&connection, root, "_NET_ACTIVE_WINDOW", AtomEnum::WINDOW).ok()
        == Some(target.window)
    {
        return;
    }
    let Ok(active_atom) = atom(&connection, "_NET_ACTIVE_WINDOW") else {
        return;
    };
    let event = ClientMessageEvent::new(
        32,
        target.window,
        active_atom,
        [2, x11rb::CURRENT_TIME, 0, 0, 0],
    );
    let _ = connection.send_event(
        false,
        root,
        EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
        event,
    );
    let _ = connection.flush();
}

pub(super) fn probe() -> HostResult<()> {
    let (connection, _, _) = connect()?;
    connection
        .xtest_get_version(2, 2)
        .map_err(io)?
        .reply()
        .map_err(io)?;
    keys(&connection)?;
    Ok(())
}
pub(super) fn paste(target: Option<Target>) -> HostResult<()> {
    let (connection, root, display) = connect()?;
    let target = target.ok_or_else(unavailable)?;
    if target.root != root || target.display != display {
        return Err(unavailable());
    }
    verify(&connection, &target)?;
    // 每次长时间等待前重新计时，避免固定连接预算在多次等待后被耗尽。
    arm(&connection);
    wait_modifiers(&connection, root, Duration::from_millis(1000))?;
    arm(&connection);
    connection
        .xtest_get_version(2, 2)
        .map_err(io)?
        .reply()
        .map_err(io)?;
    let event = ClientMessageEvent::new(
        32,
        target.window,
        atom(&connection, "_NET_ACTIVE_WINDOW")?,
        [2, x11rb::CURRENT_TIME, 0, 0, 0],
    );
    connection
        .send_event(
            false,
            root,
            EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
            event,
        )
        .map_err(io)?
        .check()
        .map_err(io)?;
    connection.flush().map_err(io)?;
    for _ in 0..50 {
        if property(&connection, root, "_NET_ACTIVE_WINDOW", AtomEnum::WINDOW)? == target.window {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    // 修饰键等待放在 grab 之前：grab 期间休眠会冻结所有其他 X 客户端。
    arm(&connection);
    wait_modifiers(&connection, root, Duration::from_millis(500))?;
    // Freeze other clients' focus/remapping requests only for the final checks
    // and key sequence. Drop always releases the server, including on failure.
    // 冻结前再重置期限：grab 内的校验与按键不能再被等待耗尽预算。
    arm(&connection);
    connection.grab_server().map_err(io)?.check().map_err(io)?;
    struct Grab<'a>(&'a NativeConnection);
    impl Drop for Grab<'_> {
        fn drop(&mut self) {
            self.0
                .stream()
                .arm(std::time::Instant::now() + Duration::from_secs(1));
            let _ = self.0.ungrab_server();
            let _ = self.0.flush();
        }
    }
    let grab = Grab(&connection);
    verify(&connection, &target)?;
    let attributes = connection
        .get_window_attributes(target.window)
        .map_err(io)?
        .reply()
        .map_err(io)?;
    if attributes.map_state != MapState::VIEWABLE
        || property(&connection, root, "_NET_ACTIVE_WINDOW", AtomEnum::WINDOW)? != target.window
    {
        return Err(unavailable());
    }
    // grab 期间不能休眠等待（会冻结其他 X 客户端），这里只做一次不等待的最终校验。
    wait_modifiers(&connection, root, Duration::ZERO)?;
    // 发送 XTEST 前重置期限，保证最终按键序列有一个完整的响应预算。
    arm(&connection);
    let (control, v) = keys(&connection)?;
    let result = press(&connection, root, control, v);
    if result.is_ok() {
        return result;
    }
    // 先释放残留按键并解除 server grab，再短暂休眠重试，绝不在 grab 期间休眠冻结桌面。
    release(&connection, root, control, v);
    drop(grab);
    std::thread::sleep(Duration::from_millis(20));
    arm(&connection);
    connection.grab_server().map_err(io)?.check().map_err(io)?;
    let _retry_grab = Grab(&connection);
    verify(&connection, &target)?;
    let attributes = connection
        .get_window_attributes(target.window)
        .map_err(io)?
        .reply()
        .map_err(io)?;
    if attributes.map_state != MapState::VIEWABLE
        || property(&connection, root, "_NET_ACTIVE_WINDOW", AtomEnum::WINDOW)? != target.window
    {
        return Err(unavailable());
    }
    wait_modifiers(&connection, root, Duration::ZERO)?;
    arm(&connection);
    let retried = press(&connection, root, control, v);
    if retried.is_err() {
        release(&connection, root, control, v);
    }
    retried
}
fn press(connection: &NativeConnection, root: Window, control: u8, v: u8) -> HostResult<()> {
    for (kind, key) in [
        (KEY_PRESS_EVENT, control),
        (KEY_PRESS_EVENT, v),
        (KEY_RELEASE_EVENT, v),
        (KEY_RELEASE_EVENT, control),
    ] {
        connection
            .xtest_fake_input(kind, key, x11rb::CURRENT_TIME, root, 0, 0, 0)
            .map_err(io)?
            .check()
            .map_err(io)?;
    }
    connection.flush().map_err(io)
}
/// 释放可能残留的按键，避免失败后系统仍认为组合键按下。
fn release(connection: &NativeConnection, root: Window, control: u8, v: u8) {
    connection
        .stream()
        .arm(std::time::Instant::now() + Duration::from_secs(1));
    for key in [v, control] {
        let _ =
            connection.xtest_fake_input(KEY_RELEASE_EVENT, key, x11rb::CURRENT_TIME, root, 0, 0, 0);
    }
    let _ = connection.flush();
}

use clipboard_rs::ClipboardContext;

#[cfg(not(target_os = "linux"))]
pub(crate) type Context = ClipboardContext;

#[cfg(not(target_os = "linux"))]
pub(crate) fn get() -> clipboard_rs::common::Result<ClipboardContext> {
    ClipboardContext::new()
}

#[cfg(target_os = "linux")]
static CONTEXT: std::sync::Mutex<Option<ClipboardContext>> = std::sync::Mutex::new(None);

#[cfg(target_os = "linux")]
pub(crate) enum Context {
    X11(std::sync::MutexGuard<'static, Option<ClipboardContext>>),
    Wayland(super::wayland::Context),
}

#[cfg(target_os = "linux")]
impl std::ops::Deref for Context {
    type Target = dyn clipboard_rs::Clipboard;
    fn deref(&self) -> &Self::Target {
        match self {
            Self::X11(context) => context.as_ref().expect("initialized clipboard context"),
            Self::Wayland(context) => context,
        }
    }
}

#[cfg(target_os = "linux")]
pub(crate) fn get() -> clipboard_rs::common::Result<Context> {
    if super::wayland::active() {
        return Ok(Context::Wayland(super::wayland::Context::new()?));
    }
    let mut context = CONTEXT.lock().map_err(|_| "剪贴板上下文不可用")?;
    if context.is_none() {
        // X11 上游服务线程持有连接；复用一个上下文，串行读取与写入。
        *context = Some(ClipboardContext::new()?);
    }
    Ok(Context::X11(context))
}

pub(crate) fn probe() -> crate::error::HostResult<()> {
    #[cfg(target_os = "linux")]
    {
        if super::wayland::active() {
            return super::wayland::current().map(|_| ());
        }
        if super::sequence::current() == 0 {
            return Err(crate::error::HostError::new(
                "NOT_SUPPORTED",
                "当前 X11 剪贴板连接或 XFixes 2 监听不可用",
            ));
        }
    }
    get()
        .map(|_| ())
        .map_err(|_| crate::error::HostError::new("IO_ERROR", "当前系统剪贴板不可用"))
}

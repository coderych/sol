use crate::error::{HostError, HostResult};
use block2::{DynBlock, RcBlock};
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::{Bool, ProtocolObject};
use objc2::{AllocAnyThread, define_class, msg_send};
use objc2_foundation::{NSError, NSObject, NSObjectProtocol, NSString};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNMutableNotificationContent, UNNotification,
    UNNotificationPresentationOptions, UNNotificationRequest, UNUserNotificationCenter,
    UNUserNotificationCenterDelegate,
};
use std::cell::RefCell;
use tauri::AppHandle;

// 前台应用默认不显示自己的通知横幅；实现 willPresent 让通知在 Sol 窗口
// 仍处于前台时也能显示（用户刚复制完 IP 就属于这种情况）。
define_class!(
    #[unsafe(super(NSObject))]
    #[ivars = ()]
    struct SolNotificationDelegate;
    unsafe impl NSObjectProtocol for SolNotificationDelegate {}
    unsafe impl UNUserNotificationCenterDelegate for SolNotificationDelegate {
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn present(
            &self,
            _center: &UNUserNotificationCenter,
            _notification: &UNNotification,
            completion_handler: &DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
        ) {
            completion_handler
                .call((UNNotificationPresentationOptions::Banner
                    | UNNotificationPresentationOptions::List,));
        }
    }
);
impl SolNotificationDelegate {
    fn new() -> Retained<Self> {
        let this = Self::alloc().set_ivars(());
        unsafe { msg_send![super(this), init] }
    }
}

thread_local! {
    // delegate 属性是弱引用，必须在主线程持有一份强引用直到进程结束。
    static DELEGATE: RefCell<Option<Retained<ProtocolObject<dyn UNUserNotificationCenterDelegate>>>> =
        const { RefCell::new(None) };
}

fn install_delegate(center: &UNUserNotificationCenter) {
    DELEGATE.with(|slot| {
        let mut slot = slot.borrow_mut();
        if slot.is_none() {
            let delegate = ProtocolObject::from_retained(SolNotificationDelegate::new());
            center.setDelegate(Some(&delegate));
            *slot = Some(delegate);
        }
    });
}

/// `UNUserNotificationCenter::currentNotificationCenter` 在非 `.app` bundle（如 `tauri dev`
/// 的 `target/debug/app`）下会触发 `NSInternalInconsistencyException`，且在 `dispatch_once`
/// 内无法被异常捕获阻止进程中止；因此必须先确认当前进程位于有效 `.app` bundle 中。
fn has_app_bundle() -> bool {
    std::env::current_exe().ok().is_some_and(|path| {
        let mut ancestors = path.ancestors();
        let _binary = ancestors.next();
        let macos = ancestors.next().and_then(|p| p.file_name());
        let contents = ancestors.next().and_then(|p| p.file_name());
        let bundle = ancestors.next();
        macos.is_some_and(|name| name == "MacOS")
            && contents.is_some_and(|name| name == "Contents")
            && bundle.is_some_and(|p| {
                p.extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("app"))
                    && p.join("Contents/Info.plist").is_file()
            })
    })
}

/// 应用启动后安装通知委托并申请一次授权：此时启动器可见，系统授权框更容易出现；
/// 已决定过授权状态时该调用会立即返回，不会重复打扰。
pub(super) fn prepare(app: &AppHandle) {
    if !has_app_bundle() {
        log::info!("当前进程不在 .app bundle 中，跳过 macOS 系统通知初始化");
        return;
    }
    let _ = app.run_on_main_thread(|| {
        let _ = crate::platform::catch_exception("系统通知初始化", || {
            autoreleasepool(|_| {
                let center = UNUserNotificationCenter::currentNotificationCenter();
                install_delegate(&center);
                let granted = RcBlock::new(|allowed: Bool, _error: *mut NSError| {
                    if allowed.as_bool() {
                        log::info!("macOS 系统通知已授权");
                    } else {
                        log::warn!("macOS 系统通知未获授权，后续通知将被跳过");
                    }
                });
                center.requestAuthorizationWithOptions_completionHandler(
                    UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound,
                    &granted,
                );
            })
        });
    });
}

// 旧的 NSUserNotificationCenter 在现代 macOS 上未授权时静默丢弃通知；
// 改用 UserNotifications 框架先申请授权，授权通过后再投递。
pub(super) fn show(app: &AppHandle, title: String, body: String) -> HostResult<()> {
    if !has_app_bundle() {
        log::info!("当前进程不在 .app bundle 中，跳过 macOS 系统通知：{title}");
        return Ok(());
    }
    log::info!("发送 macOS 系统通知：{title}");
    app.run_on_main_thread(move || {
        // 首次调用会弹出授权框；任何原生异常都只记录并放弃本次通知，
        // 不能让可选的反馈通道终止整个启动器。
        let prepared = crate::platform::catch_exception("系统通知准备", || {
            autoreleasepool(|_| {
                let center = UNUserNotificationCenter::currentNotificationCenter();
                install_delegate(&center);
                let content = UNMutableNotificationContent::new();
                content.setTitle(&NSString::from_str(&title));
                content.setBody(&NSString::from_str(&body));
                let identifier = NSString::from_str(&format!("sol-{}", uuid::Uuid::new_v4()));
                let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
                    &identifier,
                    &content,
                    None,
                );
                let deliver_center = center.clone();
                let granted = RcBlock::new(move |allowed: Bool, _error: *mut NSError| {
                    if !allowed.as_bool() {
                        log::warn!("macOS 系统通知未获授权，已跳过投递");
                        return;
                    }
                    log::info!("macOS 系统通知已授权，正在投递");
                    if crate::platform::catch_exception("系统通知投递", || {
                        deliver_center.addNotificationRequest_withCompletionHandler(&request, None);
                    })
                    .is_none()
                    {
                        log::warn!("macOS 系统通知投递失败，已跳过");
                    }
                });
                center.requestAuthorizationWithOptions_completionHandler(
                    UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound,
                    &granted,
                );
            })
        });
        if prepared.is_none() {
            log::warn!("macOS 系统通知准备失败，已跳过");
        }
    })
    .map_err(|_| HostError::new("IO_ERROR", "系统通知发送失败"))
}

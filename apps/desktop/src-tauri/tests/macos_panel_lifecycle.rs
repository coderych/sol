//! macOS 原生 `TaoPanel` 生命周期回归测试：
//! 验证通过 `with_panel_window` 创建的窗口从分配起即是原生 `NSPanel` 子类（无 `object_setClass`），
//! 在挂载 `WKWebView` 并执行隐藏、关闭、释放（触发 `NSWindow dealloc` 与 KVO 清理）后不抛出 Objective-C 异常。

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
fn main() {
    use std::ffi::CStr;

    use objc2::{
        msg_send,
        rc::{Retained, autoreleasepool},
        runtime::{AnyClass, AnyObject},
    };
    use objc2_app_kit::{NSPanel, NSView, NSWindow, NSWindowStyleMask};
    use objc2_foundation::{NSPoint, NSRect, NSSize};
    use tao::{
        dpi::LogicalSize,
        event_loop::EventLoop,
        platform::macos::{WindowExtMacOS, with_panel_window},
        window::WindowBuilder,
    };

    // 显式加载 WebKit 框架，确保 `WKWebView` 类在独立集成测试二进制中可用。
    unsafe {
        let path = c"/System/Library/Frameworks/WebKit.framework/WebKit";
        let handle = libc::dlopen(path.as_ptr(), libc::RTLD_NOW | libc::RTLD_GLOBAL);
        assert!(!handle.is_null(), "无法加载 WebKit.framework");
    }

    let event_loop = EventLoop::new();

    // 1. 原生面板窗口：挂载 WKWebView、模拟 overlay 层级与关闭销毁，全流程不得触发 ObjC KVO 异常。
    let panel_result = objc2::exception::catch(std::panic::AssertUnwindSafe(|| {
        autoreleasepool(|_| {
            let panel_win = with_panel_window(|| {
                WindowBuilder::new()
                    .with_title("Sol Panel Lifecycle Test")
                    .with_decorations(false)
                    .with_transparent(true)
                    .with_visible(false)
                    .with_inner_size(LogicalSize::new(240.0, 160.0))
                    .build(&event_loop)
                    .expect("failed to build native panel window")
            });

            let ns_window = unsafe { &*(panel_win.ns_window() as *const NSWindow) };
            assert!(
                ns_window.downcast_ref::<NSPanel>().is_some(),
                "with_panel_window 必须直接创建原生 NSPanel 子类"
            );
            assert!(
                ns_window
                    .styleMask()
                    .contains(NSWindowStyleMask::NonactivatingPanel),
                "原生 TaoPanel 必须启用 NonactivatingPanel 标志位"
            );
            let class_name =
                unsafe { CStr::from_ptr(ns_window.class().name().as_ptr()) }.to_string_lossy();
            assert_eq!(class_name, "TaoPanel");
            assert!(ns_window.canBecomeKeyWindow());
            assert!(!ns_window.canBecomeMainWindow());

            // 模拟 wry 挂载 WKWebView（会在窗口上注册 KVO 观察者并创建 NSKVONotifying_TaoPanel）。
            let wk_view: Option<Retained<NSView>> = AnyClass::get(c"WKWebView").map(|wk_cls| {
                let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(240.0, 160.0));
                let raw: *mut AnyObject = unsafe { msg_send![wk_cls, alloc] };
                let initialized: *mut NSView = unsafe { msg_send![raw, initWithFrame: frame] };
                let view = unsafe { Retained::from_raw(initialized) }
                    .expect("WKWebView initWithFrame returned null");
                if let Some(content) = ns_window.contentView() {
                    content.addSubview(&view);
                }
                view
            });
            assert!(
                wk_view.is_some(),
                "测试环境应能加载 WKWebView 以完整验证 KVO 生命周期"
            );

            // 模拟 close_ui：先隐藏、移除子视图，再释放 Window（触发 UnownedWindow::drop -> close -> dealloc）。
            ns_window.orderOut(None);
            if let Some(view) = wk_view {
                view.removeFromSuperview();
            }
            drop(panel_win);
        });
    }));
    assert!(
        panel_result.is_ok(),
        "销毁原生 TaoPanel 不得触发 Objective-C 异常：{:?}",
        panel_result.err()
    );

    // 2. 普通独立窗口：退出 with_panel_window 作用域后仍应分配标准 TaoWindow（非 NSPanel）。
    let normal_result = objc2::exception::catch(std::panic::AssertUnwindSafe(|| {
        autoreleasepool(|_| {
            let normal_win = WindowBuilder::new()
                .with_title("Sol Normal Window Test")
                .with_visible(false)
                .with_inner_size(LogicalSize::new(300.0, 200.0))
                .build(&event_loop)
                .expect("failed to build normal window");

            let ns_window = unsafe { &*(normal_win.ns_window() as *const NSWindow) };
            assert!(
                ns_window.downcast_ref::<NSPanel>().is_none(),
                "普通窗口不应被分配为 NSPanel"
            );
            let class_name =
                unsafe { CStr::from_ptr(ns_window.class().name().as_ptr()) }.to_string_lossy();
            assert_eq!(class_name, "TaoWindow");

            drop(normal_win);
        });
    }));
    assert!(
        normal_result.is_ok(),
        "销毁普通 TaoWindow 不得触发 Objective-C 异常：{:?}",
        normal_result.err()
    );

    println!("macOS native TaoPanel & TaoWindow lifecycle test passed.");
}

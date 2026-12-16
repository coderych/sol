//! ScreenCaptureKit selectors from the macOS SDK, loaded only on macOS 12.3+.
//! Keeping the framework out of the load commands allows Sol to start on macOS 12.0.
#![allow(non_snake_case, non_upper_case_globals)]

use crate::error::{HostError, HostResult};
use block2::DynBlock;
use dispatch2::DispatchQueue;
use objc2::{
    Encode, RefEncode,
    encode::Encoding,
    extern_class, extern_methods, extern_protocol,
    rc::{Allocated, Retained},
    runtime::ProtocolObject,
};
use objc2_core_foundation::{CFString, CGRect};
use objc2_core_media::{CMSampleBuffer, CMTime};
use objc2_foundation::{NSArray, NSError, NSInteger, NSObject, NSObjectProtocol, NSString};
use std::{ffi::CStr, sync::OnceLock};

pub fn load() -> HostResult<()> {
    static LOADED: OnceLock<bool> = OnceLock::new();
    if *LOADED.get_or_init(|| unsafe {
        // Intentionally retain the framework for the lifetime of native classes and callbacks.
        !libc::dlopen(
            c"/System/Library/Frameworks/ScreenCaptureKit.framework/ScreenCaptureKit".as_ptr(),
            libc::RTLD_NOW | libc::RTLD_GLOBAL,
        )
        .is_null()
    }) {
        Ok(())
    } else {
        Err(HostError::new(
            "UNSUPPORTED_FEATURE",
            "系统屏幕捕获框架不可用",
        ))
    }
}

pub fn frame_key(name: &CStr) -> HostResult<Retained<NSString>> {
    use std::collections::HashMap;
    use std::sync::{LazyLock, Mutex};
    load()?;
    static CACHE: LazyLock<Mutex<HashMap<Vec<u8>, usize>>> =
        LazyLock::new(|| Mutex::new(HashMap::new()));
    let addr = {
        let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(&addr) = cache.get(name.to_bytes()) {
            addr
        } else {
            let symbol = unsafe { libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr()) };
            if symbol.is_null() {
                return Err(HostError::new("PROVIDER_ERROR", "原生帧元数据不可用"));
            }
            let addr = symbol as usize;
            cache.insert(name.to_bytes().to_vec(), addr);
            addr
        }
    };
    let pointer = std::ptr::NonNull::new(addr as *mut *mut NSString)
        .ok_or_else(|| HostError::new("PROVIDER_ERROR", "原生帧元数据不可用"))?;
    unsafe { Retained::retain(*pointer.as_ptr()) }
        .ok_or_else(|| HostError::new("PROVIDER_ERROR", "原生帧元数据不可用"))
}

#[repr(transparent)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct SCStreamOutputType(pub NSInteger);
impl SCStreamOutputType {
    pub const Screen: Self = Self(0);
    pub const Audio: Self = Self(1);
}
unsafe impl Encode for SCStreamOutputType {
    const ENCODING: Encoding = NSInteger::ENCODING;
}
unsafe impl RefEncode for SCStreamOutputType {
    const ENCODING_REF: Encoding = Encoding::Pointer(&Self::ENCODING);
}

extern_class!(
    #[unsafe(super(NSObject))]
    pub struct SCRunningApplication;
);
extern_class!(
    #[unsafe(super(NSObject))]
    pub struct SCWindow;
);
extern_class!(
    #[unsafe(super(NSObject))]
    pub struct SCDisplay;
);
extern_class!(
    #[unsafe(super(NSObject))]
    pub struct SCShareableContent;
);
extern_class!(
    #[unsafe(super(NSObject))]
    pub struct SCContentFilter;
);
extern_class!(
    #[unsafe(super(NSObject))]
    pub struct SCStreamConfiguration;
);
extern_class!(
    #[unsafe(super(NSObject))]
    pub struct SCStream;
);

impl SCRunningApplication {
    extern_methods!(
        #[unsafe(method(applicationName))]
        #[unsafe(method_family = none)]
        pub unsafe fn applicationName(&self) -> Retained<NSString>;
        #[unsafe(method(processID))]
        #[unsafe(method_family = none)]
        pub unsafe fn processID(&self) -> libc::pid_t;
    );
}
impl SCWindow {
    extern_methods!(
        #[unsafe(method(windowID))]
        #[unsafe(method_family = none)]
        pub unsafe fn windowID(&self) -> u32;
        #[unsafe(method(frame))]
        #[unsafe(method_family = none)]
        pub unsafe fn frame(&self) -> CGRect;
        #[unsafe(method(title))]
        #[unsafe(method_family = none)]
        pub unsafe fn title(&self) -> Option<Retained<NSString>>;
        #[unsafe(method(windowLayer))]
        #[unsafe(method_family = none)]
        pub unsafe fn windowLayer(&self) -> NSInteger;
        #[unsafe(method(owningApplication))]
        #[unsafe(method_family = none)]
        pub unsafe fn owningApplication(&self) -> Option<Retained<SCRunningApplication>>;
        #[unsafe(method(isOnScreen))]
        #[unsafe(method_family = none)]
        pub unsafe fn isOnScreen(&self) -> bool;
    );
}
impl SCDisplay {
    extern_methods!(
        #[unsafe(method(displayID))]
        #[unsafe(method_family = none)]
        pub unsafe fn displayID(&self) -> u32;
        #[unsafe(method(frame))]
        #[unsafe(method_family = none)]
        pub unsafe fn frame(&self) -> CGRect;
    );
}
impl SCShareableContent {
    extern_methods!(
        #[unsafe(method(displays))]
        #[unsafe(method_family = none)]
        pub unsafe fn displays(&self) -> Retained<NSArray<SCDisplay>>;
        #[unsafe(method(windows))]
        #[unsafe(method_family = none)]
        pub unsafe fn windows(&self) -> Retained<NSArray<SCWindow>>;
        #[unsafe(method(applications))]
        #[unsafe(method_family = none)]
        pub unsafe fn applications(&self) -> Retained<NSArray<SCRunningApplication>>;
        #[unsafe(method(getShareableContentExcludingDesktopWindows:onScreenWindowsOnly:completionHandler:))]
        #[unsafe(method_family = none)]
        pub unsafe fn getShareableContentExcludingDesktopWindows_onScreenWindowsOnly_completionHandler(
            exclude: bool,
            on_screen: bool,
            callback: &DynBlock<dyn Fn(*mut SCShareableContent, *mut NSError)>,
        );
    );
}
impl SCContentFilter {
    extern_methods!(
        #[unsafe(method(initWithDesktopIndependentWindow:))]
        #[unsafe(method_family = init)]
        pub unsafe fn initWithDesktopIndependentWindow(
            this: Allocated<Self>,
            window: &SCWindow,
        ) -> Retained<Self>;
        #[unsafe(method(initWithDisplay:excludingWindows:))]
        #[unsafe(method_family = init)]
        pub unsafe fn initWithDisplay_excludingWindows(
            this: Allocated<Self>,
            display: &SCDisplay,
            windows: &NSArray<SCWindow>,
        ) -> Retained<Self>;
        #[unsafe(method(initWithDisplay:excludingApplications:exceptingWindows:))]
        #[unsafe(method_family = init)]
        pub unsafe fn initWithDisplay_excludingApplications_exceptingWindows(
            this: Allocated<Self>,
            display: &SCDisplay,
            applications: &NSArray<SCRunningApplication>,
            windows: &NSArray<SCWindow>,
        ) -> Retained<Self>;
        // These metadata selectors are called only on macOS 14+.
        #[unsafe(method(pointPixelScale))]
        #[unsafe(method_family = none)]
        pub unsafe fn pointPixelScale(&self) -> f32;
        #[unsafe(method(contentRect))]
        #[unsafe(method_family = none)]
        pub unsafe fn contentRect(&self) -> CGRect;
    );
}
impl SCStreamConfiguration {
    extern_methods!(
        #[unsafe(method(new))]
        #[unsafe(method_family = new)]
        pub unsafe fn new() -> Retained<Self>;
        #[unsafe(method(setWidth:))]
        #[unsafe(method_family = none)]
        pub unsafe fn setWidth(&self, value: usize);
        #[unsafe(method(setHeight:))]
        #[unsafe(method_family = none)]
        pub unsafe fn setHeight(&self, value: usize);
        #[unsafe(method(setSourceRect:))]
        #[unsafe(method_family = none)]
        pub unsafe fn setSourceRect(&self, value: CGRect);
        #[unsafe(method(setScalesToFit:))]
        #[unsafe(method_family = none)]
        pub unsafe fn setScalesToFit(&self, value: bool);
        #[unsafe(method(setShowsCursor:))]
        #[unsafe(method_family = none)]
        pub unsafe fn setShowsCursor(&self, value: bool);
        #[unsafe(method(setPixelFormat:))]
        #[unsafe(method_family = none)]
        pub unsafe fn setPixelFormat(&self, value: u32);
        #[unsafe(method(setIgnoreShadowsSingleWindow:))]
        #[unsafe(method_family = none)]
        pub unsafe fn setIgnoreShadowsSingleWindow(&self, value: bool);
        #[unsafe(method(setColorSpaceName:))]
        #[unsafe(method_family = none)]
        pub unsafe fn setColorSpaceName(&self, value: &CFString);
        #[unsafe(method(setQueueDepth:))]
        #[unsafe(method_family = none)]
        pub unsafe fn setQueueDepth(&self, value: NSInteger);
        #[unsafe(method(setMinimumFrameInterval:))]
        #[unsafe(method_family = none)]
        pub unsafe fn setMinimumFrameInterval(&self, value: CMTime);
        // Audio selectors are called only on macOS 13+.
        #[unsafe(method(setCapturesAudio:))]
        #[unsafe(method_family = none)]
        pub unsafe fn setCapturesAudio(&self, value: bool);
        #[unsafe(method(setSampleRate:))]
        #[unsafe(method_family = none)]
        pub unsafe fn setSampleRate(&self, value: NSInteger);
        #[unsafe(method(setChannelCount:))]
        #[unsafe(method_family = none)]
        pub unsafe fn setChannelCount(&self, value: NSInteger);
        #[unsafe(method(setExcludesCurrentProcessAudio:))]
        #[unsafe(method_family = none)]
        pub unsafe fn setExcludesCurrentProcessAudio(&self, value: bool);
    );
}
impl SCStream {
    extern_methods!(
        #[unsafe(method(initWithFilter:configuration:delegate:))]
        #[unsafe(method_family = init)]
        pub unsafe fn initWithFilter_configuration_delegate(
            this: Allocated<Self>,
            filter: &SCContentFilter,
            config: &SCStreamConfiguration,
            delegate: Option<&ProtocolObject<dyn SCStreamDelegate>>,
        ) -> Retained<Self>;
        #[unsafe(method(addStreamOutput:type:sampleHandlerQueue:error:_))]
        #[unsafe(method_family = none)]
        pub unsafe fn addStreamOutput_type_sampleHandlerQueue_error(
            &self,
            output: &ProtocolObject<dyn SCStreamOutput>,
            kind: SCStreamOutputType,
            queue: Option<&DispatchQueue>,
        ) -> Result<(), Retained<NSError>>;
        #[unsafe(method(removeStreamOutput:type:error:_))]
        #[unsafe(method_family = none)]
        pub unsafe fn removeStreamOutput_type_error(
            &self,
            output: &ProtocolObject<dyn SCStreamOutput>,
            kind: SCStreamOutputType,
        ) -> Result<(), Retained<NSError>>;
        #[unsafe(method(startCaptureWithCompletionHandler:))]
        #[unsafe(method_family = none)]
        pub unsafe fn startCaptureWithCompletionHandler(
            &self,
            callback: Option<&DynBlock<dyn Fn(*mut NSError)>>,
        );
        #[unsafe(method(stopCaptureWithCompletionHandler:))]
        #[unsafe(method_family = none)]
        pub unsafe fn stopCaptureWithCompletionHandler(
            &self,
            callback: Option<&DynBlock<dyn Fn(*mut NSError)>>,
        );
    );
}
extern_protocol!(
    /// Receives native screen and audio samples.
    ///
    /// # Safety
    /// Implementations must use the SDK callback ABI and synchronize state accessed by native queues.
    #[allow(clippy::missing_safety_doc)] // objc2's generated trait does not retain these docs for Clippy.
    pub unsafe trait SCStreamOutput: NSObjectProtocol {
        /// # Safety
        /// The stream and sample must be live native callback arguments for this output.
        #[optional]
        #[unsafe(method(stream:didOutputSampleBuffer:ofType:))]
        #[unsafe(method_family = none)]
        unsafe fn stream_didOutputSampleBuffer_ofType(
            &self,
            stream: &SCStream,
            sample: &CMSampleBuffer,
            kind: SCStreamOutputType,
        );
    }
);
extern_protocol!(
    /// Receives native stream lifecycle callbacks.
    ///
    /// # Safety
    /// Implementations must use the SDK callback ABI and keep callback state alive until capture stops.
    #[allow(clippy::missing_safety_doc)] // objc2's generated trait does not retain these docs for Clippy.
    pub unsafe trait SCStreamDelegate: NSObjectProtocol {
        /// # Safety
        /// The stream and error must be live native callback arguments for this delegate.
        #[optional]
        #[unsafe(method(stream:didStopWithError:))]
        #[unsafe(method_family = none)]
        unsafe fn stream_didStopWithError(&self, stream: &SCStream, error: &NSError);
        /// # Safety
        /// The stream must be a live native callback argument for this delegate.
        #[optional]
        #[unsafe(method(streamDidBecomeInactive:))]
        #[unsafe(method_family = none)]
        unsafe fn streamDidBecomeInactive(&self, stream: &SCStream);
    }
);

#[cfg(test)]
mod tests {
    use super::*;
    use objc2::{ClassType, runtime::AnyClass};

    #[test]
    fn runtime_loader_resolves_native_classes_and_frame_keys() {
        if !crate::plugins::screen::at_least(12, 3) {
            assert_eq!(load().unwrap_err().code, "UNSUPPORTED_FEATURE");
            return;
        }
        load().unwrap();
        assert_eq!(SCStream::class(), AnyClass::get(c"SCStream").unwrap());
        for name in [
            c"SCStreamFrameInfoStatus",
            c"SCStreamFrameInfoScaleFactor",
            c"SCStreamFrameInfoContentScale",
        ] {
            assert!(!frame_key(name).unwrap().is_empty());
        }
        assert!(frame_key(c"SolMissingFrameMetadata").is_err());
    }
}

//! Observe the native registry before taking its first snapshot. The menu worker
//! coalesces changes and rebuilds away from both the UI and render threads.
#[cfg(target_os = "macos")]
pub(super) struct Monitor(u64);

#[cfg(target_os = "macos")]
static CHANGES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

#[cfg(target_os = "macos")]
impl Monitor {
    pub fn new() -> Self {
        use objc2_core_foundation::{
            CFDictionary, CFNotificationCenter, CFNotificationName,
            CFNotificationSuspensionBehavior,
        };
        use std::ffi::c_void;
        unsafe extern "C-unwind" fn changed(
            _: *mut CFNotificationCenter,
            _: *mut c_void,
            _: *const CFNotificationName,
            _: *const c_void,
            _: *const CFDictionary,
        ) {
            CHANGES.fetch_add(1, std::sync::atomic::Ordering::Release);
        }
        for center in [
            CFNotificationCenter::distributed_center(),
            CFNotificationCenter::local_center(),
        ]
        .into_iter()
        .flatten()
        {
            // SAFETY: observer identity and callback are process-lifetime; the
            // callback never dereferences its arguments or enters the renderer.
            unsafe {
                center.add_observer(
                    (&raw const CHANGES).cast(),
                    Some(changed),
                    Some(objc2_core_text::kCTFontManagerRegisteredFontsChangedNotification),
                    std::ptr::null(),
                    CFNotificationSuspensionBehavior::Coalesce,
                );
            }
        }
        Self(0)
    }

    pub fn changed(&mut self) -> bool {
        let next = CHANGES.load(std::sync::atomic::Ordering::Acquire);
        std::mem::replace(&mut self.0, next) != next
    }
}

#[cfg(windows)]
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWriteCreateFactory, IDWriteFactory, IDWriteFontCollection,
};

#[cfg(windows)]
pub(super) struct Monitor {
    factory: Option<IDWriteFactory>,
    collection: Option<IDWriteFontCollection>,
}

#[cfg(windows)]
impl Monitor {
    pub fn new() -> Self {
        // SAFETY: DirectWrite creates a free-threaded shared COM factory.
        let factory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED) }.ok();
        let mut monitor = Self {
            factory,
            collection: None,
        };
        monitor.changed();
        monitor
    }

    pub fn changed(&mut self) -> bool {
        let Some(factory) = &self.factory else {
            return false;
        };
        let mut collection = None;
        // SAFETY: the output lives through the call. Forcing DirectWrite's cache
        // check also updates the shared factory used by fontique's next snapshot.
        if unsafe { factory.GetSystemFontCollection(&mut collection, true) }.is_err() {
            return false;
        }
        let changed = collection != self.collection;
        self.collection = collection;
        changed
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
pub(super) struct Monitor;
#[cfg(not(any(windows, target_os = "macos")))]
impl Monitor {
    pub fn new() -> Self {
        Self
    }
    pub fn changed(&mut self) -> bool {
        false
    }
}

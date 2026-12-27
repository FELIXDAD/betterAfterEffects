//! Quitting BAE from outside its menus on macOS: the Dock, the app switcher, logging out.
//!
//! `NSApplication` asks its delegate's `applicationShouldTerminate:` first and ends the
//! process where there is none. winit 0.30's delegate has none, so nobody was asked about
//! unsaved changes; [`install`] adds it, as [`super::open_documents`] does with opening
//! projects. With nothing to ask about macOS goes on at once (an answer that waits would
//! hold up logging out), otherwise BAE stays and quits as with ⌘Q.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use objc2::ffi::NSUInteger;
use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
use objc2::sel;

use super::open_documents::{WINIT_DELEGATE, add_method};

const TERMINATE_CANCEL: NSUInteger = 0;
const TERMINATE_NOW: NSUInteger = 1;

/// Quits as the menu does. Set once by [`install`]; a `Mutex` so a test can swap it.
static ASK: Mutex<Option<Box<dyn Fn() + Send>>> = Mutex::new(None);
/// Whether there is something quitting would ask about, or that is still at work.
static HELD: AtomicBool = AtomicBool::new(false);
/// macOS ends the process: nothing runs after the event loop.
static ENDS: AtomicBool = AtomicBool::new(false);

/// `ask` is called where BAE may not just be ended. Call it when
/// [`super::open_documents::install`] is called.
pub fn install(ask: impl Fn() + Send + 'static) {
    *ASK.lock().unwrap() = Some(Box::new(ask));
    if !AnyClass::get(WINIT_DELEGATE).is_some_and(add) {
        tracing::warn!("quitting from the Dock asks about nothing: no winit app delegate class");
    }
}

/// Says whether BAE may be ended without a question from now on.
pub fn hold(held: bool) {
    HELD.store(held, Relaxed);
}

/// Whether the process ends with the event loop.
pub fn ends() -> bool {
    ENDS.load(Relaxed)
}

fn add(class: &AnyClass) -> bool {
    let imp = should_terminate as unsafe extern "C-unwind" fn(_, _, _) -> _;
    // SAFETY: the signature the type string says: an unsigned long of self, _cmd and one
    // object, as AppKit calls it.
    unsafe {
        let imp: Imp = std::mem::transmute::<
            unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject) -> NSUInteger,
            Imp,
        >(imp);
        add_method(class, sel!(applicationShouldTerminate:), imp, c"Q@:@")
    }
}

/// The added method. Runs on the main thread, called by AppKit.
unsafe extern "C-unwind" fn should_terminate(
    _this: *mut AnyObject,
    _cmd: Sel,
    _application: *mut AnyObject,
) -> NSUInteger {
    if HELD.load(Relaxed)
        && let Some(ask) = ASK.lock().unwrap().as_ref()
    {
        ask();
        return TERMINATE_CANCEL;
    }
    ENDS.store(true, Relaxed);
    TERMINATE_NOW
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use objc2::rc::Retained;
    use objc2::runtime::{ClassBuilder, NSObject};
    use objc2::{ClassType as _, msg_send};

    use super::*;

    #[test]
    fn macos_ends_bae_only_when_there_is_nothing_to_ask() {
        let class = ClassBuilder::new(c"BaeQuitTestDelegate", NSObject::class())
            .expect("test class name is unique")
            .register();
        assert!(add(class));
        assert!(!add(class), "a second add is refused");
        let (tx, rx) = mpsc::channel();
        *ASK.lock().unwrap() = Some(Box::new(move || tx.send(()).unwrap()));
        // SAFETY: a plain NSObject subclass; `new` returns an owned instance.
        let delegate: Retained<NSObject> = unsafe { msg_send![class, new] };
        let asked = || -> NSUInteger {
            // SAFETY: the method was added above with this signature.
            unsafe {
                msg_send![&*delegate, applicationShouldTerminate: std::ptr::null_mut::<AnyObject>()]
            }
        };

        hold(true);
        assert_eq!(asked(), TERMINATE_CANCEL);
        assert!(rx.try_recv().is_ok() && !ends());
        hold(false);
        assert_eq!(asked(), TERMINATE_NOW);
        assert!(rx.try_recv().is_err() && ends());
    }
}

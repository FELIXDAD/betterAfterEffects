//! What BAE draws over a CEP panel's page (a menu, a dialog, a floating panel) is seen and
//! clicked through the page: the system's WebView lies above everything BAE draws, so these
//! parts are cut out of it. While a modal dialog is open the page shows, and takes nothing.

/// Cuts `holes` out of the page and lets it take clicks and keys unless it is `inert`.
/// `size` and `holes` (`[x, y, width, height]` from the page's corner at the top left) are
/// in pixels on Windows, in points on macOS.
pub fn apply(webview: &wry::WebView, size: [f64; 2], holes: &[[f64; 4]], inert: bool) {
    platform::apply(webview, size, holes, inert);
}

/// The page is about to go.
pub fn forget(webview: &wry::WebView) {
    platform::forget(webview);
}

#[cfg(windows)]
mod platform {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Gdi::{
        CombineRgn, CreateRectRgn, DeleteObject, RGN_DIFF, SetWindowRgn,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, IsWindowEnabled};
    use windows::Win32::UI::WindowsAndMessaging::{GA_ROOT, GetAncestor, GetForegroundWindow};
    use wry::WebViewExtWindows as _;

    pub fn apply(webview: &wry::WebView, size: [f64; 2], holes: &[[f64; 4]], inert: bool) {
        // The page's own window, a child of BAE's.
        let window = HWND(webview.hwnd().0);
        // SAFETY: a live window of this thread; a region belongs to the window once it is
        // set, the others are deleted here.
        unsafe {
            let region = (!holes.is_empty()).then(|| {
                let whole = CreateRectRgn(0, 0, size[0].ceil() as i32, size[1].ceil() as i32);
                for [x, y, w, h] in holes {
                    // (Whole pixels, and none of the page's at the edge of what is over it.)
                    let hole = CreateRectRgn(
                        x.floor() as i32,
                        y.floor() as i32,
                        (x + w).ceil() as i32,
                        (y + h).ceil() as i32,
                    );
                    CombineRgn(Some(whole), Some(whole), Some(hole), RGN_DIFF);
                    let _ = DeleteObject(hole.into());
                }
                whole
            });
            SetWindowRgn(window, region, true);
            if IsWindowEnabled(window).as_bool() == inert {
                let _ = EnableWindow(window, !inert);
                // What is typed now is the dialog's, if that is in this window.
                if inert && GetForegroundWindow() == GetAncestor(window, GA_ROOT) {
                    let _ = webview.focus_parent();
                }
            }
        }
    }

    pub fn forget(_: &wry::WebView) {}
}

#[cfg(target_os = "macos")]
mod platform {
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::sync::Once;

    use objc2::rc::Retained;
    use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
    use objc2::{class, ffi, msg_send, sel};
    use objc2_foundation::{NSPoint, NSRect, NSSize};
    use wry::WebViewExtMacOS as _;

    /// Where a page is not.
    #[derive(Clone, Default, PartialEq)]
    struct Not {
        holes: Vec<NSRect>,
        inert: bool,
    }

    thread_local! {
        /// Of the pages' views, by their addresses: those that are not whole.
        static NOT: RefCell<HashMap<usize, Not>> = RefCell::default();
    }

    fn rect([x, y, w, h]: [f64; 4]) -> NSRect {
        NSRect::new(NSPoint::new(x, y), NSSize::new(w, h))
    }

    /// Whether `view` takes nothing at `at` (from its corner at the top left).
    fn nothing(view: &AnyObject, at: NSPoint) -> bool {
        NOT.with_borrow(|not| {
            let not = not.get(&std::ptr::from_ref(view).addr());
            not.is_some_and(|not| {
                let within = |h: &NSRect| {
                    (h.origin.x..h.origin.x + h.size.width).contains(&at.x)
                        && (h.origin.y..h.origin.y + h.size.height).contains(&at.y)
                };
                not.inert || not.holes.iter().any(within)
            })
        })
    }

    /// `-[NSView hitTest:]`: where the page is not, what is under it is asked.
    unsafe extern "C-unwind" fn hit_test(view: &AnyObject, _: Sel, at: NSPoint) -> *mut AnyObject {
        // SAFETY: a WKWebView of wry's, asked by AppKit on the main thread.
        unsafe {
            let around: *mut AnyObject = msg_send![view, superview];
            let own: NSPoint = msg_send![view, convertPoint: at, fromView: around];
            match nothing(view, own) {
                true => std::ptr::null_mut(),
                false => msg_send![super(view, class!(WKWebView)), hitTest: at],
            }
        }
    }

    /// `-[NSResponder mouseMoved:]`: the page would follow the pointer under what is over it.
    unsafe extern "C-unwind" fn mouse_moved(view: &AnyObject, _: Sel, event: *mut AnyObject) {
        // SAFETY: as above, with an event of the pointer.
        unsafe {
            let at: NSPoint = msg_send![event, locationInWindow];
            let window: *const AnyObject = std::ptr::null();
            let own: NSPoint = msg_send![view, convertPoint: at, fromView: window];
            if !nothing(view, own) {
                let _: () = msg_send![super(view, class!(WKWebView)), mouseMoved: event];
            }
        }
    }

    /// wry's class of WebViews has neither method of its own: it gets the two above.
    fn teach(view: &AnyObject) {
        static ONCE: Once = Once::new();
        ONCE.call_once(|| {
            let general = class!(WKWebView);
            // (The view's class may be one that the system made to observe it.)
            let mut own: &AnyClass = view.class();
            while let Some(up) = own.superclass().filter(|up| *up != general) {
                own = up;
            }
            // SAFETY: the functions take and give what the methods they stand in for do.
            unsafe {
                let methods: [(Sel, Imp); 2] = [
                    (
                        sel!(hitTest:),
                        std::mem::transmute::<
                            unsafe extern "C-unwind" fn(&AnyObject, Sel, NSPoint) -> *mut AnyObject,
                            Imp,
                        >(hit_test),
                    ),
                    (
                        sel!(mouseMoved:),
                        std::mem::transmute::<
                            unsafe extern "C-unwind" fn(&AnyObject, Sel, *mut AnyObject),
                            Imp,
                        >(mouse_moved),
                    ),
                ];
                for (name, method) in methods {
                    let types = general
                        .instance_method(name)
                        .map(|m| ffi::method_getTypeEncoding(m));
                    let class = std::ptr::from_ref(own).cast_mut();
                    if !types
                        .is_some_and(|t| ffi::class_addMethod(class, name, method, t).as_bool())
                    {
                        tracing::warn!("CEP panels take clicks through what is over them");
                    }
                }
            }
        });
    }

    fn view(webview: &wry::WebView) -> Retained<AnyObject> {
        // SAFETY: every Objective-C object is one.
        unsafe { Retained::cast_unchecked(webview.webview()) }
    }

    pub fn apply(webview: &wry::WebView, size: [f64; 2], holes: &[[f64; 4]], inert: bool) {
        let view = view(webview);
        teach(&view);
        let key = Retained::as_ptr(&view).addr();
        let now = Not {
            holes: holes.iter().copied().map(rect).collect(),
            inert,
        };
        let before = NOT.with_borrow_mut(|not| match now == Not::default() {
            true => not.remove(&key),
            false => not.insert(key, now),
        });
        // SAFETY: a live view and its layers, on the main thread.
        unsafe {
            let _: () = msg_send![&*view, setWantsLayer: true];
            let layer: *mut AnyObject = msg_send![&*view, layer];
            let mask: Option<Retained<AnyObject>> = (!holes.is_empty()).then(|| {
                let mask: Retained<AnyObject> = msg_send![class!(CALayer), layer];
                let _: () = msg_send![&*mask, setFrame: rect([0.0, 0.0, size[0], size[1]])];
                let black: Retained<AnyObject> = msg_send![class!(NSColor), blackColor];
                let black: *mut std::ffi::c_void = msg_send![&*black, CGColor];
                for part in crate::cep::without(size, holes) {
                    let shown: Retained<AnyObject> = msg_send![class!(CALayer), layer];
                    let _: () = msg_send![&*shown, setFrame: rect(part)];
                    let _: () = msg_send![&*shown, setBackgroundColor: black.cast::<Color>()];
                    let _: () = msg_send![&*mask, addSublayer: &*shown];
                }
                mask
            });
            let _: () = msg_send![layer, setMask: mask.as_deref()];
            // What is typed now is the dialog's, if that is in this window.
            let window: *mut AnyObject = msg_send![&*view, window];
            if inert && !before.is_some_and(|b| b.inert) && !window.is_null() {
                let front: bool = msg_send![window, isKeyWindow];
                if front {
                    let _ = webview.focus_parent();
                }
            }
        }
    }

    /// `CGColor`, as the messages about it name it.
    #[repr(C)]
    struct Color {
        _private: [u8; 0],
    }
    // SAFETY: the name of the type behind a `CGColorRef`.
    unsafe impl objc2::RefEncode for Color {
        const ENCODING_REF: objc2::Encoding =
            objc2::Encoding::Pointer(&objc2::Encoding::Struct("CGColor", &[]));
    }

    pub fn forget(webview: &wry::WebView) {
        let key = Retained::as_ptr(&view(webview)).addr();
        NOT.with_borrow_mut(|not| not.remove(&key));
    }
}

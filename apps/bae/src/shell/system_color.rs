//! Preferences ▸ Appearance ▸ Use System Color Picker: the system's colour
//! picker for every colour swatch (`bae_ui::color_picker::SystemPicker`):
//! the shared colour panel on macOS (no OK: changes preview, closing it
//! commits), the colour dialog on Windows (modal, OK or Cancel).

use std::sync::{Arc, OnceLock};

use bae_ui::color_picker::SystemPicker;

/// The system picker, where there is one.
pub(crate) fn picker() -> Option<Arc<dyn SystemPicker>> {
    static PICKER: OnceLock<Option<Arc<dyn SystemPicker>>> = OnceLock::new();
    PICKER
        .get_or_init(|| {
            #[cfg(target_os = "macos")]
            return Some(Arc::new(mac::Panel) as Arc<dyn SystemPicker>);
            #[cfg(windows)]
            return Some(Arc::new(win::Dialog::default()) as Arc<dyn SystemPicker>);
            #[cfg(not(any(target_os = "macos", windows)))]
            None
        })
        .clone()
}

#[cfg(target_os = "macos")]
mod mac {
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    use objc2_foundation::NSString;

    /// `NSColorPanel`'s shared panel (egui runs on the main thread).
    pub(super) struct Panel;

    fn shared() -> Option<Retained<AnyObject>> {
        // AppKit throws anywhere else, which ends the process (tests run the
        // interface on a thread of their own).
        // SAFETY: only asks about the calling thread.
        if unsafe { libc::pthread_main_np() } == 0 {
            return None;
        }
        // SAFETY: a class method returning the shared panel, called on the
        // main thread.
        unsafe { msg_send![class!(NSColorPanel), sharedColorPanel] }
    }

    impl bae_ui::color_picker::SystemPicker for Panel {
        fn open(&self, rgb: [f64; 3], title: &str) {
            let Some(panel) = shared() else { return };
            // SAFETY: NSColor / NSColorPanel messages with their documented
            // argument types, on the main thread.
            unsafe {
                let color: Option<Retained<AnyObject>> = msg_send![
                    class!(NSColor),
                    colorWithSRGBRed: rgb[0],
                    green: rgb[1],
                    blue: rgb[2],
                    alpha: 1.0_f64
                ];
                let _: () = msg_send![&*panel, setShowsAlpha: false];
                if let Some(color) = color {
                    let _: () = msg_send![&*panel, setColor: &*color];
                }
                let _: () = msg_send![&*panel, setTitle: &*NSString::from_str(title)];
                let _: () = msg_send![&*panel, orderFront: None::<&AnyObject>];
            }
        }

        fn poll(&self) -> ([f64; 3], bool) {
            let Some(panel) = shared() else {
                return ([0.0; 3], false);
            };
            // SAFETY: as in `open`; the colour is converted to sRGB before its
            // components are read.
            unsafe {
                let open: bool = msg_send![&*panel, isVisible];
                let color: Option<Retained<AnyObject>> = msg_send![&*panel, color];
                let space: Option<Retained<AnyObject>> =
                    msg_send![class!(NSColorSpace), sRGBColorSpace];
                let srgb: Option<Retained<AnyObject>> = match (&color, &space) {
                    (Some(c), Some(s)) => msg_send![&**c, colorUsingColorSpace: &**s],
                    _ => None,
                };
                let Some(c) = srgb else {
                    return ([0.0; 3], open);
                };
                let r: f64 = msg_send![&*c, redComponent];
                let g: f64 = msg_send![&*c, greenComponent];
                let b: f64 = msg_send![&*c, blueComponent];
                ([r, g, b], open)
            }
        }
    }
}

#[cfg(windows)]
mod win {
    use std::sync::Mutex;

    use windows::Win32::Foundation::COLORREF;
    use windows::Win32::UI::Controls::Dialogs::{
        CC_FULLOPEN, CC_RGBINIT, CHOOSECOLORW, ChooseColorW,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow;

    /// The colour dialog: modal, so it has finished by the first poll.
    #[derive(Default)]
    pub(super) struct Dialog {
        result: Mutex<[f64; 3]>,
        /// The dialog's custom colours, kept for the session (as Windows
        /// apps do).
        custom: Mutex<[COLORREF; 16]>,
    }

    impl bae_ui::color_picker::SystemPicker for Dialog {
        fn open(&self, rgb: [f64; 3], _title: &str) {
            let byte = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
            let mut custom = self.custom.lock().unwrap();
            let mut dialog = CHOOSECOLORW {
                lStructSize: size_of::<CHOOSECOLORW>() as u32,
                // SAFETY: no arguments; the window of this thread, if any.
                hwndOwner: unsafe { GetActiveWindow() },
                rgbResult: COLORREF(byte(rgb[0]) | byte(rgb[1]) << 8 | byte(rgb[2]) << 16),
                lpCustColors: custom.as_mut_ptr(),
                Flags: CC_RGBINIT | CC_FULLOPEN,
                ..Default::default()
            };
            // SAFETY: a filled-in CHOOSECOLORW whose custom colours outlive
            // the (modal) call.
            let chosen = unsafe { ChooseColorW(&mut dialog) }.as_bool();
            let channel = |shift: u32| f64::from((dialog.rgbResult.0 >> shift) & 0xff) / 255.0;
            *self.result.lock().unwrap() = if chosen {
                [channel(0), channel(8), channel(16)]
            } else {
                rgb
            };
        }

        fn poll(&self) -> ([f64; 3], bool) {
            (*self.result.lock().unwrap(), false)
        }
    }
}

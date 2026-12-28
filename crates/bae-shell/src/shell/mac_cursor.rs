//! The pointer shapes of BAE's own on macOS ([`bae_ui::cursor`]).
//!
//! winit's own pictures for the pointer have one pixel to a point: on a Retina
//! display they are twice as large, or blurred. Here the pointer has a picture for
//! each kind of display, and the system takes the one that fits, also where the
//! pointer is made larger in System Settings.
//!
//! winit's view says which pointer it wants in `resetCursorRects`. [`show`] puts
//! ours before that (winit replaces `sendEvent:` on `NSApplication` the same way),
//! for one window at a time: there is one pointer.

use std::cell::RefCell;
use std::ffi::c_void;
use std::sync::{Arc, OnceLock};

use egui::CustomCursorImage;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
use objc2::{class, msg_send, sel};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};
use winit::raw_window_handle::{HasWindowHandle as _, RawWindowHandle};
use winit::window::Window;

/// Pixels to a point the pictures are made with.
const SCALES: [f32; 4] = [1.0, 2.0, 4.0, 8.0];
/// Pointers kept.
const KEPT: usize = 32;

type Reset = unsafe extern "C-unwind" fn(*mut AnyObject, Sel);
/// winit's `resetCursorRects`.
static WINITS: OnceLock<Reset> = OnceLock::new();

#[derive(Default)]
struct State {
    /// The pointer shown, and the view it is shown in.
    shown: Option<(*const AnyObject, Retained<AnyObject>)>,
    /// By the picture each was made of.
    kept: Vec<(Arc<[u8]>, Retained<AnyObject>)>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::default();
}

/// Shows `picture` as the pointer over `window` from now on; `None`: what winit
/// was told. `scale` is what the picture was made with, in pixels to a point.
pub fn show(window: &Window, picture: Option<&CustomCursorImage>, scale: f32) {
    let Some(view) = view_of(window) else { return };
    STATE.with_borrow_mut(|state| {
        let ours = state.shown.as_ref().filter(|(v, _)| std::ptr::eq(*v, view));
        let Some(picture) = picture else {
            if ours.is_some() {
                state.shown = None;
                reset(view);
            }
            return;
        };
        let found = state
            .kept
            .iter()
            .find(|(p, _)| Arc::ptr_eq(p, &picture.rgba));
        let cursor = match found {
            Some((_, cursor)) => cursor.clone(),
            None => {
                let Some(cursor) = cursor(picture, scale) else {
                    return;
                };
                if state.kept.len() >= KEPT {
                    state.kept.remove(0);
                }
                state.kept.push((picture.rgba.clone(), cursor.clone()));
                cursor
            }
        };
        if ours.is_some_and(|(_, c)| std::ptr::eq(&**c, &*cursor)) || !replaced(view) {
            return;
        }
        // At once: the system looks at the view's areas when it is idle.
        // SAFETY: `cursor` is an `NSCursor`; the event loop runs on the main thread.
        let () = unsafe { msg_send![&*cursor, set] };
        state.shown = Some((view.cast_const(), cursor));
        reset(view);
    });
}

fn view_of(window: &Window) -> Option<*mut AnyObject> {
    match window.window_handle().ok()?.as_raw() {
        RawWindowHandle::AppKit(handle) => Some(handle.ns_view.as_ptr().cast()),
        _ => None,
    }
}

/// The system asks `view` for its pointer again.
fn reset(view: *mut AnyObject) {
    // SAFETY: winit's view, alive as long as its window; on the main thread.
    unsafe {
        let window: *mut AnyObject = msg_send![view, window];
        if !window.is_null() {
            let () = msg_send![window, invalidateCursorRectsForView: view];
        }
    }
}

/// Puts [`reset_cursor_rects`] in the place of winit's, once; `false` if winit's
/// view has none.
fn replaced(view: *mut AnyObject) -> bool {
    if WINITS.get().is_some() {
        return true;
    }
    // SAFETY: a live object of the view's class.
    let class: &AnyClass = unsafe { &*view }.class();
    replace(class)
}

fn replace(class: &AnyClass) -> bool {
    let Some(method) = class.instance_method(sel!(resetCursorRects)) else {
        return false;
    };
    let ours: Reset = reset_cursor_rects;
    // SAFETY: both take the object and the selector, and give nothing back, as the
    // method is declared; it is the class's own (winit implements it).
    unsafe {
        let winits: Reset = std::mem::transmute::<Imp, Reset>(method.implementation());
        if WINITS.set(winits).is_ok() {
            method.set_implementation(std::mem::transmute::<Reset, Imp>(ours));
        }
    }
    true
}

/// Called by AppKit on the main thread.
unsafe extern "C-unwind" fn reset_cursor_rects(this: *mut AnyObject, cmd: Sel) {
    let ours = STATE.with(|state| {
        let state = state.try_borrow().ok()?;
        let (view, cursor) = state.shown.as_ref()?;
        std::ptr::eq(*view, this).then(|| cursor.clone())
    });
    match (ours, WINITS.get()) {
        // SAFETY: `this` is a view, and AppKit asks for its areas now.
        (Some(cursor), _) => unsafe {
            let all: NSRect = msg_send![this, bounds];
            let () = msg_send![this, addCursorRect: all, cursor: &*cursor];
        },
        // SAFETY: what AppKit would have called.
        (None, Some(winits)) => unsafe { winits(this, cmd) },
        (None, None) => {}
    }
}

/// An `NSCursor` with `picture` at every one of [`SCALES`].
fn cursor(picture: &CustomCursorImage, scale: f32) -> Option<Retained<AnyObject>> {
    let points = |p: &CustomCursorImage, scale: f32| {
        NSSize::new(
            f64::from(f32::from(p.size[0]) / scale),
            f64::from(f32::from(p.size[1]) / scale),
        )
    };
    let pictures = SCALES.map(|s| (bae_ui::cursor::at_scale(picture, s), s));
    let mut pictures: Vec<(CustomCursorImage, f32)> = pictures
        .into_iter()
        .filter_map(|(p, s)| Some((p?, s)))
        .collect();
    if pictures.is_empty() {
        pictures.push((picture.clone(), scale));
    }
    // The point that clicks is the same in each, the corner of its pixel as the system
    // counts; the room around it is not.
    let hot = |p: &CustomCursorImage, s: f32| {
        let at = |v: u16| f64::from(f32::from(v) / s);
        NSPoint::new(at(p.hotspot[0]), at(p.hotspot[1]))
    };
    let far = |f: &dyn Fn(NSPoint, NSSize) -> f64| {
        let all = pictures.iter().map(|(p, s)| f(hot(p, *s), points(p, *s)));
        all.fold(0.0, f64::max)
    };
    let left = far(&|h, _| h.x).ceil();
    let top = far(&|h, _| h.y).ceil();
    let size = NSSize::new(
        left + far(&|h, s| s.width - h.x).ceil(),
        top + far(&|h, s| s.height - h.y).ceil(),
    );
    // SAFETY: AppKit's classes with the arguments they are documented to take, on
    // the main thread; every object is released by its `Retained`.
    unsafe {
        let image: Retained<AnyObject> = {
            let new: *mut AnyObject = msg_send![class!(NSImage), alloc];
            Retained::from_raw(msg_send![new, initWithSize: size])?
        };
        for (p, s) in &pictures {
            let at = hot(p, *s);
            let place = [(left - at.x) as f32 * s, (top - at.y) as f32 * s];
            let rep = bitmap(p, *s, size, place.map(|v| v.round() as usize))?;
            let () = msg_send![&*image, addRepresentation: &*rep];
        }
        let new: *mut AnyObject = msg_send![class!(NSCursor), alloc];
        let at = NSPoint::new(left, top);
        Retained::from_raw(msg_send![new, initWithImage: &*image, hotSpot: at])
    }
}

/// `picture`, of `scale` pixels to a point, `at` in a bitmap of `size` points.
fn bitmap(
    picture: &CustomCursorImage,
    scale: f32,
    size: NSSize,
    at: [usize; 2],
) -> Option<Retained<AnyObject>> {
    let w = (size.width as f32 * scale).round() as usize;
    let h = (size.height as f32 * scale).round() as usize;
    let space = NSString::from_str("NSDeviceRGBColorSpace");
    let none: *mut *mut u8 = std::ptr::null_mut();
    // SAFETY: as documented: the bitmap makes room for `4 * w * h` bytes itself, and
    // they are written while it is alive.
    unsafe {
        let new: *mut AnyObject = msg_send![class!(NSBitmapImageRep), alloc];
        let rep: Retained<AnyObject> = Retained::from_raw(msg_send![
            new,
            initWithBitmapDataPlanes: none,
            pixelsWide: w as isize,
            pixelsHigh: h as isize,
            bitsPerSample: 8isize,
            samplesPerPixel: 4isize,
            hasAlpha: true,
            isPlanar: false,
            colorSpaceName: &*space,
            bytesPerRow: (4 * w) as isize,
            bitsPerPixel: 32isize
        ])?;
        let data: *mut u8 = msg_send![&*rep, bitmapData];
        if data.is_null() {
            return None;
        }
        data.cast::<c_void>().write_bytes(0, 4 * w * h);
        let bytes = std::slice::from_raw_parts_mut(data, 4 * w * h);
        let side = usize::from(picture.size[0]);
        for (i, pixel) in picture.rgba.as_chunks::<4>().0.iter().enumerate() {
            let (x, y) = (at[0] + i % side, at[1] + i / side);
            if x < w && y < h {
                let alpha = u16::from(pixel[3]);
                let to = &mut bytes[4 * (y * w + x)..][..4];
                // It wants the colours premultiplied.
                for (to, from) in to.iter_mut().zip(&pixel[..3]) {
                    *to = ((u16::from(*from) * alpha + 127) / 255) as u8;
                }
                to[3] = pixel[3];
            }
        }
        let () = msg_send![&*rep, setSize: size];
        Some(rep)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pointer is as large in points as it was drawn, with a picture for each
    /// kind of display, and clicks where the shape says.
    #[test]
    fn a_pointer_has_a_picture_for_every_display() {
        let ctx = egui::Context::default();
        ctx.set_pixels_per_point(2.0);
        let shape = bae_ui::cursor::Shape::Icon {
            icon: bae_ui::icons::Icon::Pen,
            hot: egui::vec2(2.0, 14.8),
            mark: None,
        };
        let pass = |_: usize| {
            ctx.run_ui(Default::default(), |ui| {
                bae_ui::cursor::set(ui.ctx(), shape);
            })
        };
        let mut out = pass(0);
        out.textures_delta.clear();
        let mut out = pass(1);
        out.textures_delta.clear();
        let picture = out.platform_output.cursor_image.expect("a picture");
        let made = cursor(&picture, 2.0).expect("a cursor");
        // SAFETY: getters of `NSCursor`, `NSImage` and `NSArray`.
        unsafe {
            let hot: NSPoint = msg_send![&*made, hotSpot];
            assert_eq!((hot.x, hot.y), (3.0, 16.0));
            let image: *mut AnyObject = msg_send![&*made, image];
            let size: NSSize = msg_send![image, size];
            assert!((18.0..26.0).contains(&size.width), "{size:?}");
            let reps: *mut AnyObject = msg_send![image, representations];
            let count: usize = msg_send![reps, count];
            assert_eq!(count, SCALES.len());
            for (i, scale) in SCALES.iter().enumerate() {
                let rep: *mut AnyObject = msg_send![reps, objectAtIndex: i];
                let wide: isize = msg_send![rep, pixelsWide];
                assert_eq!(wide as f64, size.width * f64::from(*scale));
            }
        }
    }

    #[test]
    fn only_the_view_with_our_pointer_shows_it() {
        use objc2::ClassType as _;
        use objc2::runtime::{ClassBuilder, NSObject};
        use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
        static ASKED: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "C-unwind" fn winits(_: *mut AnyObject, _: Sel) {
            ASKED.fetch_add(1, Relaxed);
        }
        let mut class = ClassBuilder::new(c"BaeCursorTestView", NSObject::class()).unwrap();
        // SAFETY: the signature of the method.
        unsafe {
            class.add_method(
                sel!(resetCursorRects),
                winits as unsafe extern "C-unwind" fn(_, _),
            )
        };
        let class = class.register();
        assert!(replace(class));
        // SAFETY: a plain object with the method added above.
        unsafe {
            let view: Retained<NSObject> = msg_send![class, new];
            let () = msg_send![&*view, resetCursorRects];
        }
        assert_eq!(ASKED.load(Relaxed), 1, "winit's pointer where none is ours");
    }
}

//! Where a window goes when the display's scale changes under it: where Windows
//! says, not where winit 0.30 works out, in two cases.
//!
//! - It is dragged over a DPI boundary. winit nudges its rectangle onto
//!   MonitorFromWindow, which can still be the source monitor during a move. That
//!   triggers a nested reverse DPI change and the window grows again on the next
//!   mouse move.
//! - It is maximized. winit keeps the size of its contents and adds the frame of
//!   the new scale: from 150 to 100 % the window ended before the screen did.

use std::cell::Cell;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    IsZoomed, SWP_NOMOVE, SWP_NOSIZE, WINDOWPOS, WM_DPICHANGED, WM_EXITSIZEMOVE, WM_MOVING,
    WM_NCDESTROY, WM_WINDOWPOSCHANGING,
};

const ID: usize = 3;

pub(super) fn watch(hwnd: HWND) {
    // SAFETY: installed on the owning thread of the live main window.
    if !unsafe { SetWindowSubclass(hwnd, Some(window_proc), ID, 0) }.as_bool() {
        tracing::warn!("could not install the window DPI handler");
    }
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    // WM_MOVING distinguishes a move from a resize in the same modal loop.
    thread_local! {
        static MOVING: Cell<Option<HWND>> = const { Cell::new(None) };
        static SUGGESTED: Cell<Option<RECT>> = const { Cell::new(None) };
    }
    // SAFETY: Windows supplies the RECT and writable WINDOWPOS for these
    // synchronous messages. No pointer is retained across dispatch.
    unsafe {
        match message {
            WM_MOVING => MOVING.set(Some(hwnd)),
            WM_EXITSIZEMOVE | WM_NCDESTROY => {
                MOVING.set(None);
                if message == WM_NCDESTROY {
                    let _ = RemoveWindowSubclass(hwnd, Some(window_proc), ID);
                }
            }
            WM_DPICHANGED if MOVING.get() == Some(hwnd) || IsZoomed(hwnd).as_bool() => {
                // Let winit update its scale factor and notify egui. Use the
                // OS rectangle for the SetWindowPos it calls in turn.
                let previous = SUGGESTED.replace(Some(*(l.0 as *const RECT)));
                let result = DefSubclassProc(hwnd, message, w, l);
                SUGGESTED.set(previous);
                return result;
            }
            WM_WINDOWPOSCHANGING => {
                if let Some(rect) = SUGGESTED.get() {
                    apply_suggested(&mut *(l.0 as *mut WINDOWPOS), rect);
                }
            }
            _ => {}
        }
        DefSubclassProc(hwnd, message, w, l)
    }
}

fn apply_suggested(pos: &mut WINDOWPOS, rect: RECT) {
    if !pos.flags.contains(SWP_NOMOVE) && !pos.flags.contains(SWP_NOSIZE) {
        pos.x = rect.left;
        pos.y = rect.top;
        pos.cx = rect.right - rect.left;
        pos.cy = rect.bottom - rect.top;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dragging_from_200_to_150_percent_keeps_the_target_monitor() {
        // The screens meet at x=3840. The nudged window is back on the
        // right monitor, while the suggested one is mostly on the left.
        let mut pos = WINDOWPOS {
            x: 3276,
            y: 378,
            cx: 1128,
            cy: 829,
            ..Default::default()
        };
        let target = RECT {
            left: 3076,
            top: 378,
            right: 4201,
            bottom: 1203,
        };
        apply_suggested(&mut pos, target);
        assert_eq!((pos.x, pos.y, pos.cx, pos.cy), (3076, 378, 1125, 825));
    }

    #[test]
    fn leaves_move_only_and_resize_only_requests_alone() {
        let target = RECT {
            left: -1100,
            top: 10,
            right: 25,
            bottom: 835,
        };
        for flags in [SWP_NOMOVE, SWP_NOSIZE, SWP_NOMOVE | SWP_NOSIZE] {
            let mut pos = WINDOWPOS {
                flags,
                ..Default::default()
            };
            apply_suggested(&mut pos, target);
            assert_eq!((pos.x, pos.y, pos.cx, pos.cy), (0, 0, 0, 0));
        }
    }
}

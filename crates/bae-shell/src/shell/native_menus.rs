//! System menus for egui popups that do not fit in a floating panel window
//! ([`bae_ui::native_menu`]): shown after the frame in the popup's window,
//! the chosen line handed back to the popup.

use bae_ui::keymap::Keymap;
use bae_ui::native_menu::{Item, Request};

/// The menu ids of a popup's system menu lines: `ui.popup.<n>`.
pub const POPUP: &str = "ui.popup.";

/// Shows `request` in `window` at its place (`zoom`: logical pixels per
/// egui point), the menu bar's shortcuts beside its commands. Returns the
/// path of each line by its id number, and whether one was chosen (its
/// menu event follows).
pub fn show(
    window: &winit::window::Window,
    request: &Request,
    zoom: f32,
    keymap: &Keymap,
) -> (Vec<Vec<usize>>, bool) {
    let menu = muda::Submenu::new("", true);
    let mut paths = Vec::new();
    add(&menu, &request.items, &mut Vec::new(), &mut paths, keymap);
    let y = f64::from(request.at.y * zoom);
    #[cfg(target_os = "macos")]
    let y = from_view_bottom(window, y);
    let at = muda::dpi::Position::Logical(muda::dpi::LogicalPosition::new(
        f64::from(request.at.x * zoom),
        y,
    ));
    let chosen = popup(&menu, window, at);
    (paths, chosen)
}

fn add(
    menu: &muda::Submenu,
    items: &[Item],
    path: &mut Vec<usize>,
    paths: &mut Vec<Vec<usize>>,
    keymap: &Keymap,
) {
    for (i, item) in items.iter().enumerate() {
        path.push(i);
        let appended = match item {
            Item::Separator => menu.append(&muda::PredefinedMenuItem::separator()),
            Item::Submenu {
                label,
                enabled,
                items,
            } => {
                let sub = muda::Submenu::new(super::menu::native_text(label), *enabled);
                add(&sub, items, path, paths, keymap);
                menu.append(&sub)
            }
            Item::Action {
                label,
                enabled,
                checked,
                invocation,
                ..
            } => {
                let id = format!("{POPUP}{}", paths.len());
                paths.push(path.clone());
                let text = super::menu::native_text(label);
                let keys = invocation
                    .as_ref()
                    .and_then(|inv| super::menu::popup_accelerator(keymap, inv));
                match checked {
                    Some(on) => {
                        menu.append(&muda::CheckMenuItem::with_id(id, text, *enabled, *on, keys))
                    }
                    None => menu.append(&muda::MenuItem::with_id(id, text, *enabled, keys)),
                }
            }
        };
        path.pop();
        if let Err(e) = appended {
            tracing::warn!("popup menu line not added: {e}");
        }
    }
}

/// Shows `menu` as a context menu of `window` at `at`; whether a line was
/// chosen.
fn popup(menu: &muda::Submenu, window: &winit::window::Window, at: muda::dpi::Position) -> bool {
    use muda::ContextMenu as _;
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match window.window_handle().map(|h| h.as_raw()) {
        #[cfg(target_os = "macos")]
        // SAFETY: the window's own view, alive while the window is.
        Ok(RawWindowHandle::AppKit(h)) => unsafe {
            menu.show_context_menu_for_nsview(h.ns_view.as_ptr().cast_const(), Some(at))
        },
        #[cfg(windows)]
        // SAFETY: the window's own handle, alive while the window is.
        Ok(RawWindowHandle::Win32(h)) => unsafe {
            menu.show_context_menu_for_hwnd(h.hwnd.get(), Some(at))
        },
        _ => {
            let _ = (menu, at);
            false
        }
    }
}

/// macOS: muda reads a context menu's place as measured from the bottom of
/// the view (an unflipped view); winit's view is flipped, measured from the
/// top. `y` from the top becomes what muda needs to put the menu there.
#[cfg(target_os = "macos")]
fn from_view_bottom(window: &winit::window::Window, y: f64) -> f64 {
    use objc2::{msg_send, runtime::AnyObject};
    use objc2_foundation::NSRect;
    use winit::raw_window_handle::{HasWindowHandle as _, RawWindowHandle};
    let Ok(RawWindowHandle::AppKit(h)) = window.window_handle().map(|h| h.as_raw()) else {
        return y;
    };
    let view = h.ns_view.as_ptr().cast::<AnyObject>();
    // SAFETY: the window's own view, alive while the window is.
    unsafe {
        let flipped: bool = msg_send![view, isFlipped];
        let frame: NSRect = msg_send![view, frame];
        if flipped { frame.size.height - y } else { y }
    }
}

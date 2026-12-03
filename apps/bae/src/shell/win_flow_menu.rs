//! The composition flowchart's modeless Windows popup. Win32 measures the
//! translated items and places the popup in the monitor work area.
use std::cell::Cell;

use bae_ui_motion::{FlowMenuRequest, SystemFlowMenu};
use egui::Context;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, Result};
use winit::window::Window;

pub(super) struct FlowMenu {
    owner: Option<HWND>,
    active: Option<Box<Popup>>,
}

impl FlowMenu {
    pub(super) fn install(window: &Window, ctx: &Context) -> Self {
        let owner = super::dialogs::hwnd(window);
        if owner.is_some() {
            ctx.add_plugin(SystemFlowMenu::default());
        }
        Self {
            owner,
            active: None,
        }
    }

    pub(super) fn sync(&mut self, ctx: &Context) {
        let Some(hwnd) = self.owner else { return };
        let plugin = ctx.plugin::<SystemFlowMenu>();
        let request = plugin.lock().request.take();
        match (request, &self.active) {
            (None, Some(popup)) if popup.visible.get() => {
                // EndMenu posts the cancellation. Keep HMENU alive until
                // WM_UNINITMENUPOPUP confirms that Windows released the popup.
                // SAFETY: this HWND's UI thread still owns the visible menu.
                unsafe {
                    let _ = EndMenu();
                }
            }
            (None, _) => self.active = None,
            (Some(request), None) => match Popup::show(hwnd, ctx, request) {
                Ok(popup) => self.active = Some(popup),
                Err(error) => {
                    tracing::warn!("using embedded flowchart menu: {error}");
                    plugin.lock().unavailable = true;
                    ctx.request_repaint();
                }
            },
            _ => {}
        }
    }
}

struct Popup {
    owner: HWND,
    menu: HMENU,
    ctx: Context,
    visible: Cell<bool>,
}

impl Popup {
    fn show(owner: HWND, ctx: &Context, request: FlowMenuRequest) -> Result<Box<Self>> {
        // SAFETY: called on the HWND's UI thread. The boxed listener has a
        // stable address until Drop removes the subclass and releases HMENU.
        unsafe {
            let menu = CreatePopupMenu()?;
            let popup = Box::new(Self {
                owner,
                menu,
                ctx: ctx.clone(),
                visible: Cell::new(false),
            });
            let info = MENUINFO {
                cbSize: size_of::<MENUINFO>() as u32,
                fMask: MIM_STYLE,
                dwStyle: MNS_MODELESS | MNS_NOTIFYBYPOS,
                ..Default::default()
            };
            SetMenuInfo(menu, &info)?;
            for (index, (label, checked, separator)) in request.rows.into_iter().enumerate() {
                let flags = if checked { MF_CHECKED } else { MF_UNCHECKED };
                AppendMenuW(menu, MF_STRING | flags, index + 1, &HSTRING::from(label))?;
                if separator {
                    AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null())?;
                }
            }
            let data = (&*popup as *const Self) as usize;
            SetWindowSubclass(owner, Some(menu_event), menu.0 as usize, data).ok()?;

            let scale = ctx.pixels_per_point();
            let button = request.button.center();
            let mut point = POINT {
                x: (button.x * scale).round() as i32,
                y: (button.y * scale).round() as i32 + scale.round() as i32,
            };
            ClientToScreen(owner, &mut point).ok()?;
            let monitor = MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            GetMonitorInfoW(monitor, &mut info).ok()?;
            let trailing = request.button.width() * 0.5 + request.right_overhang;
            // rcWork is half-open. An anchor exactly at its right edge may
            // select the adjacent display and move the whole menu onto it.
            let right = (point.x + (trailing * scale).round() as i32).min(info.rcWork.right - 1);
            popup.visible.set(true);
            if !TrackPopupMenu(
                menu,
                TPM_RIGHTALIGN | TPM_TOPALIGN | TPM_WORKAREA,
                right,
                point.y,
                None,
                owner,
                None,
            )
            .as_bool()
            {
                popup.visible.set(false);
                return Err(windows::core::Error::from_thread());
            }
            Ok(popup)
        }
    }
}

impl Drop for Popup {
    fn drop(&mut self) {
        // SAFETY: the HWND outlives this field, and the menu is private to it.
        unsafe {
            let _ = RemoveWindowSubclass(self.owner, Some(menu_event), self.menu.0 as usize);
            if self.visible.get() {
                let _ = EndMenu();
            }
            let _ = DestroyMenu(self.menu);
        }
    }
}

unsafe extern "system" fn menu_event(
    hwnd: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    data: usize,
) -> LRESULT {
    // SAFETY: only the installed subclass receives this listener. Match the
    // HMENU as the same owner also receives notifications from the menu bar.
    unsafe {
        let selected = match message {
            WM_MENUCOMMAND if l.0 as usize == id => {
                let command = GetMenuItemID(HMENU(id as *mut _), w.0 as i32);
                (1..=5).contains(&command).then(|| command as usize - 1)
            }
            WM_UNINITMENUPOPUP if w.0 == id => None,
            _ => return DefSubclassProc(hwnd, message, w, l),
        };
        let popup = &*(data as *const Popup);
        if message == WM_UNINITMENUPOPUP {
            popup.visible.set(false);
        }
        let plugin = popup.ctx.plugin::<SystemFlowMenu>();
        let mut state = plugin.lock();
        // Windows can notify dismissal before or after the selected command.
        if selected.is_some() || state.finished.is_none() {
            state.finished = Some(selected);
        }
        drop(state);
        popup.ctx.request_repaint();
        LRESULT(0)
    }
}

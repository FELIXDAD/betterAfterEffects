//! Paint the native top-level menu in the workbench palette. Windows still
//! measures and operates the menu, including its mnemonics and accessibility.
use bae_ui::theme::{self, color};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Controls::{
    DRAWITEMSTRUCT, ODS_DISABLED, ODS_GRAYED, ODS_HOTLIGHT, ODS_NOACCEL, ODS_SELECTED,
};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::*;

// Win32 menu-bar paint messages also handled by muda's Windows backend.
// Only the prefix through the item's position is needed.
const WM_UAHDRAWMENU: u32 = 0x91;
const WM_UAHDRAWMENUITEM: u32 = 0x92;

#[repr(C)]
struct MenuPaint {
    menu: HMENU,
    dc: HDC,
    flags: u32,
}
#[repr(C)]
struct ItemPaint {
    item: DRAWITEMSTRUCT,
    menu: MenuPaint,
    position: u32,
}

fn rgb(c: egui::Color32) -> COLORREF {
    COLORREF(u32::from_le_bytes([c.r(), c.g(), c.b(), 0]))
}

pub(super) fn attach(hwnd: HWND) {
    // SAFETY: the shell calls this on the owning thread with a live HWND.
    unsafe {
        if SetWindowSubclass(hwnd, Some(paint_menu), 1, 0).as_bool() {
            let _ = DrawMenuBar(hwnd);
        }
    }
}

pub(super) fn detach(hwnd: HWND) {
    // SAFETY: removal uses the same callback and ID as attachment.
    unsafe {
        let _ = RemoveWindowSubclass(hwnd, Some(paint_menu), 1);
    }
}

unsafe extern "system" fn paint_menu(
    hwnd: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    // SAFETY: Windows supplies these structures for the duration of its
    // synchronous menu paint. The callback owns no GDI objects or Rust pointers.
    unsafe {
        match message {
            WM_UAHDRAWMENU if l.0 != 0 => {
                let paint = &*(l.0 as *const MenuPaint);
                let mut bar = MENUBARINFO {
                    cbSize: size_of::<MENUBARINFO>() as u32,
                    ..Default::default()
                };
                let mut window = RECT::default();
                if GetMenuBarInfo(hwnd, OBJID_MENU, 0, &mut bar).is_ok()
                    && GetWindowRect(hwnd, &mut window).is_ok()
                {
                    let _ = OffsetRect(&mut bar.rcBar, -window.left, -window.top);
                    bar.rcBar.top -= 1;
                    fill(paint.dc, &bar.rcBar, color::PANEL);
                    return LRESULT(0);
                }
            }
            WM_UAHDRAWMENUITEM if l.0 != 0 => {
                let item = &*(l.0 as *const ItemPaint);
                let n = GetMenuStringW(item.menu.menu, item.position, None, MF_BYPOSITION);
                if n > 0 {
                    let mut label = vec![0; n as usize + 1];
                    let n = GetMenuStringW(
                        item.menu.menu,
                        item.position,
                        Some(&mut label),
                        MF_BYPOSITION,
                    );
                    if n > 0 {
                        let dc = item.menu.dc;
                        let state = item.item.itemState;
                        let disabled = state.0 & (ODS_DISABLED.0 | ODS_GRAYED.0) != 0;
                        let hot = state.0 & (ODS_HOTLIGHT.0 | ODS_SELECTED.0) != 0;
                        let text = if disabled {
                            color::TEXT_DISABLED
                        } else {
                            color::TEXT
                        };
                        let bg = if hot && !disabled {
                            color::BUTTON_ON
                        } else {
                            color::PANEL
                        };
                        let saved = SaveDC(dc);
                        if saved != 0 {
                            let mut rect = item.item.rcItem;
                            fill(dc, &rect, bg);
                            SetBkMode(dc, TRANSPARENT);
                            SetTextColor(
                                dc,
                                rgb(theme::adjust_text(
                                    text,
                                    theme::appearance(),
                                    theme::accessible_contrast(),
                                )),
                            );
                            let mut flags = DT_CENTER | DT_SINGLELINE | DT_VCENTER;
                            if state.0 & ODS_NOACCEL.0 != 0 {
                                flags |= DT_HIDEPREFIX;
                            }
                            DrawTextW(dc, &mut label[..n as usize], &mut rect, flags);
                            let _ = RestoreDC(dc, saved);
                            return LRESULT(0);
                        }
                    }
                }
            }
            WM_NCDESTROY => detach(hwnd),
            _ => {}
        }
        DefSubclassProc(hwnd, message, w, l)
    }
}

unsafe fn fill(dc: HDC, rect: &RECT, color: egui::Color32) {
    // SAFETY: the stock DC brush is borrowed; restore its previous color.
    unsafe {
        let previous = SetDCBrushColor(dc, rgb(theme::adjust(color, theme::appearance())));
        FillRect(dc, rect, HBRUSH(GetStockObject(DC_BRUSH).0));
        SetDCBrushColor(dc, previous);
    }
}

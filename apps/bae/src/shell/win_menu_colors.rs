//! Paint the native top-level menu in the workbench palette. Windows still
//! measures and operates the menu, including its mnemonics and accessibility.
use bae_ui::theme::{self, color};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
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
            WM_NCPAINT | WM_NCACTIVATE => {
                let result = DefSubclassProc(hwnd, message, w, l);
                fill_below_menu(hwnd);
                return result;
            }
            WM_DPICHANGED => {
                let result = DefSubclassProc(hwnd, message, w, l);
                // Its height is another one now: laid out and painted again,
                // with what is below it.
                let _ = DrawMenuBar(hwnd);
                return result;
            }
            WM_UAHDRAWMENU if l.0 != 0 => {
                let paint = &*(l.0 as *const MenuPaint);
                if let Some((mut bar, _)) = menu_bar(hwnd) {
                    bar.top -= 1;
                    fill(paint.dc, &bar, color::PANEL);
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
                            SetTextColor(dc, rgb(theme::shade_text(text)));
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

/// The menu bar, and the window's top left corner on the screen: the bar's
/// place is from there.
fn menu_bar(hwnd: HWND) -> Option<(RECT, POINT)> {
    let mut bar = MENUBARINFO {
        cbSize: size_of::<MENUBARINFO>() as u32,
        ..Default::default()
    };
    let mut window = RECT::default();
    // SAFETY: a live window and structures to fill.
    unsafe {
        GetMenuBarInfo(hwnd, OBJID_MENU, 0, &mut bar).ok()?;
        GetWindowRect(hwnd, &mut window).ok()?;
        let _ = OffsetRect(&mut bar.rcBar, -window.left, -window.top);
    }
    let corner = POINT {
        x: window.left,
        y: window.top,
    };
    Some((bar.rcBar, corner))
}

/// The rows between the menu bar and what the app draws: neither paints them,
/// so they kept a light line, or the feet of the letters of a menu bar that was
/// taller before the display's scale changed (#227).
fn fill_below_menu(hwnd: HWND) {
    let Some((bar, corner)) = menu_bar(hwnd) else {
        return;
    };
    let mut client = POINT::default();
    // SAFETY: a live window; its device context is given back.
    unsafe {
        if !ClientToScreen(hwnd, &mut client).as_bool() {
            return;
        }
        let gap = below_menu(bar, client.y - corner.y);
        if gap.bottom > gap.top {
            let dc = GetWindowDC(Some(hwnd));
            if !dc.is_invalid() {
                fill(dc, &gap, color::PANEL);
                ReleaseDC(Some(hwnd), dc);
            }
        }
    }
}

/// The rows from the bottom of the menu `bar` to `client_top`. A hidden menu
/// bar has no height, and nothing below it.
fn below_menu(bar: RECT, client_top: i32) -> RECT {
    let top = bar.bottom.min(client_top - 1);
    RECT {
        left: bar.left,
        top: if bar.bottom > bar.top {
            top
        } else {
            client_top
        },
        right: bar.right,
        bottom: client_top,
    }
}

unsafe fn fill(dc: HDC, rect: &RECT, color: egui::Color32) {
    // SAFETY: the stock DC brush is borrowed; restore its previous color.
    unsafe {
        let previous = SetDCBrushColor(dc, rgb(theme::shade(color)));
        FillRect(dc, rect, HBRUSH(GetStockObject(DC_BRUSH).0));
        SetDCBrushColor(dc, previous);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rows_below_the_menu_reach_the_app() {
        let bar = |top, bottom| RECT {
            left: 8,
            top,
            right: 1808,
            bottom,
        };
        let rows = |bar, client| {
            let gap = below_menu(bar, client);
            (gap.top, gap.bottom)
        };
        // Two rows; the bar ends where the app begins (the system's light
        // line is its last row); a hidden bar.
        assert_eq!(rows(bar(31, 50), 52), (50, 52));
        assert_eq!(rows(bar(31, 51), 51), (50, 51));
        assert_eq!(rows(bar(0, 0), 31), (31, 31));
    }
}

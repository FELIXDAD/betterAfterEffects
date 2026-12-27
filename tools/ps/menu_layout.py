"""Measure the native application menus in a local Photoshop 27.3.1 session."""
import ctypes as c
from ctypes import wintypes as wt

from measure import belongs, ink_bounds, user


def read_popup(hwnd, pid):
    """Read an already-open menu. No menu text, paths or document names are saved."""
    kind = c.create_unicode_buffer(64)
    user.GetClassNameW(hwnd, kind, len(kind))
    if (kind.value != "#32768" or not belongs(hwnd, pid)
            or not belongs(user.GetForegroundWindow(), pid)):
        raise ValueError("Expected a foreground Photoshop menu")
    menu = user.SendMessageW(hwnd, 0x01E1, 0, 0)  # MN_GETHMENU
    box = wt.RECT()
    if not menu or not user.GetWindowRect(hwnd, c.byref(box)):
        raise ValueError("Could not read menu")
    rows = []
    for index in range(user.GetMenuItemCount(menu)):
        state = user.GetMenuState(menu, index, 0x0400)  # MF_BYPOSITION
        branch = bool(user.GetSubMenu(menu, index))
        rect = wt.RECT()
        if state == -1 or not user.GetMenuItemRect(None, menu, index, c.byref(rect)):
            raise ValueError("Popup changed during measurement")
        # For MF_POPUP the high byte contains the child count, not MF_SEPARATOR.
        rows.append(dict(index=index, number=user.GetMenuItemID(menu, index),
                         sep=not branch and bool(state & 0x0800), sub=branch,
                         on=not bool(state & 3), checked=bool(state & 8),
                         rect=[rect.left, rect.top, rect.right, rect.bottom]))
    if not rows or not belongs(user.GetForegroundWindow(), pid):
        raise ValueError("Menu closed or lost focus")
    return dict(box=[box.left, box.top, box.right, box.bottom], items=rows)


def scale(values):
    return [round(v * 96 / 144, 2) for v in values]


def project_popup(capture, image, reviewed):
    """Pair measured rectangles with reviewed labels from the local menu inventory."""
    left, top, right, bottom = capture["box"]
    if (right - left, bottom - top) != image.size:
        raise ValueError("Capture and popup sizes differ")
    labels = iter(reviewed)
    controls = []
    ink = []
    for row in capture["items"]:
        x, y, end_x, end_y = row["rect"]
        rect = scale([x - left, y - top, end_x - x, end_y - y])
        region = (x - left, y - top, end_x - left, end_y - top)
        separator = row["sep"] and not row["sub"]
        item = dict(kind="Separator" if separator else "MenuItem", rect=rect)
        if not separator:
            info = next(labels)
            if row["number"] != (-1 if row["sub"] else info["command"]):
                raise ValueError("Native command and reviewed item differ")
            item.update(enabled=row["on"], checked=row["checked"])
            item.update({k: v for k, v in info.items() if k != "command"})
        controls.append(item)
        bounds = ink_bounds(image, region, 144, background=240, threshold=10)
        if bounds is not None:
            ink.append(dict(index=row["index"], rect=bounds))
    if next(labels, None) is not None:
        raise ValueError("Missing native rows")
    return dict(sizePx=list(image.size), size=scale(image.size),
                origin=scale([left, top]), controls=controls, ink=ink)

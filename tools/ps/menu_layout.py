"""Measure the native application menus in a local Photoshop 27.3.1 session."""
import ctypes as c
from ctypes import wintypes as wt

from PIL import Image, ImageChops

from measure import belongs, font_metric, ink_bounds, user


class ComboBoxInfo(c.Structure):
    _fields_ = [
        ("size", wt.DWORD), ("field", wt.RECT), ("button", wt.RECT),
        ("state", wt.DWORD), ("combo", wt.HWND), ("entry", wt.HWND), ("popup", wt.HWND),
    ]


def read_combo_popup(hwnd, pid):
    """Read a visible Photoshop dropdown without opening it or collecting its text."""
    info = ComboBoxInfo()
    info.size = c.sizeof(info)
    if (not belongs(user.GetForegroundWindow(), pid) or not belongs(hwnd, pid)
            or not user.GetComboBoxInfo(hwnd, c.byref(info))):
        raise ValueError("Expected a foreground Photoshop combo box")
    popup = info.popup
    field = wt.RECT()
    bounds = wt.RECT()
    if (not popup or not belongs(popup, pid) or not user.IsWindowVisible(popup)
            or not user.GetWindowRect(hwnd, c.byref(field))
            or not user.GetWindowRect(popup, c.byref(bounds))):
        raise ValueError("No visible dropdown")
    count = user.SendMessageW(hwnd, 0x146, 0, 0)  # CB_GETCOUNT
    index = user.SendMessageW(hwnd, 0x147, 0, 0)  # CB_GETCURSEL
    if count <= 0 or not -1 <= index < count:
        raise ValueError("Invalid dropdown selection")
    items = []
    for i in range(count):
        rc = wt.RECT()
        if user.SendMessageW(popup, 0x198, i, c.byref(rc)) == -1:  # LB_GETITEMRECT
            raise ValueError("Missing dropdown row")
        user.MapWindowPoints(popup, None, c.byref(rc), 2)
        items.append([rc.left - bounds.left, rc.top - bounds.top,
                      rc.right - bounds.left, rc.bottom - bounds.top])
    if (not belongs(user.GetForegroundWindow(), pid) or not user.IsWindowVisible(popup)
            or user.SendMessageW(hwnd, 0x147, 0, 0) != index
            or user.SendMessageW(hwnd, 0x146, 0, 0) != count):
        raise ValueError("Dropdown changed during measurement")
    return dict(box=[field.left, field.top, field.right, field.bottom],
                drop=[bounds.left, bounds.top, bounds.right, bounds.bottom],
                count=count, index=index, items=items, font=font_metric(popup))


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


def _highlight(image, box, color):
    """Follow the painted background across the selected row's native bounds."""
    x, y, end_x, end_y = box
    target = tuple(bytes.fromhex(color[1:]))
    band = image.crop((x, 0, end_x, image.height)).convert("RGB")

    def painted(line):
        strip = band.crop((0, line, band.width, line + 1))
        return any(rgb == target and n > 1 for n, rgb in strip.getcolors(band.width))

    start = (y + end_y) // 2
    if not painted(start):
        return None
    stop = start + 1
    while start > 1 and painted(start - 1):
        start -= 1
    while stop < band.height - 1 and painted(stop):
        stop += 1
    return scale([x, start, band.width, stop - start])


def project_combo_popup(capture, image, reviewed):
    """Measure every visible row, using None for a reviewed separator."""
    left, top, right, bottom = capture["drop"]
    if (right - left, bottom - top) != image.size:
        raise ValueError("Capture and dropdown sizes differ")
    count, selected = capture["count"], capture["index"]
    if count != len(capture["items"]) or not -1 <= selected < count:
        raise ValueError("Invalid dropdown row count or selection")
    controls, ink = [], []
    for index, (box, names) in enumerate(zip(capture["items"], reviewed, strict=True)):
        x, y, end_x, end_y = box
        if not (0 <= x < end_x <= image.width and 0 <= y < end_y <= image.height):
            raise ValueError(f"Dropdown row {index} needs another screenshot")
        row = image.crop(box).convert("RGB")
        background = max(row.getcolors(row.width * row.height))[1]
        delta = ImageChops.difference(row, Image.new("RGB", row.size, background))
        # The painted selection may cross a native row boundary at 150% DPI.
        # Exclude solid bands from the glyph bounds but retain separator lines.
        if names is not None:
            for line in range(row.height):
                strip = (0, line, row.width, line + 1)
                if row.crop(strip).getcolors(1):
                    delta.paste((0, 0, 0), strip)
        bounds = delta.point([255 if i >= 10 else 0 for i in range(256)] * 3).getbbox()
        if bounds:
            x0, y0, x1, y1 = bounds
            ink.append(dict(index=index, rect=scale([x+x0, y+y0, x1-x0, y1-y0])))
        item = dict(rect=scale([x, y, row.width, row.height]),
                    background="#%02X%02X%02X" % background)
        if names is None:
            if index == selected:
                raise ValueError("A separator cannot be selected")
            item["kind"] = "Separator"
        else:
            zh, en = names
            if not zh or not en:
                raise ValueError("Missing dropdown label")
            item.update(kind="ListItem", label=zh, en=en, selected=index == selected)
        controls.append(item)
    if selected >= 0:
        selected_row = controls[selected]
        color = selected_row["background"]
        if all(i == selected or row["background"] != color
               for i, row in enumerate(controls)):
            rect = _highlight(image, capture["items"][selected], color)
            if rect:
                selected_row["highlightRect"] = rect
    view = dict(sizePx=list(image.size), size=scale(image.size), originPx=[left, top],
                controls=controls, ink=ink)
    if capture.get("font"):
        height, face = capture["font"]
        view["font"] = dict(face=face, lfHeight=height, px=scale([abs(height)])[0])
    return view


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

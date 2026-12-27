"""Read visible Photoshop control geometry. Store raw trees and PNGs privately."""
import ctypes as c
import ctypes.wintypes as wt
import json
import sys
from pathlib import Path

from PIL import ImageChops, ImageGrab
from PIL.Image import Image

user = c.WinDLL("user32")
user.SetProcessDpiAwarenessContext(c.c_void_p(-4))


def belongs(window, pid):
    owner = wt.DWORD()
    user.GetWindowThreadProcessId(window, c.byref(owner))
    return owner.value == pid


def children(window, pid):
    handles = []

    @c.WINFUNCTYPE(wt.BOOL, wt.HWND, wt.LPARAM)
    def visit(h, _):
        if user.IsWindowVisible(h) and belongs(h, pid):
            handles.append(h)
        return True

    if window:
        user.EnumChildWindows(window, visit, 0)
    else:
        user.EnumWindows(visit, 0)
    return handles


def font_metric(h):
    handle = user.SendMessageW(h, 0x31, 0, 0)
    buf = c.create_string_buffer(92)  # LOGFONTW
    if handle and c.windll.gdi32.GetObjectW(handle, len(buf), buf):
        return [c.c_int32.from_buffer(buf).value, c.wstring_at(c.addressof(buf) + 28)]
    return None


def describe(h):
    buf = c.create_unicode_buffer(256)
    user.GetClassNameW(h, buf, len(buf))
    kind = buf.value
    rect = wt.RECT()
    if not user.GetWindowRect(h, c.byref(rect)):
        raise RuntimeError("Window closed during measurement")
    raw = [rect.left, rect.top, rect.right, rect.bottom]
    label, font = "", None
    if kind in ("Static", "Button", "Edit"):
        user.SendMessageW(h, 0x0D, len(buf), buf)
        label = buf.value
        font = font_metric(h)
    return dict(hwnd=h, kind=kind, r=raw, en=bool(user.IsWindowEnabled(h)),
                p=user.GetParent(h), text=label, font=font)


def capture(pid, root, raw, png):
    if not belongs(root, pid) or not belongs(user.GetForegroundWindow(), pid):
        raise RuntimeError("Wrong foreground window")
    if not any(describe(h)["kind"] == "Photoshop" for h in children(None, pid)):
        raise RuntimeError("Cannot identify Photoshop")
    rows = [describe(h) for h in [root] + children(root, pid)]
    image = ImageGrab.grab(tuple(rows[0]["r"]))
    if not belongs(user.GetForegroundWindow(), pid) or describe(root)["r"] != rows[0]["r"]:
        raise RuntimeError("Frame changed")
    raw.write_text(json.dumps(rows, ensure_ascii=False), encoding="utf-8")
    image.save(png)


def project(rows, image: Image, dpi, labels):
    """Use only reviewed labels. Never copy a window title or arbitrary control text."""
    left, top, right, bottom = rows[0]["r"]
    width, height = right-left, bottom-top
    if (width, height) != image.size:
        raise ValueError("Capture and control tree differ")

    def scale(px):
        return round(px * 96 / dpi, 2)

    controls = []
    for i, row in enumerate(rows[1:], 1):
        x, y, end_x, end_y = row["r"]
        if x >= right or y >= bottom or end_x <= left or end_y <= top:
            continue
        if row["kind"] in ("PSViewC", "OWL.Palette"):
            continue
        if x >= end_x or y >= end_y:
            continue
        rect = [x - left, y - top, end_x - x, end_y - y]
        child = dict(kind=row["kind"], label=labels.get(i), rect=list(map(scale, rect)),
                     enabled=row["en"])
        if row.get("font"):
            font_height, face = row["font"]
            child["font"] = dict(face=face, lfHeight=font_height, px=scale(abs(font_height)))
        controls.append(child)
    colors = sorted(image.convert("RGB").getcolors(min(width * height, 1 << 24)), reverse=True)
    return dict(sizePx=list(image.size), size=list(map(scale, image.size)), controls=controls,
                frequentColors=["#%02X%02X%02X" % rgb for count, rgb in colors[:7]])


def ink_bounds(image: Image, roi, dpi, *, background=50, threshold=10):
    """Find the visible extent of a reviewed control inside a clear margin."""
    left, top, right, bottom = roi
    if not (0 <= left < right <= image.width and 0 <= top < bottom <= image.height):
        raise ValueError(f"Region outside screenshot: {roi}")
    bands = image.crop(roi).convert("RGB").split()
    lut = [255 if abs(i - background) >= threshold else 0 for i in range(256)]
    r, g, b = [band.point(lut) for band in bands]
    bounds = ImageChops.lighter(r, ImageChops.lighter(g, b)).getbbox()
    if bounds is None:
        return None
    x, y, end_x, end_y = bounds
    return [round(n * 96 / dpi, 2) for n in (left+x, top+y, end_x-x, end_y-y)]


def slider_tracks(image: Image, dpi):
    """Locate the long gray slider tracks in the measured filter layouts."""
    import numpy as np

    pixels = np.asarray(image.convert("RGB"))
    gray = (pixels[:, :, 0] == pixels[:, :, 1]) & (pixels[:, :, 0] == pixels[:, :, 2])
    mask = gray & np.isin(pixels[:, :, 0], [71, 87])
    result = []
    rows = np.flatnonzero(mask.sum(axis=1) > 110)
    for band in np.split(rows, np.flatnonzero(np.diff(rows) > 1) + 1):
        if len(band) != round(5 * dpi / 144):
            continue
        xs = np.flatnonzero(mask[band].all(axis=0))
        # A thumb may hide part of the rail. Only bridge matching columns:
        # a nearby input border is also gray, but has a different row pattern.
        profiles = pixels[band[:, None], xs, 0]
        changed = np.any(profiles[:, 1:] != profiles[:, :-1], axis=0)
        breaks = (np.diff(xs) > 18) | changed
        for line in np.split(xs, np.flatnonzero(breaks) + 1):
            if len(line) <= 110:
                continue
            box = [int(line[0]), int(band[0]), int(line[-1]-line[0]+1), len(band)]
            colors = ["#%02X%02X%02X" % tuple(pixels[y, line[0]]) for y in band]
            result.append(dict(rect=[round(v * 96 / dpi, 2) for v in box],
                               colors=list(dict.fromkeys(colors))))
    return result


if __name__ == "__main__":
    _, process, hwnd, output, shot = sys.argv
    capture(int(process), int(hwnd), Path(output), Path(shot))

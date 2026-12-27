"""Extract visible Photoshop 27.3.1 preset panel geometry from reviewed 144 DPI crops."""
from measure import ink_bounds
from menu_layout import scale


def _flat(box, image, shade):
    region = image.crop(box)
    if region.getextrema() != ((shade, shade),) * 3:
        raise ValueError(f"Unexpected panel boundary at {box}")


def measure_presets(image, panel, groups):
    """Measure the first visible, collapsed preset folders in an RGB screenshot."""
    width, height = image.size
    brush = panel == "brushes"
    if height != (446 if brush else 407) or width < 339:
        raise ValueError("Expected a complete preset panel at 144 DPI")
    if not 1 <= len(groups) <= (4 if brush else 5):
        raise ValueError("Review the visible folders first")
    controls = []
    surfaces = []

    def ink(name, english, box, bg=50, **state):
        rect = ink_bounds(image, box, 144, background=bg, threshold=10)
        if not rect:
            raise ValueError(f"Missing {name} in {box}")
        controls.append(dict(label=name, en=english, rect=rect, **state))

    def surface(name, english, box, color):
        x, y, right, bottom = box
        surfaces.append(dict(label=name, en=english, background=color,
                             rect=scale([x, y, right-x, bottom-y])))

    if panel in ("swatches", "gradients", "patterns"):
        for i, (label, english) in enumerate([
            ("颜色", "Color"), ("色板", "Swatches"), ("渐变", "Gradients"), ("图案", "Patterns")
        ]):
            active = english.lower() == panel
            ink(label + "文字", english + " Tab", (60*i+6, 4, 60*i+54, 40),
                50 if active else 38, selected=active)
    else:
        if brush:
            ink("画笔设置文字", "Brush Settings Tab", (5, 4, 89, 39), 38, selected=False)
            ink("画笔文字", "Brushes Tab", (99, 4, 148, 39), selected=True)
        else:
            label = {"shapes": "形状", "styles": "样式"}[panel]
            ink(label + "文字", panel.title() + " Tab", (5, 4, 55, 39), selected=True)
        ink("收回箭头", "Collapse Arrows", (width-80, 5, width-49, 38), 38)
        ink("竖分隔线", "Vertical Divider", (width-48, 4, width-33, 39), 38)
    ink("面板菜单", "Panel Menu", (width-33, 5, width-4, 40), 38)

    if brush:
        ink("大小文字", "Size", (4, 47, 114, 90))
        ink("大小旁的箭头", "Arrow Beside Size", (126, 47, 172, 90))
        ink("大小框", "Size Field", (173, 47, 281, 90))
        ink("画笔图标", "Brush Icon", (285, 50, 333, 111))
        ink("大小滑轨", "Size Slider", (5, 91, 277, 111))
        search = (31, 123, 337, 156)
        recent = (1, 162, 337, 210)
        _flat((13, 418, width-230, 420), image, 87)
        surface("缩略图滑轨", "Thumbnail Size Track", (13, 417, width-230, 422), "#575757")
        ink("缩略图滑块", "Thumbnail Size Thumb", (12, 423, width-226, 440))
    else:
        search = (34, 57, width-13, 91)
        recent = (11, 103, width-13, 130)

    x, y, right, bottom = search
    _flat((x+2, y+4, right-1, y+5), image, 41)
    ink("搜索图标", "Search Icon", (3, y, x, bottom))
    ink("搜索提示", "Search Hint", (x+4, y+3, right-4, bottom-3), 41)
    surface("搜索框", "Search Field", search, "#292929")
    surface("最近使用区", "Recently Used", recent, "#2B2B2B")
    if panel == "swatches":
        for i, left in enumerate((13, 40, 67), 1):
            box = (left, 105, left+24, 129)
            color = image.getpixel((left+12, 117))
            if not image.crop(box).getcolors(1):
                raise ValueError("Check recent color swatches")
            surface(f"最近色样 {i}", f"Recent Color {i}", box, "#%02X%02X%02X" % color)
    else:
        _flat(recent, image, 43)

    left, right = (2, width-26) if brush else (3, width-28)
    for top, (name, en) in zip((145, 188, 232, 275, 319), groups):
        top += 69 if brush else 0
        _flat((left, top, right, top+1), image, 38)
        _flat((left, top+40, right, top+41), image, 38)
        surface(name + "行", en + " Row", (left, top, right, top+41), "#262626")
        ink(name + "箭头", en + " Disclosure", (7, top+1, 27, top+40), 38, expanded=False)
        ink(name + "文件夹", en + " Folder", (28, top+1, 59, top+40), 38)
        ink(name + "文字", en + " Label", (60, top+1, right-1, top+40), 38)
    return dict(ink=controls, containers=surfaces)

"""Compare two observed top-level panel menus without inferring unseen submenus."""
import argparse
from collections import Counter
import json
from pathlib import Path

from PIL import Image, ImageChops

from menu_ink import measure_menu_ink


def initial_rows(groups):
    for i, group in enumerate(groups):
        if i:
            yield {"kind": "Separator"}
        for item in group:
            yield dict(kind="MenuItem", **item)


def state(item):
    if item["kind"] == "MenuItem":
        return item["label"], item["enabled"], item["checked"], item["submenu"]


def summary(rows):
    entries = [c for c in rows if c["kind"] == "MenuItem"]
    return [len(entries), len(rows) - len(entries), sum(not c["enabled"] for c in entries),
            sum(c["checked"] for c in entries)]


def box(rect):
    x, y, width, height = (round(n * 144 / 96) for n in rect)
    return x, y, x + width, y + height


def difference(a, b, before, after, first, last):
    """Require every changed pixel to have a measured explanation when sizes match."""
    if a.size != b.size:
        old = [c["label"] for c in before if state(c)]
        new = [c["label"] for c in after if state(c)]
        common = set(old) & set(new)
        if [c for c in old if c in common] != [c for c in new if c in common]:
            raise ValueError("Review shared command order")
        return "行序或数量", f"共有 {len(common)} 项，首次独有 {len(old)-len(common)} 项，第二次独有 {len(new)-len(common)} 项"
    diff = ImageChops.difference(a, b)
    changes = []
    for c, d, p, q in zip(before, after, first, last, strict=True):
        if p["rect"] != q["rect"] or c.get("label") != d.get("label"):
            raise ValueError("Review changed row bounds or label")
        if state(c) != state(d):
            if c["enabled"] == d["enabled"] or state(c)[2:] != state(d)[2:]:
                raise ValueError("Review changed menu state")
            bounds = box(p["rect"])
            if not diff.crop(bounds).getbbox():
                raise ValueError("Menu state change has no visible difference")
            diff.paste((0, 0, 0), bounds)
            changes.append(("灰显", c["label"] + ("变灰" if c["enabled"] else "可用")))
        if "checkRect" in c or "checkRect" in d:
            x, y, right, bottom = box(c["checkRect"])
            u, v, r, end = box(d["checkRect"])
            if (x, right, bottom - y) != (u, r, end - v) or not c["checked"] or y == v:
                raise ValueError("Review check mark geometry")
            one = a.crop((x, y, right, bottom))
            two = b.crop((u, v, r, end))
            if ImageChops.difference(one, two).getbbox():
                raise ValueError("Changed shape of check mark")
            for rect in [(x, y, right, bottom), (u, v, r, end)]:
                diff.paste((0, 0, 0), rect)
            changes.append(("勾位置", f"{c['label']}的勾{'上' if v < y else '下'}移 {abs(v-y)} 物理像素"))
    if diff.getbbox():
        raise ValueError("Menu contains unexplained differences")
    if not changes:
        return "相同", "逐像素相同"
    return changes[0][0], "、".join(detail for _, detail in changes)


def read(path):
    return json.loads(path.read_text(encoding="utf-8"))


def compare(path, doc, panels, shots):
    tag = path.stem
    views = {view["screenshot"]: view for view in doc["layout"]}
    cases = {case.get("screenshot"): case for case in doc["cases"]}
    initial = tag + "-menu.png"
    latest = "popup-" + tag + ".png"
    old, new = cases[initial], cases[latest]
    panel_id, = (key for key in old["covers"] if key.startswith("ps:panel/"))
    panel = panels[panel_id]
    before = list(initial_rows(doc["menuGroups"]))
    if initial in views:
        rows = views[initial]["menuItems"]
        if list(map(state, before)) != list(map(state, rows)):
            raise ValueError(f"{tag}: initial labels or states disagree")
        before = rows
    after = views[latest]["controls"]
    with Image.open(shots / initial) as image, Image.open(shots / latest) as other:
        a, b = image.convert("RGB"), other.convert("RGB")
    first, last = measure_menu_ink(a, before), measure_menu_ink(b, after)
    if [p["rect"] for p in last] != [p["rect"] for p in views[latest]["ink"]]:
        raise ValueError(f"{tag}: second menu has changed")
    kind, detail = difference(a, b, before, after, first, last)
    if kind != "相同" and initial not in views:
        raise ValueError(f"{tag}: missing initial layout")
    caption = f"{panel['label']} · {panel['en']}"
    return (kind, f"[{caption}](interaction/{tag}.md)", old["id"], new["id"],
            summary(before), summary(after), detail)


def render(root, shots):
    panels = {"ps:panel/" + p["id"]: p for p in read(root / "panels.json")["panels"]}
    pairs = []
    for path in sorted((root / "interaction").glob("*.json")):
        doc = read(path)
        if doc.get("menuGroups"):
            pairs.append(compare(path, doc, panels, shots))
    kinds = Counter(row[0] for row in pairs)
    old = [sum(row[4][i] for row in pairs) for i in range(2)]
    new = [sum(row[5][i] for row in pairs) for i in range(2)]
    lines = [
        "# 两次展开面板菜单的差异",
        "",
        "Photoshop 27.3.1，Windows 11，简体中文，144 DPI。每次都从菜单自己的左上角量，"
        "只比较第一级菜单的 RGB 像素。第一次在白色背景层文档中展开。"
        "测量记录和时间轴首次只记录了面板状态，文档条件没记全。第二次选中普通像素层 A，无选区。"
        "这些差别来自两次实测，未单独排除文档其他条件或菜单位置的影响。",
        "",
        f"共 {len(pairs)} 对。第一次 {old[0]} 个命令行、{old[1]} 条分隔线，"
        f"第二次 {new[0]} 个命令行、{new[1]} 条分隔线。"
        f"其中 {kinds['相同']} 对像素完全相同，{kinds['行序或数量']} 对命令数量不同，"
        f"{kinds['灰显']} 对有灰显变化，{kinds['勾位置']} 对只有勾的位置不同。",
        "",
        "两列数字依次为命令数 / 分隔线数 / 灰显数 / 勾选数。带箭头的父项算一条命令。"
        "灰显和勾选分别计数。点击面板名可查完整菜单行序和用例。"
        "同名 JSON 中的 menuGroups 为首次菜单，第二次的系统行边界按用例号查 layout。"
        "首次实测到的文字边界不代表鼠标可点范围。",
        "",
        "| 面板 | 首次编号 | 首次 | 第二次编号 | 第二次 | 对比 |",
        "| --- | --- | --- | --- | --- | --- |",
    ]
    for kind, caption, a, b, first, second, detail in sorted(pairs, key=lambda p: p[0] == "相同"):
        left, right = (" / ".join(map(str, counts)) for counts in (first, second))
        lines.append(f"| {caption} | {a} | {left} | {b} | {right} | {detail} |")
    return "\n".join(lines) + "\n"


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("root", type=Path)
    parser.add_argument("--shots", required=True, type=Path)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    content = render(args.root, args.shots)
    path = args.root / "panel-menus.md"
    if args.check:
        if path.read_text(encoding="utf-8") != content:
            raise ValueError("Stale panel menu comparison")
    else:
        path.write_text(content, encoding="utf-8", newline="\n")

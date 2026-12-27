"""Build normalized PS reference tables from local 27.3.1 captures. Never publish raw inputs."""
import argparse
import html
import json
import re
from collections import Counter
from pathlib import Path

SOURCE = dict(application="Photoshop", version="27.3.1", locale="zh_CN",
              platform="Windows 11 Pro 26200", dpi=144, date="2026-12-27")
STATES = ["empty", "bg", "pixel", "selection", "locked", "hidden", "multi"]
TABLES = ["application", "panels", "tools", "taskspaces"]
OMIT = re.compile(r"生成式|生成图像|生成填充|Neural Filters|Adobe (Stock|Express|Fonts)|"
                  r"邀请|共享以供审阅|云文档|管理我的帐户|登录|更新\.\.\.|Exchange|"
                  r"Content Credentials|在线服务|重新链接到库图形|^库$|^增效工具面板")
BLOCKED = set("F12 Ctrl+Esc Alt+A Alt+F4 Alt+Space Alt+Tab Ctrl+Alt+P Ctrl+Alt+W "
              "Ctrl+Alt+Delete Ctrl+Alt+Tab Shift+F12 Ctrl+Shift+A Ctrl+Shift+B Ctrl+Shift+W "
              "Ctrl+Shift+Esc Alt+Shift+O Alt+Shift+R Alt+Shift+Tab Ctrl+Alt+Shift+Tab".split())


def normalize(key):
    parts = key.split("+")
    mods = [k for k in ["Ctrl", "Alt", "Shift"] if k in parts]
    return "+".join(mods + [k for k in parts if k not in mods])


def mark(row, path):
    if OMIT.search(path):
        row["scope"] = "excluded"
    if any(k in BLOCKED for k in row.get("keys", [])):
        row["occupied"] = [k for k in row["keys"] if k in BLOCKED]


def shortcuts(summary):
    # Summary uses empty leading cells for nesting and an extra spacer for tools.
    groups = re.split(r"<h2>&nbsp;</h2>", summary)[1:]
    result = {}
    for group, name in zip(groups, TABLES, strict=True):
        rows, path = [], []
        for tr in re.findall(r"(?s)<tr>(.*?)</tr>", group):
            cells = re.findall(r"(?s)<td[^>]*>(.*?)</td>", tr)
            if not cells or "<th" in tr:
                continue
            values = [html.unescape(v).strip() for v in cells]
            index = next((i for i, v in enumerate(values) if v), None)
            if index is None:
                continue
            label = values[index]
            if "shortcutcols" not in tr:
                path = path[:index] + [label.rstrip(">")]
                continue
            parents = path[:index]
            if "Overlord 2" in parents or label == "BAE-check":
                continue
            label = label.replace("BAE-check", "{workspace}")
            keys = [normalize(k) for k in values[-1].split("<br>") if k] if index < len(values)-1 else []
            row = dict(id=f"{name}-{len(rows)+1:03}", path=parents, label=label, keys=keys)
            mark(row, "/".join(parents+[label]))
            if label == "库":
                row["scope"] = "excluded"
            rows.append(row)
        result[name] = rows
    return result


def key_hint(shortcut):
    key = shortcut.get("keyChar")
    if "functionKey" in shortcut:
        key = "F" + str(shortcut["functionKey"])
    if not key:
        return []
    mods = [v for k, v in (("commandKey", "Ctrl"), ("optionKey", "Alt"), ("shiftKey", "Shift"))
            if shortcut[k]]
    return ["+".join(mods + [key])]


def clean(label):
    return re.sub(r"\(&[A-Z]\)", "", label).replace("&", "").strip()


def walk(tree, path=(), en=()):
    for m in tree:
        code = m["command"]
        if m["title"] == "BAE-check" or "Overlord 2" in m["title"]:
            continue
        if "Open Recent" in en and code != 2103:
            continue
        title = clean(m["title"])
        if code == 5117:
            title = "复位{workspace}"
        title = title.replace("BAE-check", "{document}")
        if m["kind"] == "main" and "submenu" in m:
            yield from walk(m["submenu"], path+(title,), en+(m["name"],))
        else:
            yield (path, code), dict(label=title, en=m["name"] or None, path=list(path), pathEn=list(en),
                                     keys=key_hint(m["menuShortcut"]),
                                     state="hidden" if not m["visible"] else "on" if m["enabled"] else "off")


def menu_groups(raw):
    """The menu tree lists Help first. Use the measured left-to-right bar order."""
    order = ["File", "Edit", "Image", "Layer", "Type", "Select", "Filter", "View",
             "Plugins", "Window", "Help"]
    out = {}

    def visit(node, state, root, parent=None):
        if node["kind"] != "main" or "submenu" not in node:
            return
        code = node["command"]
        if parent and not code:
            # Unnumbered extension groups can contain locally installed plug-ins.
            return
        ident = root if not parent else f"{root}-group-{str(code).replace('-', 'd')}"
        row = out.setdefault(ident, dict(id=ident, parent=parent, command=code or None,
                                         label=clean(node["title"]), en=node["name"],
                                         states=[None] * len(STATES)))
        if row["parent"] != parent or row["states"][state] is not None:
            raise ValueError(f"Ambiguous group {ident}")
        row["states"][state] = ("hidden" if not node["visible"] else
                                "on" if node["enabled"] else "off")
        for key, val in (("label", clean(node["title"])), ("en", node["name"])):
            if row[key] != val:
                row.setdefault(key + "ByState", {})[STATES[state]] = val
        if node["name"] not in ("Open Recent", "Workspace"):
            for child in node["submenu"]:
                visit(child, state, root, ident)

    for index, state in enumerate(STATES):
        bar = {r["name"]: r for r in raw[state][0]["menuBarInfo"]["submenu"]}
        if set(bar) != set(order):
            raise ValueError("Review the application bar order")
        for key in order:
            visit(bar[key], index, key.lower())
    return list(out.values())


def menus(raw):
    trees = {}
    for state, data in raw.items():
        items = list(walk(data[0]["menuBarInfo"]["submenu"]))
        assert len(dict(items)) == len(items)
        trees[state] = dict(items)
    out = []
    for path, code in dict.fromkeys(k for tag in ["bg"]+STATES for k in trees[tag]):
        k = path, code
        data = {tag: items[k] for tag, items in trees.items() if k in items}
        ref = data.get("bg", next(iter(data.values())))
        row = dict(id=f"{ref['pathEn'][0].lower()}-{str(code).replace('-', 'd')}",
                   command=code, **{k: v for k, v in ref.items() if k != "state"},
                   states=[data[tag]["state"] if tag in data else None for tag in STATES])
        variations = {tag: x["label"] for tag, x in data.items() if x["label"] != ref["label"]}
        if variations:
            row["titles"] = variations
        if 2803 <= code <= 2808:
            # These six entries share a prefix. Keep the distinguishing plate name.
            row["plateEn"] = row["en"].split(" ", 1)[1]
            row["en"] = None
        if code == 5117:
            row["en"] = "Reset {workspace}"
        if code == 1001:
            row["en"] = "New Window for {document}"
        mark(row, row["label"])
        out.append(row)
    repeated = Counter(r["id"] for r in out)
    for row in out:
        if repeated[row["id"]] > 1:
            row["id"] += "-" + re.sub(r"[^a-z0-9]+", "-", row["pathEn"][-1].lower())
    return out


def tools(items, table):
    order = {r["label"]: i for i, r in enumerate(table)}
    groups = sorted({x["globalBounds"]["top"] for x in items if x["inToolBar"]})
    result = []
    for x in items:
        label = re.sub(r" \([A-Z]\)$", "", x["toolTip"])
        if not label or "取样以" in label or "单击" in label or "在图像中" in label or "\r" in label:
            label = None
        row = dict(id=x["toolID"], label=label, group=None, options=None)
        if x["inToolBar"]:
            row["group"] = groups.index(x["globalBounds"]["top"]) + 1
            row["shortcut"] = next((r["keys"] for r in table if r["label"] == label), [])
            row["activeInGroup"] = x["selected"]
        if x["toolID"].startswith("neuralGallery"):
            row["scope"] = "excluded"
        result.append(row)
    result.sort(key=lambda r: (r["group"] or 999, order.get(r["label"], 999)))
    return result


def panels(items, table, menu):
    names = {r["label"]: r for r in menu if r["pathEn"] == ["Window"]}
    result = []
    for x in items:
        code = x["ID"]
        if ".dynamic." in code and "adobe." not in code:
            continue
        label = "选项" if code.endswith(".options") else x["name"]
        ref = names.get(label) if ".static." in code or label not in ["注释", "属性"] else None
        groups = [r["id"] for r in table if r["path"] and r["path"][0].split("（")[0] == label]
        if code.endswith("smartbrush") or "comments-webview" in code:
            groups = []
            ref = None
        row = dict(id=code.removeprefix("panelid."), label=label,
                   menu=ref["id"] if ref else None, shortcuts=groups, visible=x["visible"])
        if re.search(r"libraries|sharesheet|ccx\.|\.cai\.|pluginspanel", code, re.I):
            row["scope"] = "excluded"
        result.append(row)
    for name in ("Contextual Task Bar", "Canvas HUD"):
        item = next(r for r in menu if r["pathEn"] == ["Window"] and r["en"] == name)
        result.append(dict(id=name.lower().replace(" ", "-"), label=item["label"], menu=item["id"],
                           shortcuts=[], visible=None))
    return result


def filters(menu):
    items = []
    for m in menu:
        if m["pathEn"][0] == "Filter" and m["en"] not in ("Last Filter", "Convert for Smart Filters"):
            kind = "filter"
        elif m["pathEn"] == ["Image", "Adjustments"]:
            kind = "adjustment"
        else:
            continue
        row = dict(id=m["id"], kind=kind, label=m["label"], en=m["en"], parameters=None)
        if m.get("scope"):
            row["scope"] = m["scope"]
        items.append(row)
    return items


# English glosses for the Chinese capture. These are separate from API labels.
TOOL_EN = {
    "移动工具": "Move Tool",
    "画板工具": "Artboard Tool",
    "矩形选框工具": "Rectangular Marquee Tool",
    "椭圆选框工具": "Elliptical Marquee Tool",
    "单行选框工具": "Single Row Marquee Tool",
    "单列选框工具": "Single Column Marquee Tool",
    "选区画笔工具": "Selection Brush Tool",
    "套索工具": "Lasso Tool",
    "多边形套索工具": "Polygonal Lasso Tool",
    "磁性套索工具": "Magnetic Lasso Tool",
    "对象选择工具": "Object Selection Tool",
    "快速选择工具": "Quick Selection Tool",
    "魔棒工具": "Magic Wand Tool",
    "裁剪工具": "Crop Tool",
    "透视裁剪工具": "Perspective Crop Tool",
    "切片工具": "Slice Tool",
    "切片选择工具": "Slice Select Tool",
    "图框工具": "Frame Tool",
    "吸管工具": "Eyedropper Tool",
    "颜色取样器工具": "Color Sampler Tool",
    "标尺工具": "Ruler Tool",
    "注释工具": "Note Tool",
    "计数工具": "Count Tool",
    "污点修复画笔工具": "Spot Healing Brush Tool",
    "移除工具": "Remove Tool",
    "修复画笔工具": "Healing Brush Tool",
    "修补工具": "Patch Tool",
    "内容感知移动工具": "Content-Aware Move Tool",
    "红眼工具": "Red Eye Tool",
    "画笔工具": "Brush Tool",
    "铅笔工具": "Pencil Tool",
    "颜色替换工具": "Color Replacement Tool",
    "混合器画笔工具": "Mixer Brush Tool",
    "仿制图章工具": "Clone Stamp Tool",
    "图案图章工具": "Pattern Stamp Tool",
    "历史记录画笔工具": "History Brush Tool",
    "历史记录艺术画笔工具": "Art History Brush Tool",
    "橡皮擦工具": "Eraser Tool",
    "背景橡皮擦工具": "Background Eraser Tool",
    "魔术橡皮擦工具": "Magic Eraser Tool",
    "渐变工具": "Gradient Tool",
    "油漆桶工具": "Paint Bucket Tool",
    "模糊工具": "Blur Tool",
    "锐化工具": "Sharpen Tool",
    "涂抹工具": "Smudge Tool",
    "调整画笔工具": "Adjustment Brush Tool",
    "减淡工具": "Dodge Tool",
    "加深工具": "Burn Tool",
    "海绵工具": "Sponge Tool",
    "钢笔工具": "Pen Tool",
    "自由钢笔工具": "Freeform Pen Tool",
    "弯度钢笔工具": "Curvature Pen Tool",
    "添加锚点工具": "Add Anchor Point Tool",
    "删除锚点工具": "Delete Anchor Point Tool",
    "转换点工具": "Convert Point Tool",
    "横排文字工具": "Horizontal Type Tool",
    "直排文字工具": "Vertical Type Tool",
    "直排文字蒙版工具": "Vertical Type Mask Tool",
    "横排文字蒙版工具": "Horizontal Type Mask Tool",
    "路径选择工具": "Path Selection Tool",
    "直接选择工具": "Direct Selection Tool",
    "矩形工具": "Rectangle Tool",
    "椭圆工具": "Ellipse Tool",
    "三角形工具": "Triangle Tool",
    "多边形工具": "Polygon Tool",
    "星形工具": "Star Tool",
    "直线工具": "Line Tool",
    "自定形状工具": "Custom Shape Tool",
    "抓手工具": "Hand Tool",
    "旋转视图工具": "Rotate View Tool",
    "缩放工具": "Zoom Tool",
    "编辑工具栏...": "Edit Toolbar",
    "自由变换": "Free Transform",
    "置入": "Place",
    "内容感知描摹工具": "Content-Aware Tracing Tool",
    "添加到取样": "Add to Sample",
    "从取样中减去": "Subtract from Sample",
    "模糊画廊": "Blur Gallery",
    "操控变形": "Puppet Warp",
    "透视变形": "Perspective Warp",
    "调整边缘画笔工具": "Refine Edge Brush Tool",
    "CAF 工作区": "Content-Aware Fill Workspace",
    "取样画笔工具": "Sampling Brush Tool",
    "对齐工具": "Alignment Tool",
    "Neural Filters": "Neural Filters",
    "添加到选区": "Add to Selection",
    "从选区中减去": "Subtract from Selection",
}

PANEL_EN = {
    "预览": "Preview",
    "库": "Libraries",
    "注释": "Comments",
    "版本历史记录": "Version History",
    "参数滤镜": "Parametric Filters",
    "参数属性": "Parametric Properties",
    "插件": "Plugins",
    "属性": "Properties",
    "内容识别填充": "Content-Aware Fill",
}

def english_names(brushes, palettes, menu):
    by_id = {m["id"]: m["en"] for m in menu}
    for tool in brushes:
        if tool["label"]:
            tool.update(en=TOOL_EN[tool["label"]], enSource="translation")
    for panel in palettes:
        label = panel["label"]
        if by_id.get(panel["menu"]):
            panel.update(en=by_id[panel["menu"]], enSource="menu")
        elif label.isascii():
            panel.update(en=label, enSource="panel")
        else:
            panel.update(en=PANEL_EN[label], enSource="translation")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("local", type=Path, help="Private directory with Summary HTML and AM captures")
    parser.add_argument("output", type=Path, help="New staging directory for manual review")
    args = parser.parse_args()
    raw = {s: json.loads((args.local / (s+".json")).read_text("utf-8-sig")) for s in STATES}
    tables = shortcuts((args.local / "bindings.html").read_text("utf-8-sig"))
    menu = menus(raw)
    data = dict(menus=dict(stateOrder=STATES, groups=menu_groups(raw), menus=menu), shortcuts=tables,
                tools=dict(tools=tools(raw["bg"][1]["tools"], tables["tools"])),
                panels=dict(panels=panels(raw["bg"][2]["panelList"], tables["panels"], menu)),
                filters=dict(filters=filters(menu)))
    english_names(data["tools"]["tools"], data["panels"]["panels"], menu)
    args.output.mkdir()
    for name, doc in data.items():
        for key, rows in doc.items():
            if key == "stateOrder":
                continue
            assert len(set(r["id"] for r in rows)) == len(rows), key
            print(name, key, len(rows))
        text = json.dumps(dict(source=SOURCE, **doc), ensure_ascii=False, indent=2)
        assert not re.search(r"BAE-check|[A-Z]:\\|https?://|@|<br>|\.psd\b", text)
        (args.output / (name+".json")).write_text(text+"\n", "utf8", newline="\n")


if __name__ == "__main__":
    main()

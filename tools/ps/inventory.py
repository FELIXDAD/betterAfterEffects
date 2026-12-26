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


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("local", type=Path, help="Private directory with Summary HTML and AM captures")
    parser.add_argument("output", type=Path, help="New staging directory for manual review")
    args = parser.parse_args()
    raw = {s: json.loads((args.local / (s+".json")).read_text("utf-8-sig")) for s in STATES}
    tables = shortcuts((args.local / "bindings.html").read_text("utf-8-sig"))
    menu = menus(raw)
    data = dict(menus=dict(stateOrder=STATES, menus=menu), shortcuts=tables,
                tools=dict(tools=tools(raw["bg"][1]["tools"], tables["tools"])),
                panels=dict(panels=panels(raw["bg"][2]["panelList"], tables["panels"], menu)),
                filters=dict(filters=filters(menu)))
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

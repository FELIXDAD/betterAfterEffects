"""Cross-check default shortcut summary rows against the measured menu and toolbar."""
import re
from collections import defaultdict

from inventory import TOOL_EN


# English glosses for summary commands, not a second UI capture.
GLOSSES = {
    **TOOL_EN,
    "默认前景色/背景色": "Default Foreground/Background Colors",
    "前景色/背景色互换": "Swap Foreground and Background Colors",
    "切换标准/快速蒙版模式": "Toggle Standard/Quick Mask Mode",
    "切换屏幕模式": "Cycle Screen Modes",
    "切换保留透明区域": "Toggle Preserve Transparency",
    "减小画笔大小": "Decrease Brush Size",
    "增加画笔大小": "Increase Brush Size",
    "减小画笔硬度": "Decrease Brush Hardness",
    "增加画笔硬度": "Increase Brush Hardness",
    "切换预览模式": "Toggle Preview Mode",
    "显示上一个图层边界": "Show Previous Layer Bounds",
    "显示下一个图层边界": "Show Next Layer Bounds",
    "循环切换工具模式": "Cycle Tool Modes",
    "显示边缘": "Show Edge",
    "显示原稿": "Show Original",
    "高品质预览": "High Quality Preview",
    "循环切换视图模式": "Cycle View Modes",
    "停用视图": "Disable View",
    "闪烁虚线": "Marching Ants",
    "叠加": "Overlay",
    "黑底": "On Black",
    "白底": "On White",
    "黑白": "Black & White",
    "图层": "On Layers",
    "洋葱皮": "Onion Skin",
    "智能半径": "Smart Radius",
    "净化颜色": "Decontaminate Colors",
    "显示取样区域": "Show Sampling Area",
    "对所有图层取样": "Sample All Layers",
    "缩放": "Scale",
    "镜像": "Mirror",
    "选区移除画笔工具": "Selection Removal Brush Tool",
}


# The summary uses a single caption for both states of a toggle or a layer/group.
LAYER_CAPTIONS = {
    "复制图层（组）": "复制图层",
    "删除图层（组）": "图层",
    "显示/隐藏所有效果": "隐藏所有效果",
    "启用/禁用图层蒙版": "启用",
    "链接/取消链接图层蒙版": "链接",
    "启用/禁用矢量蒙版": "启用",
    "链接/取消链接矢量蒙版": "链接",
    "创建/释放剪贴蒙版": "创建剪贴蒙版",
    "链接/取消链接图层": "链接图层",
}


def caption(text):
    return re.sub(r"\([0-9]\)$", "", text.rstrip(". …"))


def link_defaults(menus, tools, summary):
    """Keep native key hints intact. A menu need not show the secondary shortcut."""
    by_title = defaultdict(list)
    for menu in menus:
        menu.pop("shortcutRef", None)
        titles = [menu["label"], *menu.get("titles", {}).values()]
        for title in {caption(t) for t in titles}:
            by_title[tuple(menu["path"]), title].append(menu)

    rows = {}
    for line in summary["application"]:
        path = tuple(line["path"])
        name = caption(line["label"])
        if path[0] == "图层":
            name = LAYER_CAPTIONS.get(name, name)
        candidates = by_title[path, name]
        # Grid and Mesh share a Chinese caption. Last Filter also has hidden slots.
        if len(candidates) > 1:
            candidates = [m for m in candidates if m["keys"] == line["keys"][:1]]
        if len(candidates) != 1:
            raise ValueError(f"Ambiguous menu row: {line['id']} {path} {name}")
        menu = candidates[0]
        if "shortcutRef" in menu or menu["keys"] != line["keys"][:1]:
            raise ValueError(f"Menu and summary disagree: {menu['id']} {line['id']}")
        menu["shortcutRef"] = line["id"]
        rows[line["id"]] = menu
    for menu in menus:
        if menu["keys"] and "shortcutRef" not in menu:
            raise ValueError(f"Unmatched menu hint: {menu['id']}")

    toolbar = {}
    for tool in tools:
        tool.pop("shortcutRef", None)
        if tool.get("group") is not None:
            if tool["label"] in toolbar:
                raise ValueError(f"Duplicate toolbar caption: {tool['label']}")
            toolbar[tool["label"]] = tool
    for line in summary["tools"]:
        # The final section lists contextual commands that are not toolbar tools.
        tool = toolbar.get(line["label"])
        if tool is None:
            continue
        if "shortcutRef" in tool or tool["shortcut"] != line["keys"]:
            raise ValueError(f"Tool and summary disagree: {line['id']}")
        tool["shortcutRef"] = line["id"]
        rows[line["id"]] = tool
    for tool in toolbar.values():
        if tool["id"] != "editToolbar" and "shortcutRef" not in tool:
            raise ValueError(f"Unmatched toolbar tool: {tool['id']}")
    return rows


def keys(row):
    return "、".join(f"`{key}`" for key in row["keys"]) or "—"


def table(labels, rows):
    lines = [labels, ["---"] * len(labels), *rows]
    return ["| " + " | ".join(map(str, row)) + " |" for row in lines] + [""]


def path(row):
    return " → ".join([*row["path"], row["label"]])


def report(summary, matched):
    application = summary["application"]
    panel = summary["panels"]
    tools = summary["tools"]
    spaces = summary["taskspaces"]
    lines = [
        "# Photoshop 默认键位对照",
        "",
        "Photoshop 27.3.1，Windows 11，简体中文。来源为键盘快捷键窗口导出的 Photoshop 默认值摘要、"
        "七种状态的菜单树、工具栏和工具组实测记录。旧版还原与旧版通道均未勾选。",
        "",
        "本页列出有绑定的行和容易混淆的同名项。空绑定保存在 [快捷键表](shortcuts.json)。"
        "行号前缀为 `ps:shortcut/`，菜单与工具 ID 的前缀分别为 `ps:menu/` 和 `ps:tool/`。"
        "[菜单](menus.json)和[工具](tools.json)的 shortcutRef 回指摘要行号。"
        "表中键位是显示值。实际按键结果需查看单独用例，尚未逐项测试焦点与输入框差异。",
        "",
        "## 四张表",
        "",
    ]
    counts = []
    for name, sheet in [("应用程序菜单", application), ("面板菜单", panel),
                        ("工具", tools), ("任务空间", spaces)]:
        counts.append([name, len(sheet), sum(bool(r["keys"]) for r in sheet),
                       sum(len(r["keys"]) for r in sheet), sum(not r["keys"] for r in sheet)])
    lines += table(["表", "总行数", "有绑定", "键位数（含重复）", "无绑定"], counts)
    lines += [
        "## 应用程序菜单",
        "",
        "按完整菜单路径和命令名核对。菜单树的 keys 只显示首个键，摘要另列八组第二键。"
        "例如放大的两个绑定是 `Ctrl++` 和 `Ctrl+=`。前者末尾的加号是键名。"
        "摘要与菜单的差别也见下方同名和变名表。",
        "",
    ]
    entries = []
    for row in application:
        if not row["keys"]:
            continue
        menu = matched[row["id"]]
        note = []
        if row.get("occupied"):
            note.append("被别的程序占用，没有真按过")
        if row.get("scope") == "excluded" or menu.get("scope") == "excluded":
            note.append("仅记入口")
        entries.append([row["id"], menu["id"], path(row), menu["en"], keys(menu),
                        "、".join(f"`{k}`" for k in row["keys"][1:]) or "—", "。".join(note) or "—"])
    lines += table(["摘要行号", "菜单 ID", "摘要路径", "菜单英文名", "菜单提示", "摘要另列", "备注"], entries)
    lines += [
        "### 同名和变名",
        "",
        "末尾的省略号、括号内助记数字、无文档时的标题和图层开关的合并写法分别核对。"
        "“显示 → 网格”出现两次，按同一路径下的实际绑定区分 Grid 和 Mesh。"
        "“上次滤镜操作”对应有键位的命令，四个同名隐藏项没有关联该行。",
        "",
    ]
    aliases = []
    for row in application:
        menu = matched[row["id"]]
        if row["label"] != menu["label"] or menu["id"] in {"view-3504", "view-3517", "filter-1019"}:
            aliases.append([row["id"], path(row), menu["label"], menu["en"], keys(row), menu["id"]])
    lines += table(["摘要行号", "摘要路径", "菜单实测名", "菜单英文名", "默认键", "菜单 ID"], aliases)
    lines += [
        "## 面板菜单",
        "",
        "有绑定的八行全部来自图层面板。按相同键位列出应用程序菜单行，"
        "用于核对两个入口。当前图层类型、选区和面板焦点仍会影响命令状态。",
        "",
    ]
    by_key = {k: r for r in application for k in r["keys"]}
    panel_rows = []
    for row in panel:
        if row["keys"]:
            other = by_key[row["keys"][0]]
            panel_rows.append([row["id"], path(row), keys(row), other["id"], path(other)])
    lines += table(["摘要行号", "面板菜单", "默认键", "同键行号", "应用程序菜单"], panel_rows)
    lines += [
        "## 工具",
        "",
        "按工具栏组和可见中文名对应。相同字母可对应同组多个工具。"
        "没有普通工具栏组号的专用工具不参与此处匹配。"
        "其余命令包括颜色、屏幕模式、画笔和图层边界等操作。工具和任务空间英文为对照译名。"
        "逗号、句点和两个尖括号所在四行仅保留中文读数，实际切换目标没看清。",
        "",
        "方括号各出现两次。画笔状态下，减小、增加直径和硬度见"
        "[画笔实按 001–004](interaction/brush-tool.md)。"
        "摘要把 Shift 加左右方括号写成 `{` 和 `}`。图层边界两行的生效条件还没测。",
        "",
    ]
    tool_rows = []
    for row in tools:
        tool = matched.get(row["id"], {})
        if row["keys"] or tool:
            gloss = GLOSSES.get(row["label"], "没看清")
            tool_rows.append([row["id"], tool.get("group", "—"), row["label"], gloss,
                              keys(row), tool.get("id", "—")])
    lines += table(["摘要行号", "组", "工具或命令", "工具英文名", "默认键", "工具 ID"], tool_rows)
    lines += [
        "## 任务空间",
        "",
        "按所在任务空间读键位。B 在选择并遮住中对应画笔，在内容识别填充中对应取样画笔。"
        "Neural Filters 只记录键表，未进入服务。",
        "",
    ]
    lines += table(["摘要行号", "任务空间与命令", "英文对照", "默认键"],
                   [[r["id"], path(r), GLOSSES[r["label"]], keys(r)] for r in spaces])
    lines += [
        "## 摘要外的画笔操作",
        "",
        "以下用例在画笔工具下实际操作过。两位数保留按键顺序，"
        "具体初始值、时间间隔和结果见[画笔键鼠](interaction/brush-tool.md)。",
        "",
    ]
    lines += table(["行号", "操作", "实测键鼠", "用例"],
                   [[r["id"], r["label"], keys(r), "、".join(r["cases"])]
                    for r in summary["contextual"]])
    return "\n".join(lines)

"""Cross-reference visible menu rows by case, keeping AM and popup fixtures separate."""
from collections import Counter, defaultdict
import json


FIXTURES = {
    "empty": "无文档",
    "pixel": "像素层",
    "selection": "矩形选区",
    "threePixels": "三像素层",
    "text": "点文字",
    "smart": "智能对象",
    "shapes": "双形状层",
    "filtermask": "智能滤镜",
}


def state(item):
    if item["enabled"] is None:
        return "未记"
    return ("可" if item["enabled"] else "灰") + ("✓" if item["checked"] else "")


def link_menu_states(folder, inventory):
    groups, commands = inventory["groups"], inventory["menus"]
    items = {"ps:menu/" + row["id"]: row for row in groups + commands}
    for item in items.values():
        item.pop("popupCases", None)
        if item.get("enSource") == "translation":
            item["en"] = None
            del item["enSource"]

    sets = defaultdict(dict)
    opened = set()
    counts = Counter()
    sources = set()
    for group in groups:
        if group["parent"] is not None:
            continue
        name = "menu-" + group["id"]
        doc = json.loads((folder / (name + ".json")).read_text(encoding="utf-8"))
        cases = {c["screenshot"]: c["id"] for c in doc["cases"]}
        for view in doc["layout"]:
            fixture = view["fixture"]
            if fixture not in FIXTURES:
                raise ValueError(f"Unknown menu fixture: {fixture}")
            case = cases[view["screenshot"]]
            opened.add(view["menu"])
            sources.add(case)
            for row in view["controls"]:
                if row["kind"] == "Separator":
                    continue
                counts[state(row)] += 1
                if "menu" not in row:
                    if row.get("scope") != "excluded" and row["label"] != "{workspace}":
                        raise ValueError(f"Unidentified popup item in {case}")
                    continue
                ref = row["menu"]
                item = items[ref]
                if fixture in sets[ref]:
                    raise ValueError(f"Duplicate {ref} under {fixture}")
                if item.get("keys", []) != row.get("keys", []):
                    raise ValueError(f"Shortcut hint differs for {ref} in {case}")
                if row.get("enSource") == "译名":
                    if item.get("en") and item["en"] != row["en"]:
                        raise ValueError(f"Inconsistent translation for {ref}")
                    item.update(en=row["en"], enSource="translation")
                if row.get("enSource") == "色版名" and item["plateEn"] != row["en"]:
                    raise ValueError(f"Plate name mismatch for {ref}")
                item.setdefault("popupCases", {})[fixture] = case
                sets[ref][fixture] = row

    def values(ref):
        actual = sets.get(ref, {})
        return [state(actual[key]) if key in actual else "—" for key in FIXTURES]

    def format_row(cells):
        return "| " + " | ".join(str(c).replace("|", "／") for c in cells) + " |"

    command_count = sum("popupCases" in item for item in commands)
    linked_count = sum(map(len, sets.values()))
    lines = [
        "# Photoshop 菜单展开状态对照",
        "",
        "Photoshop 27.3.1，Windows 11，简体中文，144 DPI。按实际展开的菜单逐行记录。"
        "此处只记录展开状态，操作与按键另见对应实测记录。",
        "",
        f"共 {len(sources)} 张弹出菜单，{sum(counts.values())} 个非分隔行，含子菜单入口。"
        f"其中 {linked_count} 行有清单 ID，覆盖 {len(commands)} 条命令中的 {command_count} 条。"
        "另外三行属于临时工作区和第三方扩展。"
        f"{counts['可✓']} 行可用且勾选，{counts['灰✓']} 行灰显且勾选，勾选与可用性独立记录。",
        "",
        "可表示可用，灰表示灰显，✓ 表示已勾选。— 表示本状态未取得这一行，不能据此判为隐藏。"
        "未记表示未记录状态。子菜单入口的状态与子菜单是否实际展开分开记录。"
        "ID 省略 `ps:menu/`。英文名来自菜单接口，标 † 的是中文界面对照译名，标 ‡ 的只列校样色版。",
        "",
        "[菜单清单](menus.json) 的 states 记录动作管理器在七个样本中的返回值。"
        "本页对应 popupCases，值是实际打开菜单的用例号。"
        "标题随状态变化时，表内列清单短名，各次显示名查对应 JSON 的 controls。",
        "",
        "## 复现时注意",
        "",
        "- 选择普通像素层，滤镜的火焰、图片框、树在动作管理器中禁用，"
        "在展开的 Windows 菜单中可用。未执行这三项。",
        "- 清单的 multi 选中 A 与空层 B。弹层的 threePixels 选中 A 和两份错位副本。"
        "前者分布菜单及八个命令禁用，后者都可用。两个样本的选择内容也不同。",
        "- 选择点文字时已结束文字编辑。智能对象列使用三层合成的智能对象，"
        "智能滤镜列使用普通层转成的智能对象并添加一次反相。双形状层列同时选中两个矩形。",
        "",
        "## 各菜单入口",
        "",
        "| 菜单 | 命令总数 | 展开时见到的命令数 | 子菜单未展开 |",
        "| --- | ---: | ---: | --- |",
    ]
    sections = []
    for group in groups:
        if group["parent"] is not None:
            continue
        name, title = group["id"], group["label"]
        link = f"[{title}](interaction/menu-{name}.md)"
        children = [row for row in groups if row["id"].startswith(name + "-group-")]
        missed = [r["label"] for r in children if "ps:menu/" + r["id"] not in opened]
        commands_here = [row for row in commands if row["path"][0] == title]
        seen = sum("popupCases" in row for row in commands_here)
        lines.append(format_row([link, len(commands_here), seen, "、".join(missed) or "—"]))
        sections += ["", f"## {title} · {group['en']}", "", f"位置、尺寸和复现步骤见 {link}。", "",
                     format_row(["ID", "菜单项", "英文", *FIXTURES.values()]),
                     format_row(["---"] * (3 + len(FIXTURES)))]
        for row in children + commands_here:
            ident = row["id"]
            label = "子菜单 · " + row["label"] if "parent" in row else " → ".join(
                [*row["path"][1:], row["label"]])
            gloss = row["en"] or row["plateEn"] + " ‡"
            if row.get("enSource") == "translation":
                gloss += " †"
            sections.append(format_row([ident, label, gloss, *values("ps:menu/" + ident)]))
    return "\n".join(lines + sections) + "\n"

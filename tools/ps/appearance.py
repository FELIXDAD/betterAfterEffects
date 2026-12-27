"""Index reviewed Photoshop layouts without copying any screenshots or native trees."""
import argparse
import json
from pathlib import Path


def read(path):
    return json.loads(path.read_text(encoding="utf-8"))


def link(name):
    return f"[{name}](interaction/{name}.md)"


def render(root):
    folder = root / "interaction"
    documents = {p.stem: read(p) for p in sorted(folder.glob("*.json"))}
    panels = read(root / "panels.json")["panels"]
    menus = {m["id"]: m for m in read(root / "menus.json")["menus"]}
    sections = []
    for name, data in documents.items():
        layout = data.get("layout", [])
        if not layout:
            continue
        title = (folder / f"{name}.md").read_text(encoding="utf-8").splitlines()[0]
        title = title.removeprefix("# ").split(" · ")[0].replace("|", "／")
        pics = [v["screenshot"] for v in layout]
        sizes = [sum(pic.endswith("-" + role + ".png") for pic in pics)
                 for role in ("min", "wide")]
        groups = data.get("menuGroups")
        entries = sum(len(group) for group in groups) if groups else "—"
        count = len(data["cases"])
        sections.append(f"| [{title}](interaction/{name}.md) | {count} | {len(pics)} | "
                        f"{sizes[0]} | {sizes[1]} | {entries} |")
    cases = sum(len(d["cases"]) for d in documents.values())
    views = sum(len(d.get("layout", [])) for d in documents.values())
    active = [m for m in panels if m.get("scope") != "excluded"]
    observed = sum(bool(m.get("observations")) for m in active)
    rows = [
        "# Photoshop 外观索引",
        "",
        "Photoshop 27.3.1，Windows 11，简体中文，144 DPI。所有坐标以原图像素除以 1.5 换算到 100%。",
        "",
        f"共 {len(documents)} 对记录、{cases} 条用例。{len(sections)} 对包含 layout 数组，共 {views} 张已量布局。"
        f"面板清单 {len(panels)} 项，其中 {len(panels)-len(active)} 项属服务或联网入口。"
        f"其余 {len(active)} 项中，{observed} 项已有实测关联。关联数不表示操作已全部覆盖。",
        "",
        "顶层位置和取色见 [工作区](interaction/workspace.md)，此记录用 areas 存放矩形。",
        "",
        "## 面板入口",
        "",
        "入口状态取自普通像素层、无选区时的窗口菜单。没有固定菜单项的面板，可能只在特定任务空间出现。",
        "",
        "| 中文名或接口名 | ID | 入口 | 记录 |",
        "| --- | --- | --- | --- |",
    ]
    state = {"hidden": "隐藏", "on": "可用", "off": "灰显"}
    for panel in panels:
        command = menus.get(panel.get("menu"))
        status = state.get(command["states"][2], "没看清") if command else "未对应"
        refs = "、".join(link(n) for n in panel.get("observations", []))
        if panel.get("scope") == "excluded":
            refs = "仅记入口"
        rows.append(f"| {panel['label']} | `{panel['id']}` | {status} | {refs or '未测'} |")
    rows += [
        "",
        "## 窗口、面板及其他布局",
        "",
        "布局数按 JSON 的 layout 逐张统计，包含不同页签和状态。"
        "最小、拉宽列仅计截图名以 -min、-wide 结尾的布局。0 表示没有该后缀的记录，不能据此断定宽度固定。"
        "菜单列只统计同一份记录中 menuGroups 的一级命令，不含分隔线。"
        "属性面板分状态记录的菜单见 [调整属性](interaction/properties-adjustments.md)。",
        "",
        "| 记录 | 用例 | 布局 | 最小 | 拉宽 | 菜单 |",
        "| --- | ---: | ---: | ---: | ---: | ---: |",
        *sections,
    ]
    return "\n".join(rows) + "\n"


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("root", type=Path)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    path = args.root / "appearance.md"
    body = render(args.root)
    if args.check:
        if path.read_text(encoding="utf-8") != body:
            raise SystemExit("Stale appearance index")
    else:
        path.write_text(body, encoding="utf-8", newline="\n")

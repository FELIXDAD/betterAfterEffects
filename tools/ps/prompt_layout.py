"""Group numeric warning windows by measured controls, including differing OK positions."""
import argparse
from collections import Counter, defaultdict
import json
from pathlib import Path

from PIL import Image, ImageChops


TITLES = {"警告图标": "Warning Icon", "范围说明": "Range Message", "确定": "OK"}


def line_boxes(image, rect):
    x, y, width, height = (round(n * 144 / 96) for n in rect)
    message = image.crop((x, y, x + width, y + height)).convert("RGB")
    diff = ImageChops.difference(message, Image.new("RGB", message.size, "white"))
    mask = diff.point([255 if c >= 10 else 0 for c in range(256)] * 3)
    result = []
    start = None
    for row, active in enumerate([*mask.getprojection()[1], 0]):
        if active and start is None:
            start = row
        if not active and start is not None:
            left, _, right, _ = mask.crop((0, start, width, row)).getbbox()
            bounds = [x + left, y + start, right - left, row - start]
            result.append([round(n * 96 / 144, 2) for n in bounds])
            start = None
    return result


def collect(root, shots):
    samples = defaultdict(list)
    templates = {}
    for path in sorted((root / "interaction").glob("*.json")):
        data = json.loads(path.read_text(encoding="utf-8"))
        cases = {row["id"]: row for row in data["cases"]}
        for view in data.get("layout", []):
            controls = view.get("controls", [])
            if not any(c.get("label") == "范围说明" for c in controls):
                continue
            case, name = cases[view["case"]], view["screenshot"]
            if name not in {case.get("screenshot"), case.get("prompt", {}).get("screenshot")}:
                raise ValueError(f"Missing prompt link for {name}")
            by_name = {c["label"]: c for c in controls}
            if len(controls) != 3 or by_name.keys() != TITLES.keys():
                raise ValueError(f"Unexpected controls for {name}")
            native = [dict(by_name[zh], en=en) for zh, en in TITLES.items()]
            width, height = view["sizePx"]
            key = (height, width, native[2]["rect"][0])
            template = dict(sizePx=view["sizePx"], size=view["size"], controls=native)
            if templates.setdefault(key, template) != template:
                raise ValueError(f"Different native metrics for {name}")
            with Image.open(shots / name) as image:
                if image.size != (width, height):
                    raise ValueError(f"Unexpected prompt size for {name}")
                lines = line_boxes(image, native[1]["rect"])
                title = image.convert("RGB").getpixel((width // 2, 23))
            sample = dict(case=case["id"], record=path.stem, screenshot=name,
                          titleSample="#%02X%02X%02X" % title)
            if len(lines) == 2:
                sample["lines"] = lines
            elif len(lines) == 1 and lines[0][3] == native[1]["rect"][3]:
                # The entire message box was detected as a single band.
                sample["lines"] = None
            else:
                raise ValueError(f"Review message line detection for {name}")
            samples[key].append(sample)
    return [dict(id=f"PS-WARN-{i:02}", **templates[key], samples=samples[key])
            for i, key in enumerate(sorted(templates), 1)]


def coords(rect):
    return ", ".join(map(str, rect))


def render(groups):
    heights = Counter()
    visible, partial = [], []
    size_set = set()
    for group in groups:
        width, height = group["sizePx"]
        size_set.add((width, height))
        heights[height] += len(group["samples"])
        for row in group["samples"]:
            (visible if row["lines"] else partial).append(row)
    title_colors = Counter(row["titleSample"] for row in visible)
    lines = [
        "# 数值越界提示的两种窗口",
        "",
        "Photoshop 27.3.1，Windows 11，简体中文，144 DPI。"
        "本表汇总已有的工具选项、调整、滤镜和面板输入记录。只统计有范围说明窗口的截图。"
        "自动截断、滑块端点和没有弹窗的输入仍在各自的记录里。",
        "",
        f"共 {sum(heights.values())} 次弹窗、{len(size_set)} 种窗口尺寸、{len(groups)} 组控件布局。"
        "分组号只用于查表。每个样本保留原操作编号和本机截图名。"
        "[JSON](numeric-prompts.json) 包含每个控件的中英文名、矩形、启用状态和系统字体，以及每条提示中两行文字的可见范围。",
        "",
        "## 控件位置",
        "",
        f"- 高 191 物理像素的窗口有 {heights[191]} 个。系统报告 Tahoma 12 px。"
        "图标和说明都从 y = 40 px 开始。确定按钮顶边 y = 88 px，宽 84、高 22 px。",
        f"- 高 260 物理像素的窗口有 {heights[260]} 个。系统报告 Microsoft YaHei UI 11.33 px。"
        "图标和说明均从 y = 56.67 px 开始。确定按钮顶边 y = 126 px，宽 83.33、高 26.67 px。",
        "- 特殊模糊的两个样本与部分扭曲、像素化滤镜同为 427 × 260 物理像素。"
        "特殊模糊的确定按钮在 x = 176 px，另 11 个样本在 x = 174 px。只看窗口宽高会漏掉这个差别。",
        "",
        "矩形为左、上、宽、高，以本机截图左上角为原点，折算到 100%。"
        "字体按系统 lfHeight 的绝对值折算，中文替补字形没看清。"
        "说明框内按与白底任一通道相差至少 10 级的像素逐行测量，不收录说明原文。",
        "",
        "| 组 | 物理宽 × 高 | 图标 | 说明框 | 确定 | 次数 |",
        "| --- | --- | --- | --- | --- | ---: |",
    ]
    for group in groups:
        width, height = group["sizePx"]
        icon, message, ok = [coords(c["rect"]) for c in group["controls"]]
        lines.append(f"| {group['id']} | {width} × {height} | {icon} | {message} | {ok} "
                     f"| {len(group['samples'])} |")
    lines += [
        "",
        "## 可见文字与取色",
        "",
        f"有 {len(visible)} 张图可以分出两行。另有 {len(partial)} 张未能在系统说明框内分离两行，"
        "只用系统位置，文字可见范围记为 null。标题栏颜色在物理 x = 窗口宽度除以二向下取整、y = 23 处读取。"
        "能分出两行的截图中，" + "、".join(f"{count} 张读到 {color}" for color, count in title_colors.items())
        + "。另列没分出两行的截图，不用它们推断稳定状态下的颜色。",
        "",
    ]
    for row in partial:
        lines.append(f"- [{row['case']}](interaction/{row['record']}.md) · "
                     f"{row['screenshot']} · {row['titleSample']}")
    lines += [
        "",
        "## 操作用例",
        "",
        "每条编号链接到操作记录。原值、输入、确认方式和确认后的值按原记录核对。"
        "范围提示没有标明来源字段的样本，只计入窗口外观。",
        "",
        "| 组 | 操作用例 | 本机截图 | 第一行文字 | 第二行文字 |",
        "| --- | --- | --- | --- | --- |",
    ]
    for group in groups:
        for row in group["samples"]:
            first, second = map(coords, row["lines"]) if row["lines"] else ("没看清", "没看清")
            lines.append(f"| {group['id']} | [{row['case']}](interaction/{row['record']}.md) "
                         f"| {row['screenshot']} | {first} | {second} |")
    return "\n".join(lines) + "\n"


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("root", type=Path)
    parser.add_argument("--shots", required=True, type=Path)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    groups = collect(args.root, args.shots)
    result = dict(dpi=144, groups=groups)
    outputs = {"md": render(groups), "json": json.dumps(result, ensure_ascii=False, indent=2) + "\n"}
    for extension, content in outputs.items():
        path = args.root / ("numeric-prompts." + extension)
        if args.check:
            if path.read_text(encoding="utf-8") != content:
                raise ValueError(f"Stale prompt measurements: {path}")
        else:
            path.write_text(content, encoding="utf-8", newline="\n")
    print(f"{len(groups)} layouts, {sum(len(group['samples']) for group in groups)} prompts")

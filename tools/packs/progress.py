#!/usr/bin/env python3
"""How much of Illustrator, Premiere and Photoshop BAI, BPR and BPS have, counted from the code.

The lists are docs/reference/ai/*.json (menus, tools, panels, effects, script objects),
docs/spec/pr/*.md (features), docs/reference/pr/*.json and docs/reference/ps/*.json. Whoever does an entry says so
where the code registers it, in a comment with the entry's ID in backquotes:

    // Covers: `ai:menu/group`, `ai:menu/ungroup`
    // Covers in part: `pr:PR-TL-005`: no smooth scrolling yet

Nobody writes the numbers. An ID no list has is an error, and so is "in part" without
what is missing.

    progress.py             print the table
    progress.py --check     errors only (CI: tools/ci/test_packs.py)
    progress.py --write     docs/packs-progress.md (when dev is merged into dev-0.3)
    progress.py --open ai:menu    the IDs of a list nobody has done
    progress.py --all ai:menu     every ID of a list
"""

import argparse
import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools/ai/reference"), str(ROOT / "tools/packs")]
import size  # noqa: E402
from build_ai_reference import is_dynamic_menu_path  # noqa: E402 (made the lists)

OUT = "docs/packs-progress.md"
LEFT_OUT = "tools/packs/left_out.txt"
# (prefix, its name in the table)
LISTS = [
    ("ai:menu", "Illustrator 菜单命令"),
    ("ai:tool", "Illustrator 工具"),
    ("ai:panel", "Illustrator 面板"),
    ("ai:effect", "Illustrator 效果"),
    ("ai:property", "Illustrator 脚本属性"),
    ("ai:method", "Illustrator 脚本方法"),
    ("pr:feature", "Premiere 功能条目"),
    ("pr:menu", "Premiere 菜单命令"),
    ("pr:tool", "Premiere 工具"),
    ("pr:panel", "Premiere 面板"),
    ("ps:menu", "Photoshop 菜单命令"),
    ("ps:tool", "Photoshop 工具"),
    ("ps:panel", "Photoshop 面板"),
    ("ps:filter", "Photoshop 滤镜和调整"),
]
NAMES = dict(LISTS)
TAG = re.compile(r"^\s*(?://+!?|#+)\s*Covers( in part)?:\s*(.*)$")
IDS = re.compile(r"`([^`]+)`")


def leaves(node, path=()):
    for n in node:
        if n.get("type") == "submenu":
            yield from leaves(n.get("children", []), (*path, n["label"]))
        elif n.get("type") != "separator":
            yield path, n


def illustrator(folder):
    """ID -> label of everything in docs/reference/ai."""
    read = lambda name: json.loads((folder / name).read_text(encoding="utf-8"))
    out = {}
    for path, item in leaves(read("menus.json")["menus"]):
        # The installed libraries, workspaces and scripts.
        if is_dynamic_menu_path([*path, item["label"]]):
            continue
        name = item["id"] or f"#{item['commandId']}"
        # (Two commands are in two menus.)
        out[f"ai:menu/{name}"] = " ▸ ".join([*path, item["label"]])
    lists = read("panels-tools.json")
    for tool in lists["toolbars"]["default"]:
        out[f"ai:tool/{tool['id']}"] = tool["id"]
    for entry in lists["window_panels"]:
        inner = entry["children"] if entry.get("label") == "文字" else []
        panels = [entry] if entry["type"] == "panel_or_command" else inner
        for panel in panels:
            out[f"ai:panel/{panel['id'] or panel['label']}"] = panel["label"]
    effects = read("effects.json")
    groups = [*effects["illustrator_effects"], *effects["photoshop_effects"]]
    for item in [*effects["top_commands"], *(i for g in groups for i in g["items"])]:
        out[f"ai:effect/{item['id']}"] = item["label"]
    for name, thing in read("dom.json")["objects"].items():
        for prop in thing["properties"]:
            out[f"ai:property/{name}.{prop['name']}"] = ""
        for method in thing["methods"]:
            out[f"ai:method/{name}.{method}"] = ""
    return out


def premiere(root):
    """ID -> title of the features, and of what docs/reference/pr has."""
    out = {}
    title = re.compile(r"^### (PR-[A-Z]+-\d+) · (.*)$", re.M)
    for file in sorted((root / "docs/spec/pr").glob("*.md")):
        for m in title.finditer(file.read_text(encoding="utf-8")):
            out[f"pr:feature/{m[1]}"] = m[2]
    return {**out, **plain(root, "pr")}


def plain(root, app):
    """ID -> label of what docs/reference/<app> has: `menus.json` with an array `menus` …"""
    out = {}
    for kind in ("menu", "tool", "panel", "filter"):
        path = root / "docs/reference" / app / f"{kind}s.json"
        if path.exists():
            for item in json.loads(path.read_text(encoding="utf-8"))[f"{kind}s"]:
                out[f"{app}:{kind}/{item['id']}"] = item.get("label", "")
    return out


def full_id(name):
    """`pr:PR-TL-001` is short for `pr:feature/PR-TL-001`."""
    return f"pr:feature/{name[3:]}" if name.startswith("pr:PR-") else name


def tags(files):
    """(ID, what is missing or None, place) of every tag, and what is wrong with some."""
    found, errors = [], []
    for name, text in files:
        for number, line in enumerate(text.splitlines(), 1):
            m = TAG.match(line)
            if not m:
                continue
            place = f"{name}:{number}"
            part, rest = m[1] is not None, m[2]
            ids = IDS.findall(rest)
            missing = IDS.sub("", rest).strip(" ,:")
            if not ids:
                errors.append(f"{place}: no ID in backquotes")
            if part and not missing:
                errors.append(f"{place}: “in part” has to say what is missing")
            if not part and missing:
                errors.append(f"{place}: “{missing}”: is it “Covers in part”?")
            found.extend((full_id(i), missing if part else None, place) for i in ids)
    return found, errors


def left_out(text):
    """ID -> reason of the lines `ID<tab>reason`."""
    out = {}
    for line in text.splitlines():
        if line.strip() and not line.startswith("#"):
            name, _, reason = line.partition("\t")
            out[full_id(name.strip())] = reason.strip()
    return out


def code(root):
    """The tracked sources that make the programs, without tests."""
    listed = subprocess.run(
        ["git", "ls-files", "-z", "--", "crates/*.rs", "apps/*.rs", "crates/*.js"],
        cwd=root, check=True, capture_output=True,
    ).stdout.decode()
    for name in filter(None, listed.split("\0")):
        if "/tests/" in name or name.endswith("tests.rs"):
            continue
        text = (root / name).read_text(encoding="utf-8")
        if "Covers" in text:
            yield name, text


def count(entries, found, out):
    """List -> [done, in part, open, left out], the parts and the errors."""
    done, parts, errors = set(), {}, []
    for name, missing, place in found:
        if name not in entries:
            errors.append(f"{place}: no list has `{name}`")
        elif missing:
            parts.setdefault(name, []).append((missing, place))
        else:
            done.add(name)
    for name, reason in out.items():
        if name not in entries:
            errors.append(f"{LEFT_OUT}: no list has `{name}`")
        if not reason:
            errors.append(f"{LEFT_OUT}: `{name}` has no reason")
        if name in done or name in parts:
            errors.append(f"{LEFT_OUT}: `{name}` is done after all")
    table = {}
    for name in entries:
        row = table.setdefault(name.split("/")[0], [0, 0, 0, 0])
        # In part somewhere is in part.
        kind = 1 if name in parts else 0 if name in done else 3 if name in out else 2
        row[kind] += 1
    return table, parts, errors


def markdown(entries, table, parts, out):
    lines = [
        "# BAI、BPR、BPS 做了多少",
        "",
        "> `python3 tools/packs/progress.py --write` 从代码里数出来的，不要手改。",
        "> 怎么在代码里标，见 [packs.md](packs.md) 第 8 节；每天并 `dev` 的时候更新一次。",
        "",
        "| 清单 | 条数 | 做完 | 一部分 | 没做 | 不做 |",
        "|---|---:|---:|---:|---:|---:|",
    ]
    for prefix, name in LISTS:
        if prefix in table:
            done, part, open_, never = table[prefix]
            lines.append(f"| {name} | {done + part + open_ + never} | {done} | {part} | {open_} | {never} |")
        else:
            lines.append(f"| {name} | 还没采 | | | | |")
    named = lambda name: f"`{name}`" + (f"（{entries[name]}）" if entries[name] else "")
    lines += ["", "## 体积", "", *size.section(ROOT)]
    if parts:
        lines += ["", "## 做了一部分的，差什么", ""]
        for name, missing in sorted(parts.items()):
            lines.append(f"- {named(name)}：" + "；".join(m for m, _ in missing))
    if out:
        lines += ["", "## 不做的", ""]
        lines += [f"- {named(name)}：{reason}" for name, reason in sorted(out.items())]
    return "\n".join(lines) + "\n"


def every_entry():
    return {**illustrator(ROOT / "docs/reference/ai"), **premiere(ROOT), **plain(ROOT, "ps")}


def everything():
    """The lists, the tags, what is left out, the table, the parts and the errors."""
    entries = every_entry()
    found, errors = tags(code(ROOT))
    out = left_out((ROOT / LEFT_OUT).read_text(encoding="utf-8"))
    table, parts, more = count(entries, found, out)
    return entries, found, out, table, parts, errors + more


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--check", action="store_true")
    p.add_argument("--write", action="store_true")
    p.add_argument("--open", metavar="LIST")
    p.add_argument("--all", metavar="LIST")
    args = p.parse_args()
    entries, found, out, table, parts, errors = everything()
    if args.all:
        print("\n".join(f"{n}\t{t}" for n, t in entries.items() if n.startswith(args.all + "/")))
        return 0
    if args.open:
        have = {name for name, *_ in found} | set(out)
        left = [n for n in entries if n.startswith(args.open + "/") and n not in have]
        print("\n".join(f"{n}\t{entries[n]}" for n in left))
        return 0
    text = markdown(entries, table, parts, out)
    if args.write and not errors:
        (ROOT / OUT).write_text(text, encoding="utf-8")
    elif not args.check:
        print(text, end="")
    for e in errors:
        print(e, file=sys.stderr)
    return 1 if errors else 0


if __name__ == "__main__":
    sys.exit(main())

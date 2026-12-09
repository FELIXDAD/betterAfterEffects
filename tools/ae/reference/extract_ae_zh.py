#!/usr/bin/env python3
"""Chinese names and popup options of AE's effects, from AE's own string
tables (read-only), for the effect property trees of the English export.

    python3 tools/ae/reference/extract_ae_zh.py \
        --ae docs/reference/ae/effects-26.2-mac.jsonl \
        --app "/Applications/Adobe After Effects 2026" \
        --out docs/reference/ae/effects-26.2-mac-zh.jsonl

Each effect plug-in carries its English strings as `$$$/AE/<Plugin>/LStr/NNNN=
text` (popups as `A|B|C`); AE's zh_CN dictionary has the same keys. A
parameter's Chinese is the dictionary entry of the key whose English is the
parameter's name, in the effect's own plug-in (its About string starts
with the effect's name). Effects whose plug-ins keep their strings
elsewhere (CycoreFX, Keylight…) are left out.
"""
import argparse
import json
import os
import re
from collections import defaultdict

KEY = re.compile(rb"\$\$\$/AE/([A-Za-z0-9_ ]+)/LStr/(\d+)=([^\x00]*)")


def plugin_strings(root):
    """English strings by plug-in: {plugin: {key: text}}."""
    out = defaultdict(dict)
    for dirpath, _, files in os.walk(root):
        for name in files:
            path = os.path.join(dirpath, name)
            if "/Contents/MacOS/" not in path:
                continue
            data = open(path, "rb").read()
            for m in KEY.finditer(data):
                plugin = m.group(1).decode()
                key = f"$$$/AE/{plugin}/LStr/{m.group(2).decode()}"
                out[plugin][key] = m.group(3).decode("utf-8", "replace")
    return out


def dictionary(path):
    out = {}
    for line in open(path, encoding="utf-8", errors="replace"):
        m = re.match(r'"(\$\$\$/[^=]+)=(.*)"\s*$', line.strip())
        if m:
            out[m.group(1)] = m.group(2)
    return out


def walk(props):
    for p in props:
        yield p
        yield from walk(p.get("properties", []))


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--ae", required=True)
    ap.add_argument("--app", required=True)
    ap.add_argument("--out", required=True)
    args = ap.parse_args()
    strings = plugin_strings(os.path.join(args.app, "Plug-ins"))
    zh = dictionary(os.path.join(
        args.app, "Adobe After Effects 2026.app/Contents/Dictionaries/zh_CN/after_effects_zh_CN.dat"))
    out, missed = [], 0
    for line in open(args.ae, encoding="utf-8"):
        effect = json.loads(line)
        names = {p.get("name") for p in walk(effect["properties"]) if p.get("name", "").strip()}
        # The effect's own plug-in: its first string (the About text) starts
        # with the effect's name, or the plug-in is named after it. Among
        # those, the one whose strings name most of the parameters.
        title = effect["displayName"].lower()
        best, score = None, -1
        for plugin, table in strings.items():
            about = table.get(f"$$$/AE/{plugin}/LStr/0000", "").lower()
            if not (about.startswith(title) or plugin.replace("_", " ").lower() == title):
                continue
            n = len(names & set(table.values()))
            if n > score:
                best, score = plugin, n
        if not best:
            missed += 1
            continue
        by_text = {}
        for key, text in strings[best].items():
            if key in zh:
                by_text.setdefault(text, zh[key])
        props = []
        for p in walk(effect["properties"]):
            q = {"matchName": p.get("matchName"), "name": by_text.get(p.get("name"), "")}
            if p.get("dropdownOptions"):
                joined = "|".join(p["dropdownOptions"])
                if joined in by_text:
                    q["dropdownOptions"] = by_text[joined].split("|")
            props.append(q)
        out.append(json.dumps({"displayName": effect["displayName"], "matchName": effect["matchName"],
                               "category": effect["category"], "plugin": best, "properties": props},
                              ensure_ascii=False, separators=(",", ":")))
    open(args.out, "w", encoding="utf-8").write("\n".join(out) + "\n")
    print(f"{len(out)} effects with Chinese strings, {missed} without → {args.out}")


if __name__ == "__main__":
    main()

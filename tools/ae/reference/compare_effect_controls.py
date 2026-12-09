#!/usr/bin/env python3
"""Compares BAE's Effect Controls with AE's effect property trees.

The AE side is docs/reference/ae/effects-26.2-mac.jsonl: tools/ae/reference/
extract_ae_data.jsx with BAE_AE_ONLY_EFFECTS=1 in English AE 26.2 (macOS);
the Chinese comes from AE 26.2's own string tables
(extract_ae_zh.py → effects-26.2-mac-zh.jsonl), then from the AE 26.0
zh_CN export (docs/reference/ae/effects) for the plug-ins whose strings
are elsewhere; the BAE side is `cargo run -p bae-effects --example
effect_defs`.

    python3 tools/ae/reference/compare_effect_controls.py \
        --ae docs/reference/ae/effects-26.2-mac.jsonl \
        --ae-zh docs/reference/ae/effects-26.2-mac-zh.jsonl \
        --ae-zh docs/reference/ae/effects \
        --bae /private/tmp/bae-effect-defs.json \
        --out docs/effects/effect-controls.md

AE parameters are matched to BAE's by id: the number after the effect's
matchName (`ADBE Gaussian Blur 2-0003` is id 3). AE's scripting lists the
parameters flat: group starts and ends are NO_VALUE properties (an end
usually has an empty name).
"""
import argparse
import glob
import json
import math
import os
import re

# AE adds this group to every effect; it is not a parameter of the effect.
BUILT_IN = {"ADBE Effect Built In Params", "ADBE Effect Mask Parade"}


def load_ae(path):
    """Effects by matchName from a directory of category JSON files
    (docs/reference/ae/effects) or the extractor's
    effects_detailed_partial.jsonl."""
    if path.endswith(".jsonl"):
        records = [json.loads(line) for line in open(path, encoding="utf-8") if line.strip()]
    else:
        records = []
        for file in sorted(glob.glob(os.path.join(path, "*.json"))):
            records += json.load(open(file, encoding="utf-8")).get("effects", [])
    # The Effect menu: no animation-preset pseudo effects (no category) and
    # no hidden `_Obsolete` category.
    return {
        e["matchName"]: e
        for e in records
        if "matchName" in e and "properties" in e and e.get("category") and not e["category"].startswith("_")
    }


def ae_params(effect):
    """(id, property) in panel order, nested groups flattened."""
    out = []
    prefix = effect["matchName"] + "-"

    def walk(props):
        for p in props:
            if p.get("matchName") in BUILT_IN:
                continue
            if p.get("propertyType", "PROPERTY") == "PROPERTY":
                m = p.get("matchName", "")
                n = m[len(prefix):] if m.startswith(prefix) else m.rsplit("-", 1)[-1]
                if re.fullmatch(r"\d+", n):
                    out.append((int(n), p))
            else:
                walk(p.get("properties", []))

    walk(effect["properties"])
    return out


def kind_of(param):
    return param.get("kind", "?")


def compatible(ae, bae):
    """Whether AE's property can be BAE's parameter kind."""
    vt, kind = ae.get("propertyValueType"), kind_of(bae)
    if vt == "OneD":
        if kind == "popup":
            return bool(ae.get("dropdownOptions")) or ae.get("minValue") == 1
        if kind == "checkbox":
            return ae.get("minValue") == 0 and ae.get("maxValue") == 1
        return kind in ("slider", "angle")
    return {
        "TwoD": ("point",),
        "TwoD_SPATIAL": ("point",),
        "ThreeD": ("point3d",),
        "ThreeD_SPATIAL": ("point3d",),
        "COLOR": ("color",),
        "LAYER_INDEX": ("layer",),
        "MASK_INDEX": ("path",),
        "NO_VALUE": ("group_start", "group_end", "button", "display"),
        "CUSTOM_VALUE": ("curve_points", "arbitrary_data", "display", "button", "text"),
    }.get(vt, ()).__contains__(kind)


def number(v):
    if isinstance(v, bool):
        return float(v)
    if isinstance(v, (int, float)):
        return float(v)
    if isinstance(v, dict):
        # BAE values are tagged: {"type": "float", "value": 0.0}.
        return number(v.get("value"))
    return None


def close(a, b):
    a, b = number(a), number(b)
    return a is not None and b is not None and math.isclose(a, b, rel_tol=1e-4, abs_tol=1e-4)


def bae_range(param):
    if "valid_min" in param:
        return param["valid_min"], param["valid_max"]
    return None


def bae_options(param):
    return param.get("options")


def compare(ae_effect, ae_zh_effects, bae):
    d = bae["def"]
    rows = []
    ae_list = ae_params(ae_effect)
    ae_by_id = dict(ae_list)
    # Chinese from the first source that names the parameter.
    zh_by_id = {}
    for source in ae_zh_effects:
        for i, p in ae_params(source):
            if p.get("name", "").strip() and i not in zh_by_id:
                zh_by_id[i] = p
    bae_list = d["params"]
    bae_by_id = {p["id"]: p for p in bae_list}
    names_zh = dict(bae.get("param_names_zh", []))
    options_zh = dict(bae.get("param_options_zh", []))

    for i, p in ae_list:
        if i not in bae_by_id:
            rows.append(("missing", i, f"{p.get('name')} ({p.get('propertyValueType')})"))
    for p in bae_list:
        # Hidden values of BAE's own (drawn by a custom control) have no row.
        if p["id"] not in ae_by_id and not p.get("flags", {}).get("hidden"):
            rows.append(("extra", p["id"], f"{p['name']} ({kind_of(p)})"))
    common_ae = [i for i, _ in ae_list if i in bae_by_id]
    common_bae = [p["id"] for p in bae_list if p["id"] in ae_by_id]
    if common_ae != common_bae:
        rows.append(("order", "", f"AE {common_ae} / BAE {common_bae}"))
    for i, ap in ae_list:
        bp = bae_by_id.get(i)
        if bp is None:
            continue
        vt = ap.get("propertyValueType")
        if not compatible(ap, bp):
            rows.append(("kind", i, f"{bp['name']}: AE {vt}, BAE {kind_of(bp)}"))
        if vt == "NO_VALUE" and ap.get("name") == "" and kind_of(bp) != "group_end":
            rows.append(("kind", i, f"{bp['name']}: AE group end, BAE {kind_of(bp)}"))
        # A group end has no row: its name is never shown.
        if ap.get("name", "").strip() and ap["name"] != bp["name"] and kind_of(bp) != "group_end":
            rows.append(("name", i, f"AE “{ap['name']}”, BAE “{bp['name']}”"))
        zp = zh_by_id.get(i)
        if zp and zp.get("name", "").strip() and zp["name"] != names_zh.get(i, bp["name"]) and kind_of(bp) != "group_end":
            rows.append(("name_zh", i, f"AE “{zp['name']}”, BAE “{names_zh.get(i, '—')}”"))
        if vt in ("OneD",) and "defaultValue" in ap and bp.get("default") is not None:
            if not close(ap["defaultValue"], bp["default"]) and kind_of(bp) != "popup":
                rows.append(("default", i, f"{bp['name']}: AE {ap['defaultValue']}, BAE {bp['default']}"))
            if kind_of(bp) == "popup" and number(bp["default"]) != number(ap["defaultValue"]):
                rows.append(("default", i, f"{bp['name']}: AE {ap['defaultValue']}, BAE {bp['default']}"))
        r = bae_range(bp)
        if r and "minValue" in ap and "maxValue" in ap:
            if not (close(ap["minValue"], r[0]) and close(ap["maxValue"], r[1])):
                rows.append(("range", i, f"{bp['name']}: AE {ap['minValue']}…{ap['maxValue']}, BAE {r[0]}…{r[1]}"))
        opts = bae_options(bp)
        if ap.get("dropdownOptions") and opts is not None:
            ae_opts = [o for o in ap["dropdownOptions"] if o != "(-"]
            if ae_opts != [o for o in opts if o != "(-"]:
                rows.append(("options", i, f"{bp['name']}: AE {ae_opts}, BAE {opts}"))
            zo = (zp or {}).get("dropdownOptions")
            if zo and options_zh.get(i) and [o for o in zo if o != "(-"] != [o for o in options_zh[i] if o != "(-"]:
                rows.append(("options_zh", i, f"{bp['name']}: AE {zo}, BAE {options_zh[i]}"))
    custom = [
        (i, p.get("name"), p.get("propertyValueType"), kind_of(bae_by_id[i]) if i in bae_by_id else "—")
        for i, p in ae_list
        if p.get("propertyValueType") == "CUSTOM_VALUE"
    ]
    return rows, custom


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--ae", required=True)
    ap.add_argument("--ae-zh", required=True, action="append",
                    help="Chinese property trees, most authoritative first (repeatable)")
    ap.add_argument("--bae", required=True)
    ap.add_argument("--out", required=True)
    args = ap.parse_args()
    ae = load_ae(args.ae)
    ae_zh = [load_ae(path) for path in args.ae_zh]
    bae = {e["def"]["match_name"]: e for e in json.load(open(args.bae, encoding="utf-8"))}

    kinds = ["missing", "extra", "order", "kind", "default", "range", "options", "name", "name_zh", "options_zh"]
    summary, sections, customs = [], [], []
    for mn, effect in sorted(ae.items(), key=lambda kv: (kv[1].get("category", ""), kv[1].get("displayName", ""))):
        if mn not in bae:
            summary.append((effect.get("category", ""), effect.get("displayName", mn), mn, None))
            continue
        rows, custom = compare(effect, [z[mn] for z in ae_zh if mn in z], bae[mn])
        counts = {k: sum(1 for r in rows if r[0] == k) for k in kinds}
        summary.append((effect.get("category", ""), effect.get("displayName", mn), mn, counts))
        if rows:
            sections.append((effect.get("displayName", mn), mn, rows))
        for c in custom:
            customs.append((effect.get("displayName", mn), mn) + c)

    labels = {
        "missing": "缺参数", "extra": "多参数", "order": "顺序", "kind": "类型", "default": "默认值",
        "range": "范围", "options": "菜单项", "name": "英文名", "name_zh": "中文名", "options_zh": "中文菜单项",
    }
    out = ["# 效果控件和 AE 的差异", "",
           "由 `tools/ae/reference/compare_effect_controls.py` 生成：AE 26.2 的效果属性树（脚本导出）对照 BAE 的效果定义。"
           "按参数 id 对照。AE 的脚本看不到组在面板里默认展开还是折叠，也看不到自定义控件的样子，这两项对照截图。", "",
           "## 现状", "",
           f"AE 效果菜单里的 {len(summary)} 个效果（应用时会弹框的 Apply Color LUT、Numbers 等没有导出），"
           f"BAE 没有的 {sum(1 for x in summary if x[3] is None)} 个，有差异的 {len(sections)} 个。", "",
           "| 项 | 参数个数 | 效果个数 |", "|---|---:|---:|"]
    for k in kinds:
        n = sum(x[3][k] for x in summary if x[3])
        e = sum(1 for x in summary if x[3] and x[3][k])
        out.append(f"| {labels[k]} | {n} | {e} |")
    out += ["",
           "## 汇总", "",
           "| 类别 | 效果 | matchName | " + " | ".join(labels[k] for k in kinds) + " |",
           "|---|---|---|" + "---:|" * len(kinds)]
    for cat, name, mn, counts in summary:
        if counts is None:
            out.append(f"| {cat} | {name} | `{mn}` | BAE 没有 |" + " |" * (len(kinds) - 1))
        else:
            out.append(f"| {cat} | {name} | `{mn}` | " + " | ".join(str(counts[k] or "") for k in kinds) + " |")
    out += ["", "## AE 的自定义控件（CUSTOM_VALUE）", "",
            "| 效果 | matchName | id | AE 名称 | BAE 控件 |", "|---|---|---:|---|---|"]
    for name, mn, i, pname, _, kind in customs:
        out.append(f"| {name} | `{mn}` | {i} | {pname} | {kind} |")
    out += ["", "## 逐个效果的差异", ""]
    for name, mn, rows in sections:
        out += [f"### {name} (`{mn}`)", "", "| 项 | id | 说明 |", "|---|---:|---|"]
        for kind, i, text in rows:
            out.append(f"| {labels[kind]} | {i} | {text.replace('|', '¦')} |")
        out.append("")
    open(args.out, "w", encoding="utf-8").write("\n".join(out) + "\n")
    print(f"{len(summary)} effects, {len(sections)} with differences, {len(customs)} custom controls → {args.out}")


if __name__ == "__main__":
    main()

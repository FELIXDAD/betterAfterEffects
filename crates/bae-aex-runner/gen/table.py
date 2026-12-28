#!/usr/bin/env python3
"""Writes docs/reference/ae/plugin-interface.tsv: everything AE's interface has for a
plug-in, whether BAE has it, how it answers, where, whether there is a test and whether it
was compared with AE.

    cargo test -p bae-aex-runner --lib interface::list -- --ignored --nocapture > suites.txt
    python3 gen/interface.py <after-effects-sys dir> suites.txt     # target/aex-interface-bae.tsv
    python3 gen/table.py

What reading the code says of an answer that is not whole is in gen/answers.tsv, by hand:
change a function, change its line there.
"""
import collections
import pathlib
import re

here = pathlib.Path(__file__).resolve().parent
crate = here.parent
root = crate.parent.parent
OUT = root / "docs/reference/ae/plugin-interface.tsv"

rows = [line.split("\t") for line in (root / "target/aex-interface-bae.tsv").read_text(encoding="utf-8").splitlines()[1:]]
ae = {}
for name, versions in re.findall(r'\(b"([^"]+)\\0", &\[([^\]]*)\]\)', (crate / "src/ae_suites.rs").read_text(encoding="utf-8")):
    ae[name] = [int(v) for v in versions.split(",") if v.strip()]
notes = {}
for line in (here / "answers.tsv").read_text(encoding="utf-8").splitlines():
    if line and not line.startswith("#"):
        owner, name, kind, text = line.split("\t")
        notes[owner, name] = kind, text

# ---- where a function is, and whether a test names it
MOD = re.compile(r"\n#\[cfg\(test\)\]\n(?:pub\((?:crate|super)\) )?mod tests")
code, tests = {}, ""
for path in sorted((crate / "src").rglob("*.rs")):
    if path.name in ("suite_table.rs", "interface.rs"):
        continue
    text = path.read_text(encoding="utf-8")
    if path.name in ("copy_test.rs", "transfer_test.rs", "using.rs"):
        tests += text
        continue
    parts = MOD.split(text, maxsplit=1)
    code[path.relative_to(crate / "src").as_posix()] = parts[0]
    tests += parts[1] if len(parts) > 1 else ""
for path in (crate / "tests").rglob("*.rs"):
    tests += path.read_text(encoding="utf-8")
examined = (crate / "tests/examiner/ae-26.2.1.tsv")
examined = examined.read_text(encoding="utf-8") if examined.exists() else ""
words = set(re.findall(r"\w+", tests))
line_of = {}
for file, text in code.items():
    for m in re.finditer(r"\bfn (\w+)", text):
        line_of.setdefault((file, m.group(1)), text.count("\n", 0, m.start()) + 1)
given = collections.defaultdict(list)
for file, text in code.items():
    for name, function in re.findall(r'"(\w+)",\s*(?:slot!\(\s*)?(?:\w+::)*(\w+)', text):
        given[name].append((file, function))
    for name, function in re.findall(r"^\s*(\w+):\s*(?:Some\()?\s*(?:\w+::)*([a-z_0-9]+)(?:::<[^>]*>)?\)?,\s*$", text, re.M):
        given[name].append((file, function))
# Tables by number: the suite's functions in their order.
order = {}
table = (crate / "src/suite_table.rs").read_text(encoding="utf-8")
names = re.findall(r'Fun \{ name: "(\w+)"', table)
for suite, version, functions in re.findall(r'SuiteFns \{ name: b"([^"]*)\\0", version: (\d+), fns: &\[([^\]]*)\]', table):
    order[suite, int(version)] = [names[int(i)] for i in functions.split(",") if i.strip()]
numbered = {}
for file, text in code.items():
    for constant, slots in re.findall(r"table\(\s*stubs_of\(ae::k(\w+?)Suite\),\s*&\[(.*?)\n\s*\],?\s*\)", text, re.S):
        for (suite, _), functions in order.items():
            if re.sub(r"\W", "", suite).startswith(constant):
                for slot, function in re.findall(r"\(\s*(\d+),\s*(?:slot!\(\s*)?(?:\w+::)*(\w+)", slots):
                    if int(slot) < len(functions):
                        numbered[suite, functions[int(slot)]] = file, function
    if "COLOR_SETTINGS_STUBS]" in text:
        functions = order["PF Color Settings Suite", max(v for s, v in order if s == "PF Color Settings Suite")]
        for slot, function in re.findall(r"table\[(\d+)\] = .*?\((\w+)\)", text):
            numbered["PF Color Settings Suite", functions[int(slot)]] = file, function
HOME = {"Keyframe": "keyframes", "Layer": "layers", "Comp": "comp.rs", "Item": "items", "Proj": "project", "Stream": "streams", "Dynamic Stream": "dynamic", "Layer Mask": "masks", "Mask Outline": "masks", "Camera": "camera", "Render": "render", "Layer Render Options": "render", "World": "render", "Collection": "collections"}


def place(owner, name):
    """file:line of what answers, and the function's name."""
    found = [numbered[owner, name]] if (owner, name) in numbered else given.get(name, [])
    if not found:
        return "", ""
    want = HOME.get(owner.replace("AEGP ", "").replace(" Suite", ""))
    file, function = next((f for f in found if want and want in f[0]), found[0])
    if (file, function) not in line_of:
        file = next((f for f, n in line_of if n == function), file)
    line = line_of.get((file, function))
    return (f"{file}:{line}" if line else file), function


def tested(owner, name, function):
    ambiguous = len(function) < 5 or function in ("value", "count", "index", "layer", "label", "frame", "parent", "delete")
    return "有" if name in words or name in examined or (function in words and not ambiguous) else ""


KIND = {"pretends": "假装成功", "nothing": "做了", "part": "一半", "other": "和 AE 不同", "none": "没做"}
GROUP = {
    "command": "命令", "parameter type": "参数类型", "parameter flag": "参数标志", "parameter UI flag": "参数界面标志", "parameter display flag": "参数显示标志",
    "out_flags": "输出标志", "out_flags2": "输出标志", "in_flags": "输入标志", "event": "事件", "event out_flags": "事件", "arbitrary data function": "自定义数据",
    "get_callback_addr": "回调", "get_platform_data": "平台数据", "pre-render out flag": "输出标志", "change flag": "参数标志", "callback": "回调", "field": "结构字段",
}
out = []
suites = collections.OrderedDict()
compared = set()
by_examiner = set(re.findall(r"\b(?:AEGPD?|PF)_\w+|\bget_platform_data\b|\bgaussian_kernel\b", examined))
for group, owner, version, name, has, where in rows:
    if group == "suite" and name != "*":
        suites.setdefault((owner, name), {})[int(version) if version.isdigit() else 0] = has
    if where or name in by_examiner:
        compared.add((owner, name))
for (owner, name), versions in suites.items():
    asked = [v for v in versions if v in ae.get(owner, [])]
    at = test = ""
    if not asked:
        state, how = "不用", "AE 26 也不给（Premiere 才有），BAE 照样不给"
    elif versions[max(asked)] != "yes":
        kind, how = notes.get((owner, name), ("none", ""))
        state = KIND[kind if kind == "none" else "none"]
        how = how if kind == "none" and how else "接口给，调用时返回错误，指针清零，日志写函数名"
    else:
        kind, how = notes.get((owner, name)) or notes.get((owner, "*")) or ("", "")
        state = KIND.get(kind, "做了")
        if kind == "nothing" and how:
            how = "不用做事：" + how
        older = [v for v in asked if versions[v] != "yes"]
        if older and not kind:
            how = "旧版本 " + " ".join(map(str, sorted(older))) + " 没有"
        at, function = place(owner, name)
        test = tested(owner, name, function)
    out.append(["接口函数", owner, " ".join(map(str, sorted(asked))), name, state, how, at, test, "量过" if (owner, name) in compared else ""])
for group, owner, version, name, has, where in rows:
    if group in ("suite", "group"):
        continue
    kind, how = notes.get((group, name), ("", ""))
    state = KIND[kind] if kind else "做了" if has == "yes" else "没做"
    at, function = place(owner, name) if group == "callback" and has == "yes" else ("", "")
    test = tested(owner, name, function) if has == "yes" else ""
    out.append([GROUP[group], owner, "", name, state, how or ("不填、不读" if group == "field" and has != "yes" else ""), at, test, "量过" if (owner, name) in compared else ""])
for line in (here / "beside.tsv").read_text(encoding="utf-8").splitlines():
    if line and not line.startswith("#"):
        out.append((line.split("\t") + [""] * 9)[:9])
stale = [k for k in notes if k[1] != "*" and not any(o[3] == k[1] for o in out)]
assert not stale, f"in answers.tsv, but not there: {stale}"
head = ["类", "属于", "AE 26 给的版本", "名字", "BAE", "怎么回应", "在哪（crates/bae-aex-runner/src）", "测试", "和 AE 26.2.1 比过"]
OUT.write_text("\n".join("\t".join(o) for o in [head, *out]) + "\n", encoding="utf-8")
count = collections.Counter(o[4] for o in out)
print(len(out), "条", dict(count), "量过", sum(1 for o in out if o[8]))
kinds = collections.OrderedDict()
for o in out:
    kinds.setdefault(o[0], collections.Counter())[o[4]] += 1
print("| 类 | 做了 | 一半 | 和 AE 不同 | 假装成功 | 没做 | 不用 |\n|---|---|---|---|---|---|---|")
for kind, c in kinds.items():
    print(f"| {kind} | " + " | ".join(str(c[s] or "") for s in ("做了", "一半", "和 AE 不同", "假装成功", "没做", "不用")) + " |")

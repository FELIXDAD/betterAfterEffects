#!/usr/bin/env python3
"""Reads BAE's logs (a user's, a run's) and says which rows of
docs/reference/ae/plugin-interface.tsv the plug-ins in them asked for in vain.

    python3 gen/from_log.py <log> [...]

A plug-in is named where the log has it (`[Glow]`, since 0.2.7), else by its process.
"""
import collections
import pathlib
import re
import sys

root = pathlib.Path(__file__).resolve().parents[3]
rows = [line.split("\t") for line in (root / "docs/reference/ae/plugin-interface.tsv").read_text(encoding="utf-8").splitlines()[1:]]
by_name = collections.defaultdict(list)
for row in rows:
    by_name[row[3]].append(row)
suites = {row[1]: row[2].split() for row in rows if row[0] == "接口函数"}

WHOSE = re.compile(r" \[([^\]]+)\](?: pid=\d+)?\s*$")
PID = re.compile(r"pid=(\d+)")
# What BAE says it has none of yet, and the rows that is.
NOT_YET = {
    "menu commands": "AEGP_InsertMenuCommand", "panels": "AEGP_RegisterCreatePanelHook", "3D renderers": "AEGP_RegisterArtisan", "kinds of files": "AEGP_RegisterIO",
    "trackers": "AEGP_RegisterTracker", "changed sound": "PF_Cmd_AUDIO_RENDER", "text in the Info panel": "PF_InfoDrawText", "steps in time": "PF_MoveTimeStep",
    "frames drawn again on request": "PF_ForceRerender",
}


def asked(line):
    """(what, its row in the table or none) of a line that says something was not there."""
    if m := re.search(r"callback not provided: (.+?) #\d+(?: \((\w+)[^)]*\))?", line):
        suite, name = m.groups()
        return f"{suite}: {name or 'a function that is written down nowhere'}", next((r for r in by_name.get(name, []) if r[1] == suite), None)
    if m := re.search(r"callback not provided: ([\w.]+)", line):
        name = m.group(1).split(".")[-1]
        return m.group(1), next(iter(by_name.get(name, [])), None)
    if m := re.search(r"suite not provided: (.+?) v(-?\d+)", line):
        suite, version = m.groups()
        if version in suites.get(suite, []):
            return f"{suite} v{version}", ["", suite, "", "", "做了", ""]
        known = "AE 也不给这个版本" if suite in suites else "AE 自己没有这套，是别的插件或别的程序的"
        return f"{suite} v{version}", ["", suite, "", "", "不用", known]
    if m := re.search(r"BAE has no (.+?) of plug-ins yet", line):
        return m.group(1), next(iter(by_name.get(NOT_YET.get(m.group(1), ""), [])), None)
    if m := re.search(r"(?:runner(?:-log)? bae_aex_runner|bae-aex-runner|bae_aex_runner): (.+?) at another time: it got the one of the frame", line):
        return f"{m.group(1)} at another time", ["", "", "", "", "和 AE 不同", "给的是这一帧的"]
    if m := re.search(r"AE plug-in not loaded: .*?([^\\/:]+)\.(?:aex|plugin)\S*: (.+)", line):
        return f"{m.group(1)} 装不上：{m.group(2)[:160]}", ["", "", "", "", "", ""]
    return None


found = collections.OrderedDict()
for path in sys.argv[1:]:
    for line in pathlib.Path(path).read_text(encoding="utf-8", errors="replace").splitlines():
        if not (what := asked(line)):
            continue
        name, pid = WHOSE.search(line), PID.search(line)
        who = name.group(1) if name else f"进程 {pid.group(1)}" if pid else ""
        entry = found.setdefault(what[0], [what[1], collections.OrderedDict()])
        if who:
            entry[1][who] = None
if not found:
    print("日志里没有“要了但没有”的。")
def rank(entry):
    """What BAE lacks first, what AE has not either last; then by how many asked."""
    what, (row, who) = entry
    state = row[4] if row else ""
    return ["没做", "假装成功", "和 AE 不同", "一半", "", "做了", "不用"].index(state), -len(who), what


for what, (row, who) in sorted(found.items(), key=rank):
    state = f"{row[4]}，{row[5]}".strip("，") if row else "总表里没有这一条"
    if row and row[4] == "做了":
        state = "写这份日志的版本还没有，现在有了"
    names = "、".join(list(who)[:6]) + (f" 等 {len(who)} 个" if len(who) > 6 else "")
    print(f"- {what}\n    {state}" + (f"\n    {names}" if names else ""))

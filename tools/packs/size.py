#!/usr/bin/env python3
"""How large BAE is with and without each pack, and the packs as programs of their own.

    size.py --build             builds each in release and prints `name<TAB>bytes`
    size.py --add 2026-12-27    adds such lines (stdin) to tools/packs/sizes.tsv
    size.py                     prints the table (docs/packs-progress.md has it)

The packs are the features of apps/bae, the programs the other folders in apps/: a new one
is measured as soon as it is there. The numbers that count are those of Windows, measured
on GitHub (.github/workflows/pack-sizes.yml) when dev is merged into dev-0.3.
"""

import argparse
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SIZES = "tools/packs/sizes.tsv"
MIB = 1 << 20
# What a pack may add to BAE (docs/packs.md 7a).
PACK = 3 * MIB


def builds(root):
    """(name, arguments for cargo, program) of all there are."""
    manifest = (root / "apps/bae/Cargo.toml").read_text(encoding="utf-8")
    features = re.search(r"^\[features\]\n(.*?)(?:^\[|\Z)", manifest, re.M | re.S)
    packs = sorted(re.findall(r"^([\w-]+)\s*=", features[1], re.M)) if features else []
    out = [("bae", ["-p", "bae"], "bae")]
    out += [(f"bae + {p}", ["-p", "bae", "--features", p], "bae") for p in packs]
    if len(packs) > 1:
        every = ",".join(packs)
        out.append(("bae + 全部", ["-p", "bae", "--features", every], "bae"))
    apps = sorted(p.parent.name for p in (root / "apps").glob("*/Cargo.toml"))
    return out + [(a, ["-p", a], a) for a in apps if a != "bae"]


def build(root):
    suffix = ".exe" if sys.platform == "win32" else ""
    for name, arguments, program in builds(root):
        subprocess.run(["cargo", "build", "--release", "--locked", *arguments], cwd=root, check=True)
        size = (root / "target/release" / (program + suffix)).stat().st_size
        print(f"{name}\t{size}", flush=True)


def read(text):
    """{day: {name: bytes}}, the days in their order."""
    days = {}
    for line in text.splitlines():
        if line and not line.startswith("#"):
            day, name, size = line.split("\t")
            days.setdefault(day, {})[name] = int(size)
    return dict(sorted(days.items()))


def add(text, day, lines):
    """`text` with the sizes of `day`, in place of those it had."""
    if not re.fullmatch(r"\d{4}-\d\d-\d\d", day):
        raise ValueError(f"no day: {day}")
    new = [line.split("\t") for line in lines if line.strip()]
    if not new or any(len(line) != 2 or not line[1].isdigit() for line in new):
        raise ValueError("lines of `name<TAB>bytes` are needed")
    kept = [line for line in text.splitlines() if not line.startswith(f"{day}\t")]
    return "\n".join([*kept, *(f"{day}\t{name}\t{size}" for name, size in new)]) + "\n"


def table(days):
    """The newest sizes, what is more than the time before, and what is too much."""
    if not days:
        return ["还没量过。"]
    *before, day = days
    now, last = days[day], days[before[-1]] if before else {}
    bae = now.get("bae")
    signed = lambda n: f"{n / MIB:+.2f}"
    lines = [
        f"{day} 在 GitHub 的 Windows 上量的（MiB）" + (f"，上次是 {before[-1]}。" if before else "。"),
        "",
        "| 程序 | 大小 | 比上次 | 比单独的 BAE |",
        "|---|---:|---:|---:|",
    ]
    too_much = []
    for name, size in now.items():
        more = size - bae if bae and name != "bae" else None
        grown = signed(size - last[name]) if name in last else ""
        lines.append(f"| {name} | {size / MIB:.2f} | {grown} | {'' if more is None else signed(more)} |")
        if more is None:
            continue
        packs = name.removeprefix("bae + ")
        if packs == name and more > 0:
            too_much.append(f"单独的 {name} 比 BAE 大 {more / MIB:.2f} MiB")
        elif packs not in (name, "全部") and more > PACK:
            too_much.append(f"{packs} 让 BAE 多了 {more / MIB:.2f} MiB，超过 {PACK // MIB} MiB")
    return lines + ["", *(f"- **超了**：{t}" for t in too_much)] if too_much else lines


def section(root):
    path = root / SIZES
    return table(read(path.read_text(encoding="utf-8")) if path.is_file() else {})


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--build", action="store_true")
    p.add_argument("--add", metavar="DAY")
    args = p.parse_args()
    if args.build:
        build(ROOT)
    elif args.add:
        path = ROOT / SIZES
        path.write_text(add(path.read_text(encoding="utf-8"), args.add, sys.stdin), encoding="utf-8")
    else:
        print("\n".join(section(ROOT)))


if __name__ == "__main__":
    main()

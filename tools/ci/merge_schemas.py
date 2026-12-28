#!/usr/bin/env python3
"""merge_schemas.py: settles a conflict in crates/bae-model/command-schemas.txt, in the middle of
a `git merge` or `git rebase`, and marks it as resolved. Compiles nothing.

A line of that file is a command, or a type that commands have in common, and stands for
itself. Git calls it a conflict when two people changed lines next to each other; here each line
goes to who changed it. Only where both changed the same one does it take the types to say what
is right: then this ends with 1, and `cargo xtask schemas` writes the file anew."""
import subprocess
import sys

FILE = "crates/bae-model/command-schemas.txt"


def lines(text):
    return dict(line.split("\t", 1) for line in text.splitlines() if "\t" in line)


def merged(base, ours, theirs):
    """The file, and the IDs both sides changed, each in its way."""
    base, ours, theirs = lines(base), lines(ours), lines(theirs)
    out, both = {}, []
    for key in base.keys() | ours.keys() | theirs.keys():
        was, a, b = base.get(key), ours.get(key), theirs.get(key)
        if a != b and was not in (a, b):
            both.append(key)
        # (Of a line both changed, ours: there is a file to go on with.)
        line = b if a == was else a
        if line is not None:
            out[key] = line
    # By bytes, as Rust sorts them.
    order = sorted(out, key=str.encode)
    return "".join(f"{key}\t{out[key]}\n" for key in order), sorted(both)


def main():
    git = lambda *args: subprocess.run(["git", *args], check=True, capture_output=True).stdout.decode()
    root = git("rev-parse", "--show-toplevel").strip()
    if not git("-C", root, "ls-files", "-u", "--", FILE):
        print("no conflict in", FILE)
        return 0
    sides = []
    for stage in (1, 2, 3):
        side = subprocess.run(["git", "-C", root, "show", f":{stage}:{FILE}"], capture_output=True)
        sides.append(side.stdout.decode() if side.returncode == 0 else "")
    text, both = merged(*sides)
    with open(f"{root}/{FILE}", "w", encoding="utf-8", newline="\n") as file:
        file.write(text)
    if both:
        print("both changed", ", ".join(both), "- run: cargo xtask schemas, then: git add", FILE)
        return 1
    git("-C", root, "add", "--", FILE)
    print("settled", FILE)
    return 0


if __name__ == "__main__":
    sys.exit(main())

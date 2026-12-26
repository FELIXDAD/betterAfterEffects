#!/usr/bin/env python3
"""Which source files of this repository have code in a program.

    dwarfdump --debug-line <program>.dSYM | linked.py <repository root> > linked.tsv

One line per file: path, how many of its lines made code."""
import collections, os, re, sys

root = sys.argv[1].rstrip("/") + "/"
NAME = re.compile(r'^\s*(?:file_names|include_directories)\[\s*(\d+)\](?:\s*=\s*"(.*)")?')
lines = collections.defaultdict(set)
dirs, files, current, rows = {}, {}, None, False
for text in sys.stdin:
    if text.startswith("0x"):
        part = text.split()
        if len(part) > 4:
            found = files.get(int(part[3]))
            if found and part[1] != "0":
                lines[found].add(int(part[1]))
        continue
    if text.startswith("debug_line["):
        dirs, files, current = {}, {}, None
        continue
    m = NAME.match(text)
    if m and m.group(2) is not None:
        dirs[int(m.group(1))] = m.group(2)
    elif m:
        current = [int(m.group(1)), None]
    elif current and text.lstrip().startswith("name:"):
        current[1] = text.split('"')[1]
    elif current and text.lstrip().startswith("dir_index:"):
        name, folder = current[1], dirs.get(int(text.split(":")[1]), "")
        path = name if name.startswith("/") else (folder + "/" + name if folder else name)
        # (Relative: to the folder cargo compiled in, for this workspace its root.)
        if path.startswith(root): path = path[len(root):]
        files[current[0]] = path if not path.startswith("/") and os.path.isfile(root + path) else None
        current = None
for path in sorted(lines):
    print(f"{path}\t{len(lines[path])}")

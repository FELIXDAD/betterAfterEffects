#!/usr/bin/env python3
"""Who takes how much: totals of `symdump`'s list by crate, by generic function and by function.

    sizemap.py <list.tsv> [--top N] [--section .text|__text] > map.md
"""
import argparse, re, collections

STD = {"core", "alloc", "std", "hashbrown", "compiler_builtins", "std_detect", "gimli", "addr2line", "miniz_oxide", "rustc_demangle", "backtrace"}
IDENT = re.compile(r"[A-Za-z_][A-Za-z0-9_]*(?=::)")


def strip_generics(n):
    """`a::b::<X>::c` / `a::b<X>::c` -> `a::b<..>::c`; keeps `<T as Trait>` heads readable."""
    out, depth, i = [], 0, 0
    while i < len(n):
        c = n[i]
        if c == "<" and not (i and n[i - 1] == "-"):
            if depth == 0:
                out.append("<..>" if i else "<")
                if i == 0:
                    # Head `<T as Trait>::f`: keep trait and method, shorten the type.
                    d, j = 0, 0
                    while j < len(n):
                        if n[j] == "<": d += 1
                        elif n[j] == ">" and n[j - 1] != "-":
                            d -= 1
                            if d == 0: break
                        j += 1
                    head = n[1:j]
                    k = split_as(head)
                    if k is None:
                        out = ["<" + strip_generics(head) + ">"]
                    else:
                        out = ["<_ as " + strip_generics(head[k + 4:]) + ">"]
                    i = j + 1
                    continue
            depth += 1
        elif c == ">" and i and n[i - 1] != "-" and depth:
            depth -= 1
        elif depth == 0:
            out.append(c)
        i += 1
    return "".join(out)


def split_as(head):
    d = 0
    for i, c in enumerate(head):
        if c == "<": d += 1
        elif c == ">" and head[i - 1] != "-": d -= 1
        elif d == 0 and head.startswith(" as ", i): return i
    return None


def crates(n):
    seen = []
    for m in IDENT.finditer(n):
        w = m.group(0)
        if (m.start() == 0 or n[m.start() - 1] in "<(&*, [ ;" or n[max(0, m.start() - 4):m.start()] in ("mut ", "dyn ")) and w not in seen:
            seen.append(w)
    return seen


def main():
    p = argparse.ArgumentParser()
    p.add_argument("list"); p.add_argument("--top", type=int, default=60); p.add_argument("--section")
    a = p.parse_args()
    rows = []
    for line in open(a.list, encoding="utf-8", errors="replace"):
        addr, size, sect, name = line.rstrip("\n").split("\t", 3)
        rows.append((int(size), sect, name))
    sect = a.section or ("__text" if any(r[1] == "__text" for r in rows) else ".text")
    text = [(s, n) for s, t, n in rows if t == sect]
    total = sum(s for s, _ in text)
    print(f"{sect}: {total:,} bytes in {len(text):,} functions\n")
    own, by, gen = collections.Counter(), collections.Counter(), collections.defaultdict(list)
    cn, bn = collections.Counter(), collections.Counter()
    kinds, kn = collections.Counter(), collections.Counter()
    for s, n in text:
        c = crates(n)
        first = c[0] if c else ("(C / system)" if "::" not in n else n.split("::")[0].lstrip("<&*"))
        own[first] += s; cn[first] += 1
        owner = first
        if first in STD:
            owner = next((x for x in c if x.startswith("bae")), None) or next((x for x in c if x not in STD), first)
        by[owner] += s; bn[owner] += 1
        gen[strip_generics(n)].append(s)
        k = kind(n)
        kinds[k] += s; kn[k] += 1
    def table(title, cnt, num, k=a.top):
        print(f"## {title}\n\n| | bytes | % | functions |\n|---|---:|---:|---:|")
        for key, v in cnt.most_common(k):
            print(f"| `{key}` | {v:,} | {100 * v / total:.1f} | {num[key]:,} |")
        print()
    table("By crate that defines the function", own, cn)
    table("By crate that causes it (std generics counted to the type's crate)", by, bn)
    table("By kind", kinds, kn)
    print("## Most code in copies of one generic function\n\n| function | bytes | copies |\n|---|---:|---:|")
    multi = sorted(((sum(v), len(v), k) for k, v in gen.items() if len(v) > 1), reverse=True)
    for s, c, k in multi[:a.top * 2]:
        print(f"| `{k[:160]}` | {s:,} | {c:,} |")
    print(f"\nall functions with more than one copy: {sum(m[0] for m in multi):,} bytes\n")
    print("## Largest functions\n\n| function | bytes |\n|---|---:|")
    for s, n in sorted(text, reverse=True)[:a.top]:
        print(f"| `{n[:160]}` | {s:,} |")
    print("\n## By function size\n\n| size | bytes | functions |\n|---|---:|---:|")
    b, bc = collections.Counter(), collections.Counter()
    for s, _ in text:
        k = max(4, s.bit_length()); b[k] += s; bc[k] += 1
    for k in sorted(b): print(f"| under {1 << k:,} | {b[k]:,} | {bc[k]:,} |")


def kind(n):
    if "drop_in_place" in n or "::drop_glue" in n: return "drop glue"
    if re.search(r"Deserialize|::de::|Visitor|visit_map|visit_str|next_value|deserialize", n): return "serde read"
    if re.search(r"Serialize|::ser::|serialize", n): return "serde write"
    if re.search(r"schemars|JsonSchema", n): return "json schema"
    if re.search(r"::fmt::(Debug|Display)|as core::fmt::|::fmt$", n): return "fmt"
    if "sort" in n and ("core::slice::sort" in n or "stable::" in n or "unstable::" in n): return "sort"
    if "hashbrown" in n: return "hashbrown"
    if re.search(r"alloc::collections::btree", n): return "btree"
    if re.search(r"raw_vec|RawVec|do_reserve", n): return "raw_vec growth"
    if re.search(r"from_iter|Iterator>::|::iter::", n): return "iterator adapters"
    if re.search(r"as core::clone::Clone|::clone$", n): return "clone"
    if "{closure" in n or "closure$" in n: return "closures"
    if "vtable.shim" in n or "FnOnce" in n: return "FnOnce shims"
    return "other"


main()

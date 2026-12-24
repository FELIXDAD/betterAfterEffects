#!/usr/bin/env python3
"""Who takes how much: totals of `symdump`'s or `cost`'s list by crate, by kind, by generic
function and by function.

    sizemap.py <symbols.tsv or cost.tsv> [--top N] > map.md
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
    p.add_argument("list"); p.add_argument("--top", type=int, default=60)
    a = p.parse_args()
    # `cost`'s list: packed bytes, bytes, name. `symdump`'s has no packed bytes: 0.
    text = []
    for line in open(a.list, encoding="utf-8", errors="replace"):
        f = line.rstrip("\n").split("\t")
        if len(f) == 3: text.append((float(f[0]), int(f[1]), f[2]))
        elif f[2] in ("__text", ".text"): text.append((0.0, int(f[1]), "\t".join(f[3:])))
    packed, total = sum(t[0] for t in text), sum(t[1] for t in text)
    print(f"Code: {total:,} bytes in {len(text):,} functions, {packed:,.0f} packed.\n")
    def table(title, key, k=a.top, least=1):
        sums = collections.defaultdict(lambda: [0.0, 0, 0])
        for c, s, n in text:
            x = sums[key(n)]; x[0] += c; x[1] += s; x[2] += 1
        rows = sorted(((v, name) for name, v in sums.items() if v[2] >= least), reverse=True, key=lambda r: (r[0][0], r[0][1]))
        print(f"## {title}\n\n| | packed | % of all | bytes | functions |\n|---|---:|---:|---:|---:|")
        for (c, s, n), name in rows[:k]:
            print(f"| `{name[:150]}` | {c:,.0f} | {100 * (c / packed if packed else s / total):.1f} | {s:,} | {n:,} |")
        left = rows[k:]
        if left: print(f"| {len(left):,} more | {sum(r[0][0] for r in left):,.0f} | | {sum(r[0][1] for r in left):,} | {sum(r[0][2] for r in left):,} |")
        print()
    table("By crate that defines the function", owner)
    table("By crate that causes it (the standard library's generics count for the crate whose types they are for)", cause)
    table("By kind", kind)
    table("Most code in copies of one generic function", strip_generics, least=2)
    table("Largest functions", lambda n: n)


def owner(n):
    c = crates(n)
    return c[0] if c else "C and system"


def cause(n):
    c = crates(n)
    if not c: return "C and system"
    if c[0] not in STD: return c[0]
    return next((x for x in c if x.startswith("bae")), None) or next((x for x in c if x not in STD), c[0])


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


if __name__ == "__main__":
    main()

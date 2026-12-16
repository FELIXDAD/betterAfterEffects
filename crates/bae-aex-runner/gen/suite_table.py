#!/usr/bin/env python3
"""Generates src/suite_table.rs from after-effects-sys's bindings: for every
AE suite (name and version) the names of its functions and, for discover
mode, where their output pointers are (argument slot on Windows x64,
integer register on Apple arm64) and how many bytes they point to.

    python3 gen/suite_table.py <after-effects-sys dir> > src/suite_table.rs
"""
import re
import sys

root = sys.argv[1]
texts = {os: open(f"{root}/bindings_{os}.rs").read() for os in ("win", "macos")}
win = texts["win"]


def flat(s):
    return re.sub(r"\s+", " ", s)


def items(text, kind):
    return set(re.findall(rf"^pub {kind} ([A-Za-z_][A-Za-z0-9_]*)", text, re.M))


both_types = set.intersection(
    *[items(t, "type") | items(t, "struct") | items(t, "union") for t in texts.values()]
)
aliases = dict(re.findall(r"^pub type ([A-Za-z_][A-Za-z0-9_]*) = ([^;]+);", win, re.M))
structs = items(win, "struct") | items(win, "union")
names = {k: v for k, v in re.findall(r'^pub const (k[A-Za-z0-9_]*): &\[u8; \d+\] = b"([^"]*)\\0";', win, re.M)}
versions = {k: int(v) for k, v in re.findall(r"^pub const (k[A-Za-z0-9_]*Version[0-9]*): [ui]32 = (\d+);", win, re.M)}

INT = {"i8", "u8", "i16", "u16", "i32", "u32", "i64", "u64", "isize", "usize", "bool"}
FLOAT = {"f32", "f64"}


def resolve(t):
    t = t.strip()
    seen = 0
    while seen < 20:
        seen += 1
        if t.startswith("*") or t.startswith("::std::option::Option<"):
            return "int"
        base = t.split("::")[-1]
        if base in INT or base.startswith("c_") and base not in ("c_float", "c_double", "c_void"):
            return "int"
        if base in FLOAT or base in ("c_float", "c_double"):
            return "float"
        if base in aliases:
            t = aliases[base].strip()
            continue
        if base in structs:
            return "struct"
        return "unknown"
    return "unknown"


def size_expr(pointee):
    p = pointee.strip()
    if p.startswith("*"):
        return "size_of::<usize>()"
    base = p.split("::")[-1]
    if base == "c_void":
        return None
    if p.startswith("::std::os::raw::"):
        return f"size_of::<{p}>()"
    if base in INT or base in FLOAT:
        return f"size_of::<{base}>()"
    if base in both_types:
        return f"size_of::<ae::{base}>()"
    return None


def args_of(sig):
    depth, cur, out = 0, "", []
    for ch in sig:
        if ch in "<(":
            depth += 1
        elif ch in ">)":
            depth -= 1
        if ch == "," and depth == 0:
            out.append(cur)
            cur = ""
        else:
            cur += ch
    if cur.strip():
        out.append(cur)
    return [a.split(":", 1)[1].strip() for a in out if ":" in a]


def fields(body):
    """The struct's fields in order: (name, type), split at top-level commas
    (bindgen may break a field's line anywhere, even after its colon)."""
    depth, cur, out, prev, quoted = 0, "", [], "", False
    for ch in body:
        if ch == '"' and prev != "\\":
            quoted = not quoted
        if quoted:
            pass
        elif ch in "<([":
            depth += 1
        elif ch in ")]" or (ch == ">" and prev != "-"):
            depth -= 1
        if ch == "," and depth == 0 and not quoted:
            out.append(cur)
            cur = ""
        else:
            cur += ch
        prev = ch
    if cur.strip():
        out.append(cur)
    result = []
    for f in out:
        f = re.sub(r'#\[doc = "(?:[^"\\]|\\.)*"\]', "", f)
        f = re.sub(r"#\[[^\]]*\]", "", flat(f)).strip()
        m = re.match(r"pub ([A-Za-z_][A-Za-z0-9_]*): (.*)$", f)
        if m:
            result.append((m.group(1), m.group(2)))
    return result


def functions(body):
    """Every field in slot order; a field that is not a function pointer
    keeps its slot with no outputs."""
    fns = []
    for name, ty in fields(body):
        m = re.search(r'unsafe extern "C" fn\((.*)\)', ty)
        args = args_of(m.group(1)) if m else []
        outs, reg, mac_ok = [], 0, True
        for i, t in enumerate(args):
            cls = resolve(t)
            mac = 255
            if cls == "int" and mac_ok and reg < 8:
                mac = reg
            if cls == "int":
                reg += 1
            elif cls != "float":
                mac_ok = False
            if t.startswith("*mut "):
                size = size_expr(t[len("*mut "):])
                if size and i < 8:
                    outs.append((i, mac, size))
        fns.append((name, outs))
    return fns


suites = []
for struct, body in re.findall(r"^pub struct ([A-Za-z_]+Suite\d*) \{(.*?)^\}", win, re.M | re.S):
    m = re.match(r"(AEGP|PF|SP|DRAWBOT|AE)_?([A-Za-z0-9]*?Suite)(\d*)$", struct)
    if not m:
        continue
    prefix, base, number = m.groups()
    key = f"k{prefix}{base}"
    vkey = f"{key}Version{number}" if number else f"{key}Version"
    if key not in names or vkey not in versions:
        continue
    fns = functions(body)
    if fns:
        suites.append((names[key], versions[vkey], struct, fns))

print("// Generated by gen/suite_table.py from after-effects-sys 0.4.0's bindings; do not edit.")
print("//! Every AE suite's functions by name and version, and where their")
print("//! output pointers are (discover mode zeroes them).")
print()
print("use std::mem::size_of;")
print()
print("use after_effects_sys as ae;")
print()
print("use crate::aegp::{Fun, Out, SuiteFns};")
print()
index = {}
for _, _, _, fns in suites:
    for f in fns:
        key = (f[0], tuple(f[1]))
        if key not in index:
            index[key] = len(index)
print(f"pub(crate) static FUNS: [Fun; {len(index)}] = [")
for (fname, outs), _ in sorted(index.items(), key=lambda kv: kv[1]):
    o = ", ".join(f"Out {{ win: {w}, mac: {mm}, size: {sz} }}" for w, mm, sz in outs)
    print(f'    Fun {{ name: "{fname}", outs: &[{o}] }},')
print("];")
print()
print("pub(crate) static SUITES: &[SuiteFns] = &[")
for name, version, struct, fns in suites:
    ids = ", ".join(str(index[(f[0], tuple(f[1]))]) for f in fns)
    print(f'    SuiteFns {{ name: b"{name}\\0", version: {version}, fns: &[{ids}] }},')
print("];")

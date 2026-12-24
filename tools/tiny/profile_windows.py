"""Account for the Windows .text section using the matching release PDB, offline."""
from collections import Counter
import ctypes as ct
from pathlib import Path
import re
import sys

import pefile
from rust_demangler import demangle
from rust_demangler.rust import TypeNotFoundError
from rust_demangler.rust_legacy import UnableToLegacyDemangle
from rust_demangler.rust_v0 import UnableTov0Demangle


class Symbol(ct.Structure):
    _fields_ = [
        ("struct_size", ct.c_uint32), ("type", ct.c_uint32), ("reserved", ct.c_uint64 * 2),
        ("index", ct.c_uint32), ("size", ct.c_uint32), ("module", ct.c_uint64),
        ("flags", ct.c_uint32), ("value", ct.c_uint64), ("address", ct.c_uint64),
        ("register", ct.c_uint32), ("scope", ct.c_uint32), ("tag", ct.c_uint32),
        ("length", ct.c_uint32), ("maximum", ct.c_uint32), ("name", ct.c_char),
    ]


def symbols(binary, base, size):
    # Read the image and its matching local symbols with DbgHelp, never start it.
    dbg = ct.WinDLL("dbghelp", use_last_error=True)
    dbg.SymLoadModuleExW.restype = ct.c_uint64
    dbg.SymSetOptions(0x400 | 0x200 | 0x10)  # exact symbols, fail critical errors, lines
    handle = ct.c_void_p(1)
    if not dbg.SymInitializeW(handle, str(binary.parent), False):
        raise ct.WinError(ct.get_last_error())
    found = {}

    @ct.WINFUNCTYPE(ct.c_int, ct.POINTER(Symbol), ct.c_uint32, ct.c_void_p)
    def collect(ptr, length, context):
        s = ptr.contents
        if s.tag == 5 and s.size:  # SymTagFunction, not public aliases or data
            rva = s.address - base
            name = ct.string_at(ct.addressof(s) + Symbol.name.offset, s.length)
            entry = (s.size, name.decode("utf-8", errors="replace"))
            if rva not in found or entry > found[rva]:
                found[rva] = entry
        return 1

    try:
        loaded = dbg.SymLoadModuleExW(handle, None, str(binary), None, ct.c_uint64(base), size, None, 0)
        if not loaded or not dbg.SymEnumSymbols(handle, ct.c_uint64(loaded), b"*", collect, None):
            raise ct.WinError(ct.get_last_error())
    finally:
        dbg.SymCleanup(handle)
    if not found:
        raise ValueError("no function symbols in matching PDB")
    return found


def display(raw):
    if raw.startswith(("_R", "_ZN", "ZN")):
        try:
            raw = demangle(raw)
        except (TypeNotFoundError, UnableToLegacyDemangle, UnableTov0Demangle,
                ValueError, IndexError, TypeError, RuntimeError, OverflowError):
            return "?"
    raw = re.sub(r"::h[0-9a-f]{16}$|\[([0-9a-f]{5,16})\]|\.llvm\.\d+$", "", raw)
    if re.search(r"[/\\]|[a-zA-Z]:[^:]", raw):
        return "?"
    return raw


def family(name):
    # Remove concrete type arguments. Metadata cannot recover instantiations
    # folded to a single address by the linker.
    while True:
        shorter = re.sub(r"(?<!^)<[^<>]*>", "", name)
        if shorter == name:
            return name.replace("::::", "::").rstrip(":")
        name = shorter


def profile(binary):
    pe = pefile.PE(str(binary), fast_load=True)
    info = pe.OPTIONAL_HEADER
    records = symbols(binary, info.ImageBase, info.SizeOfImage)
    print("|节|文件字节|")
    print("|---|---:|")
    for section in pe.sections:
        print(f"|{section.Name.strip(bytes(1)).decode()}|{section.SizeOfRawData}|")
    section = next(s for s in pe.sections if s.Name.startswith(b".text\x00"))
    start, length = section.VirtualAddress, section.SizeOfRawData
    end = start
    crates, functions, families, counts = Counter(), Counter(), Counter(), Counter()
    for rva, (size, raw) in sorted(records.items()):
        if not start <= rva < start + length:
            continue
        unique = min(rva + size, start + length) - max(end, rva)
        if unique <= 0:
            continue
        end = rva + size
        name = display(raw)
        root = re.search(r"([a-zA-Z_]\w*)::", name)
        crates[root[1] if root else "?"] += unique
        functions[name] += unique
        group = family(name)
        if group != name:
            families[group] += unique
            counts[group] += 1
    print(f"\n.text 内 {sum(crates.values())} 字节有函数范围，"
          f"{length - sum(crates.values())} 字节未归属。相同地址只计一次。")
    for title, data in [("首个命名空间", crates), ("函数", functions), ("泛型族（估算）", counts)]:
        print(f"\n|{title}|字节|占 .text|地址数|")
        print("|---|---:|---:|---:|")
        for key, n in data.most_common(16):
            amount, count = (families[key], n) if data is counts else (n, "—")
            label = key.replace("|", "∣").replace("\x60", "'")
            if len(label) > 144:
                label = label[:86] + "…" + label[-55:]
            print(f"|\x60{label}\x60|{amount}|{amount / length:.2%}|{count}|")


if __name__ == "__main__":
    profile(Path(sys.argv[1]).resolve(strict=True))

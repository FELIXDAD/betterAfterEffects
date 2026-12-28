#!/usr/bin/env python3
"""Which libraries programs load, and whether each comes with the system.

    system_libraries.py <program>...

Reads the Windows and Mac programs themselves, on any computer. Ends with 1 when one of them
needs something that a new computer does not have: it would not start there."""
import re, struct, sys
from pathlib import Path

# In System32 of every Windows 10 (1809 and later) and 11. What is not in this list is either not
# (VCRUNTIME140, MSVCP140: Visual C++'s, which other programs may have installed) or nobody looked.
WINDOWS = """advapi32 avrt bcrypt bcryptprimitives cfgmgr32 combase comctl32 comdlg32 crypt32 cryptbase cryptnet
cryptsp d2d1 d3d11 d3d12 d3dcompiler_47 dbghelp dcomp dnsapi dwmapi dwrite dxgi dxva2 gdi32 gdiplus hid imm32 iphlpapi
kernel32 ksuser mf mfplat mfreadwrite mmdevapi msctf msvcrt ncrypt netapi32 ntdll ole32 oleacc oleaut32 opengl32
pdh powrprof propsys psapi rpcrt4 rstrtmgr secur32 setupapi shcore shell32 shlwapi synchronization ucrtbase uiautomationcore
user32 userenv usp10 uxtheme version winhttp wininet winmm winspool wintrust ws2_32 wtsapi32""".split()
MAC = ("/usr/lib/", "/System/Library/")


def windows(data):
    pe, = struct.unpack_from("<I", data, 0x3c)
    sections, = struct.unpack_from("<H", data, pe + 6)
    optional, = struct.unpack_from("<H", data, pe + 20)
    head = pe + 24
    folders = head + (112 if struct.unpack_from("<H", data, head)[0] == 0x20b else 96)
    table = [struct.unpack_from("<IIII", data, head + optional + 40 * i + 8) for i in range(sections)]

    def at(address):
        for size, start, raw, place in table:
            if start <= address < start + max(size, raw): return address - start + place
        raise ValueError("not in the file")

    def name(address):
        place = at(address)
        return data[place:data.index(b"\0", place)].decode()

    # What it loads at the start, and what it loads when first used.
    for folder, entry, where in ((1, 20, 12), (13, 32, 4)):
        start, _ = struct.unpack_from("<II", data, folders + 8 * folder)
        place = at(start) if start else None
        while place is not None:
            address, = struct.unpack_from("<I", data, place + where)
            if not address: break
            yield name(address)
            place += entry


def mac(data):
    commands, = struct.unpack_from("<I", data, 16)
    place = 32
    for _ in range(commands):
        kind, size = struct.unpack_from("<II", data, place)
        if kind & 0x7fffffff in (0xc, 0x18, 0x1f, 0x20, 0x23):  # LC_LOAD_DYLIB and its kin
            start = place + struct.unpack_from("<I", data, place + 8)[0]
            yield data[start:data.index(b"\0", start)].decode()
        place += size


def needs(program):
    data = Path(program).read_bytes()
    if data[:2] == b"MZ": return sorted(set(windows(data)), key=str.lower)
    if data[:4] == b"\xcf\xfa\xed\xfe": return sorted(set(mac(data)))
    raise ValueError(f"{program}: neither a Windows nor a Mac program")


def missing(program):
    def comes(name):
        plain = re.sub(r"\.(dll|drv)$", "", name.lower())
        return name.startswith(MAC) or plain.startswith(("api-ms-win-", "ext-ms-win-")) or plain in WINDOWS
    return [n for n in needs(program) if not comes(n)]


if __name__ == "__main__":
    bad = False
    for program in sys.argv[1:]:
        lacks = missing(program)
        bad |= bool(lacks)
        print(f"{program}: {len(needs(program))} libraries" + (f", NOT part of the system: {', '.join(lacks)}" if lacks else ", all part of the system"))
    sys.exit(bad)

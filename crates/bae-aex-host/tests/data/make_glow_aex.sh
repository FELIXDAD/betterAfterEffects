#!/bin/bash
# Builds glow.aex: a DLL with no code and one PiPL resource laid out as
# Adobe's PiPLTool writes it for Windows (a reserved word, then
# little-endian; four-character codes reversed; each property's length
# without the padding that follows it to four bytes), compiled the way
# rc.exe does it (which stores the resource type "PiPL" as "PIPL").
# Needs llvm-rc, llvm-cvtres and lld-link (Homebrew llvm and lld on macOS).
set -e
cd "$(dirname "$0")"
LLVM=${LLVM:-/opt/homebrew/opt/llvm/bin}
LLD=${LLD:-/opt/homebrew/opt/lld/bin}
work=$(mktemp -d)
python3 - "$work/pipl.bin" <<'PY'
import struct, sys
def pad(b): return b + b"\0" * ((4 - len(b) % 4) % 4)
def pstr(s): return bytes([len(s)]) + s.encode()
def cstr(s): return s.encode() + b"\0"
props = [
    (b"kind", b"eFKT"[::-1]),
    (b"name", pstr("Glow")),
    (b"catg", pstr("Vendor")),
    (b"8664", cstr("EffectMain")),
    (b"eVER", struct.pack("<I", 2 << 19)),
    (b"eSVR", struct.pack("<HH", 13, 28)),
    (b"eGLO", struct.pack("<I", 0x0200_0000)),
    (b"eGL2", struct.pack("<I", 0x0000_1400)),
    (b"eMNA", pstr("Vendor Glow")),
]
out = bytes([1, 0]) + struct.pack("<II", 0, len(props))
for key, data in props:
    out += b"8BIM"[::-1] + key[::-1] + struct.pack("<II", 0, len(data)) + pad(data)
open(sys.argv[1], "wb").write(out)
PY
printf '16000 PiPL DISCARDABLE "pipl.bin"\n' > "$work/glow.rc"
(cd "$work" && "$LLVM/llvm-rc" /FO glow.res glow.rc && "$LLVM/llvm-cvtres" /MACHINE:X64 /OUT:glow.obj glow.res)
"$LLD/lld-link" /dll /noentry /noimplib /machine:x64 /out:glow.aex "$work/glow.obj"
rm -rf "$work"

#!/usr/bin/env python3
"""Sizes of programs: file, machine code, everything else, and packed as a zip does (level 9).

    sections.py <program>..."""
import struct, sys, zlib


def code(data):
    if data[:4] == b"\xcf\xfa\xed\xfe":  # Mach-O, 64 bits
        at, total = 32, 0
        for _ in range(struct.unpack_from("<I", data, 16)[0]):
            kind, size = struct.unpack_from("<II", data, at)
            if kind == 0x19:
                for i in range(struct.unpack_from("<I", data, at + 64)[0]):
                    s = at + 72 + 80 * i
                    if data[s:s + 16].rstrip(b"\0") == b"__text": total += struct.unpack_from("<Q", data, s + 40)[0]
            at += size
        return total
    pe = struct.unpack_from("<I", data, 60)[0]
    count, optional = struct.unpack_from("<H", data, pe + 6)[0], struct.unpack_from("<H", data, pe + 20)[0]
    table = pe + 24 + optional
    return sum(struct.unpack_from("<I", data, table + 40 * i + 8)[0] for i in range(count) if data[table + 40 * i:table + 40 * i + 8].rstrip(b"\0") == b".text")


print("program\tfile\tcode\tzip")
for path in sys.argv[1:]:
    data = open(path, "rb").read()
    print(f"{path.replace(chr(92), '/').rsplit('/', 1)[-1]}\t{len(data)}\t{code(data)}\t{len(zlib.compress(data, 9))}")

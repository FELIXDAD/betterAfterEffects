"""The sequence build_notes.jsx imports, into the folder given: five half
transparent frames."""

import pathlib
import struct
import sys
import zlib


def chunk(tag, data):
    crc = zlib.crc32(tag + data)
    return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", crc)


folder = pathlib.Path(sys.argv[1])
folder.mkdir(parents=True, exist_ok=True)
for i in range(5):
    rows = (b"\0" + bytes([200, 50 * i, 30, 128]) * 64) * 48
    head = struct.pack(">IIBBBBB", 64, 48, 8, 6, 0, 0, 0)
    body = chunk(b"IHDR", head) + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b"")
    (folder / f"alpha_{i:04}.png").write_bytes(b"\x89PNG\r\n\x1a\n" + body)

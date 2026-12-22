"""The pictures build_proxies.jsx imports, into the folder given."""

import pathlib
import struct
import sys
import zlib


def chunk(tag, data):
    crc = zlib.crc32(tag + data)
    return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", crc)


def png(path, width, height, color):
    rows = (b"\0" + bytes(color) * width) * height
    head = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    body = chunk(b"IHDR", head) + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b"")
    path.write_bytes(b"\x89PNG\r\n\x1a\n" + body)


folder = pathlib.Path(sys.argv[1])
folder.mkdir(parents=True, exist_ok=True)
for name, size, color in [
    ("None", (64, 48), (255, 0, 0)),
    ("On", (64, 48), (0, 255, 0)),
    ("Off", (64, 48), (0, 0, 255)),
    ("Small", (32, 24), (255, 255, 0)),
    ("Frame", (32, 24), (0, 255, 255)),
]:
    png(folder / f"{name}.png", *size, color)

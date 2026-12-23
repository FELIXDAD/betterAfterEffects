"""What build_settings.jsx imports, into the folder given: a sequence of five
half transparent frames, and two seconds of a movie with sound (ffmpeg)."""

import pathlib
import struct
import subprocess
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
    (folder / f"set_{i:04}.png").write_bytes(b"\x89PNG\r\n\x1a\n" + body)
subprocess.run(
    "ffmpeg -v error -y -f lavfi -i testsrc=size=160x120:rate=30000/1001:duration=2"
    " -f lavfi -i sine=frequency=440:duration=2:sample_rate=48000"
    " -pix_fmt yuv420p -c:v libx264 -c:a aac -ac 2 -shortest set.mov",
    shell=True,
    check=True,
    cwd=folder,
)

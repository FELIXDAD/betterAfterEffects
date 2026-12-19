#!/usr/bin/env python3
"""Writes a moving test pattern as an 8-bit RGBA PNG sequence.

Colour ramps in horizontal bands with bright patches, shifted every frame, so
each frame differs (no app can reuse the previous one) and glows and blurs have
edges and highlights to work on. Standard library only.

    gen_footage.py <folder> <width> <height> <frames>
"""
import math
import os
import struct
import sys
import zlib


def write_png(path, w, h, rows):
    def chunk(kind, data):
        c = struct.pack(">I", len(data)) + kind + data
        return c + struct.pack(">I", zlib.crc32(kind + data) & 0xFFFFFFFF)

    raw = b"".join(b"\x00" + r for r in rows)
    with open(path, "wb") as f:
        f.write(b"\x89PNG\r\n\x1a\n")
        f.write(chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0)))
        f.write(chunk(b"IDAT", zlib.compress(raw, 1)))
        f.write(chunk(b"IEND", b""))


def main():
    out, w, h, n = sys.argv[1], int(sys.argv[2]), int(sys.argv[3]), int(sys.argv[4])
    os.makedirs(out, exist_ok=True)
    period = 2 * w
    variants = []
    for v in range(32):
        row = bytearray(period * 4)
        for x in range(period):
            t = x / period
            r = int(127.5 + 127.5 * math.sin(2 * math.pi * (t * 3 + v / 32)))
            g = int(127.5 + 127.5 * math.sin(2 * math.pi * (t * 5 + 0.33 + v / 17)))
            b = int(127.5 + 127.5 * math.sin(2 * math.pi * (t * 2 + 0.66)))
            if (x // max(1, w // 48)) % 9 == 0 and v % 4 == 0:
                r = g = b = 255
            px = (r, g, b, 255) if v % 3 == 0 else (r // 2 + 30, g // 2 + 20, b // 2 + 25, 255)
            row[4 * x:4 * x + 4] = bytes(px)
        variants.append(bytes(row))
    band = max(1, h // 64)
    for f in range(n):
        shift = (f * w // 60) % period
        rows = []
        for y in range(h):
            src = variants[((y // band) + f) % 32]
            s = (shift + y // 4) % period
            rows.append((src[4 * s:] + src[:4 * s])[: 4 * w])
        write_png(os.path.join(out, "frame_%04d.png" % f), w, h, rows)
    print("wrote %d frames to %s" % (n, out))


if __name__ == "__main__":
    main()

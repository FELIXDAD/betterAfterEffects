#!/usr/bin/env python3
"""Media for build_t23.jsx, all generated here: a 64x36 PNG sequence of
frames 10-19 with frame 15 missing, the same as TIFF and EXR sequences,
one still in each image format AE imports from these (sips), and a one
second tone as WAV, AIFF and AAC (afconvert). Writes /private/tmp/bae-aep-media."""
import math
import os
import struct
import subprocess
import wave
import zlib

OUT = "/private/tmp/bae-aep-media"


def png(path, w, h, rgb):
    raw = b"".join(b"\x00" + bytes(rgb) * w for _ in range(h))

    def chunk(t, d):
        return struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d) & 0xFFFFFFFF)

    head = struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)
    with open(path, "wb") as f:
        f.write(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", head) + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b""))


def sips(fmt, src, dst):
    subprocess.run(["sips", "-s", "format", fmt, src, "--out", dst], check=True, capture_output=True)


os.makedirs(OUT, exist_ok=True)
os.chdir(OUT)
for d in ("seq_png", "seq_tif", "seq_exr"):
    os.makedirs(d, exist_ok=True)
for f in range(10, 20):
    if f == 15:
        continue
    p = f"seq_png/frame_{f:04d}.png"
    png(p, 64, 36, (f * 12 % 256, 80, 200))
    sips("tiff", p, f"seq_tif/frame_{f:04d}.tif")
    sips("exr", p, f"seq_exr/frame_{f:04d}.exr")
png("still.png", 64, 36, (200, 40, 40))
for fmt, ext in [("tiff", "tif"), ("exr", "exr"), ("psd", "psd"), ("gif", "gif"), ("bmp", "bmp"), ("tga", "tga"), ("jpeg", "jpg")]:
    sips(fmt, "still.png", f"still.{ext}")
with wave.open("tone.wav", "wb") as w:
    w.setnchannels(2)
    w.setsampwidth(2)
    w.setframerate(48000)
    w.writeframes(b"".join(struct.pack("<hh", int(8000 * math.sin(i / 48000 * 2 * math.pi * 440)), 0) for i in range(48000)))
subprocess.run(["afconvert", "-f", "AIFF", "-d", "BEI16", "tone.wav", "tone.aif"], check=True)
subprocess.run(["afconvert", "-f", "m4af", "-d", "aac", "tone.wav", "tone.m4a"], check=True)
print(OUT)

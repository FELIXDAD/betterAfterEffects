#!/usr/bin/env python3
"""Writes the sounds of `tests/low_rate_sound.rs` (#2555) into `sound/`.

1.5 s at 44.1 kHz: 1 kHz on the left, 3 kHz on the right, at 0.1, and at 0.5
from 1.0 s to 1.2 s. Needs ffmpeg on a Mac (`aac_at` is the system's encoder,
the only one here that makes HE-AAC).
"""

import pathlib
import subprocess

OUT = pathlib.Path(__file__).parent / "sound"
TONE = "(0.1+0.4*between(t,1,1.2))*sin(2*PI*{}*t)"
SOURCE = f"aevalsrc='{TONE.format(1000)}|{TONE.format(3000)}':s=44100:d=1.5"


def ffmpeg(*args):
    exact = ["-map_metadata", "-1", "-fflags", "+bitexact", "-flags:a", "+bitexact"]
    *args, name = args
    command = ["ffmpeg", "-loglevel", "error", "-y", *args, *exact, str(OUT / name)]
    subprocess.run(command, check=True)


def said_first(name, out, object_type, channels):
    """HE-AAC as most encoders write it: its header begins with what it is
    (object type 5 or 29, the core's rate, channels, the whole rate, AAC LC).
    `aac_at` adds that behind a header for the core alone."""
    data = (OUT / name).read_bytes()
    at = data.index(b"\x05", data.index(b"esds") + 20) + 1
    while data[at] == 0x80:
        at += 1
    size = data[at]
    bits = f"{object_type:05b}{7:04b}{channels:04b}{4:04b}{2:05b}000"
    bits = bits.ljust(-(-len(bits) // 8) * 8, "0")
    header = int(bits, 2).to_bytes(len(bits) // 8, "big").ljust(size, b"\0")
    assert len(header) == size
    (OUT / out).write_bytes(data[: at + 1] + header + data[at + 1 + size :])


tone = ["-f", "lavfi", "-i", SOURCE]
ffmpeg(*tone, "-c:a", "aac_at", "-profile:a", "4", "-b:a", "32k", "he-aac.m4a")
ffmpeg("-i", str(OUT / "he-aac.m4a"), "-c", "copy", "-f", "adts", "he-aac.aac")
said_first("he-aac.m4a", "he-aac-said.m4a", 5, 2)
ffmpeg(*tone, "-c:a", "aac_at", "-profile:a", "28", "-b:a", "24k", "v2.m4a")
said_first("v2.m4a", "he-aac-v2-said.m4a", 29, 1)
ffmpeg("-i", str(OUT / "v2.m4a"), "-c", "copy", "-f", "adts", "he-aac-v2.aac")
(OUT / "v2.m4a").unlink()
ffmpeg(*tone, "-c:a", "libmp3lame", "-b:a", "32k", "tone.mp3")

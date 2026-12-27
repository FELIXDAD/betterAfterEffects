#!/usr/bin/env python3
"""sound.py <folder>: writes beats.wav there, 4 seconds with a low beat every half second and a high tone that swells."""
import math
import os
import struct
import sys
import wave

os.makedirs(sys.argv[1], exist_ok=True)
RATE = 48000
with wave.open(os.path.join(sys.argv[1], "beats.wav"), "wb") as f:
    f.setnchannels(2)
    f.setsampwidth(2)
    f.setframerate(RATE)
    samples = bytearray()
    for i in range(4 * RATE):
        t = i / RATE
        beat = math.sin(2 * math.pi * 70 * t) * math.exp(-9 * (t % 0.5))
        tone = math.sin(2 * math.pi * 2200 * t) * (t / 4) ** 2
        samples += struct.pack("<hh", int(20000 * beat), int(9000 * tone))
    f.writeframes(bytes(samples))

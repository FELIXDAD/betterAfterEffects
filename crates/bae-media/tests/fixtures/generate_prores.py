"""prores4444-alpha.mov: noise and shapes under soft and hard alpha, some of it empty.

python3 generate_prores.py | ffmpeg -f rawvideo -pix_fmt rgba64le -s 160x96 -r 25 -i - \
  -vf scale=out_color_matrix=bt709:out_range=tv,format=yuva444p12le -colorspace bt709 \
  -color_primaries bt709 -color_trc bt709 -c:v prores_ks -profile:v 4444 -alpha_bits 16 \
  -q:v 4 -vendor apl0 -frames:v 1 prores4444-alpha.mov

prores422.mov is a part of it: -vf crop=150:90:0:0,gblur=1,scale=...,format=yuv422p10le
-profile:v 2 -q:v 6.
"""

import math
import random
import struct
import sys

random.seed(5)
out = bytearray()
for y in range(96):
    for x in range(160):
        r = 0.5 + 0.4 * math.sin(x / 9 + y / 17)
        g = 0.5 + 0.35 * math.sin(y / 7)
        b = 0.45 + 0.3 * math.cos((x - y) / 11)
        if (x - 40) ** 2 + (y - 48) ** 2 < 400:
            r, g, b = 0.85, 0.2, 0.15
        noisy = [max(0.03, min(0.97, v + random.uniform(-0.03, 0.03))) for v in (r, g, b)]
        if x < 56:
            a = float((x // 5 + y // 7) % 2)
        elif x < 144:
            a = max(0.0, min(1.0, (46 - math.hypot(x - 95, y - 45)) / 40))
        else:
            a = 1.0
        out += struct.pack("<4H", *[round(65535 * v) for v in (*noisy, a)])
sys.stdout.buffer.write(out)

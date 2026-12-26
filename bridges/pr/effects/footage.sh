#!/bin/bash
# footage.sh OUT: still pictures as movies of 10 s, to see what a transition does with two of them.
#   place_a, place_b  red and green say where a pixel is (0.2 to 0.8), blue which picture it is of
#                     (0.2 or 0.8)
#   tone_a, tone_b    every number of the one meets every number of the other: grey from left to
#                     right, and from top to bottom; the lowest third the same in three colours
#   grey              what lies below
set -e; mkdir -p "$1"; cd "$1"
python3 - <<'P'
import struct
W, H = 320, 180
def write(name, f):
    with open(name + ".rgb", "wb") as out:
        for y in range(H):
            for x in range(W):
                out.write(struct.pack("<3H", *(round(min(max(v, 0), 1) * 65535) for v in f(x, y))))
place = lambda x, y: (0.2 + 0.6 * x / (W - 1), 0.2 + 0.6 * y / (H - 1))
write("place_a", lambda x, y: (*place(x, y), 0.2))
write("place_b", lambda x, y: (*place(x, y), 0.8))
def tone(v, y): return (v, v, v) if y < 120 else (v, v * 0.5, 0) if y < 150 else (0, v * 0.5, v)
write("tone_a", lambda x, y: tone(x / (W - 1), y))
write("tone_b", lambda x, y: tone((y % 120) / 119 if y < 120 else (y % 30) / 29, y))
write("grey", lambda x, y: (0.5, 0.5, 0.5))
P
for f in place_a place_b tone_a tone_b grey; do
  ffmpeg -v error -y -f rawvideo -pix_fmt rgb48le -s 320x180 -r 25 -i $f.rgb -vf "loop=249:1:0,scale=out_color_matrix=bt709:out_range=tv,format=yuv444p10le" -c:v prores_ks -profile:v 4 -color_primaries bt709 -color_trc bt709 -colorspace bt709 -frames:v 250 $f.mov
  rm $f.rgb
done
ls -la

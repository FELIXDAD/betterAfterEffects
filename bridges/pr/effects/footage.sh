#!/bin/bash
# footage.sh OUT: still pictures as movies of 10 s, to see what a transition does with two of them.
#   place_a, place_b  red and green say where a pixel is (0.2 to 0.8), blue which picture it is of
#                     (0.2 or 0.8)
#   tone_a, tone_b    every number of the one meets every number of the other: grey from left to
#                     right, and from top to bottom; the lowest third the same in three colours
#   grey              what lies below
#   large_a, large_b  the first two, twice as large
#   color_*, halves_* one colour; two, beside and above each other
#   chart ... lineg   the pictures of crates/bae-effects/tests/ae, 256 x 128
set -e; mkdir -p "$1"; cd "$1"
python3 - <<'P'
import struct
W, H = 320, 180
def write(name, f, W=W, H=H):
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
write("large_a", lambda x, y: (0.2 + 0.6 * x / 639, 0.2 + 0.6 * y / 359, 0.2), 640, 360)
write("large_b", lambda x, y: (0.2 + 0.6 * x / 639, 0.2 + 0.6 * y / 359, 0.8), 640, 360)
write("color_a", lambda x, y: (0.8, 0.3, 0.1))
write("color_b", lambda x, y: (0.1, 0.4, 0.9))
write("halves_a", lambda x, y: (0.9, 0.1, 0.2) if x < 80 else (0.2, 0.5, 0.3))
write("halves_b", lambda x, y: (0.1, 0.8, 0.3) if y < 45 else (0.6, 0.2, 0.7))
byte = lambda f: lambda x, y: tuple(int(v * 255 + 0.5) / 255 for v in f(x, y))
def hue(h, s, v):
    k = lambda n: (lambda k: v - v * s * min(max(min(k, 4 - k), 0), 1))((n + h * 6) % 6)
    return k(5), k(3), k(1)
def chart(x, y):
    fx, fy = x / 255, y / 127
    if y < 64: return hue(fx, 1 - 0.5 * fy, 1)
    if x < 128:
        v = 1.0 if (x // 16 + y // 16) % 5 == 0 else fx * 2
        return v, v, v
    patches = [(0.85, 0.62, 0.50), (0.35, 0.55, 0.85), (0.10, 0.65, 0.20), (0.95, 0.85, 0.10), (0.60, 0.10, 0.45), (0.05, 0.05, 0.05)]
    return patches[((x - 128) // 22 + y // 22) % 6]
def cube(x, y):
    n = y * 256 + x
    return n % 32 / 31, n // 32 % 32 / 31, n // 1024 / 31
grey = lambda f: lambda x, y: (f(x, y),) * 3
for name, f in (("chart", chart), ("rgb-cube", cube), ("ramp", grey(lambda x, y: x / 255 * (1 if y < 64 else 0.5))), ("step", grey(lambda x, y: float(x >= 128))), ("line", grey(lambda x, y: float(x == 128))), ("lineg", grey(lambda x, y: 1.0 if x == 128 else 0.5))):
    write(name, byte(f), 256, 128)
P
for f in place_a place_b tone_a tone_b grey large_a large_b color_a color_b halves_a halves_b chart rgb-cube ramp step line lineg; do
  size=320x180; case $f in chart|rgb-cube|ramp|step|line|lineg) size=256x128;; large_*) size=640x360;; esac
  ffmpeg -v error -y -f rawvideo -pix_fmt rgb48le -s $size -r 25 -i $f.rgb -vf "loop=249:1:0,scale=out_color_matrix=bt709:out_range=tv,format=yuv444p10le" -c:v prores_ks -profile:v 4 -color_primaries bt709 -color_trc bt709 -colorspace bt709 -frames:v 250 $f.mov
  rm $f.rgb
done
ls -la

#!/bin/bash
# Makes the clips of tests/ae_hevc10.rs in <dir> (#1138): a natural picture
# (macOS's Sonoma desktop picture, 1920x1080 crop) and a test chart (colour
# blocks, a grey ramp, 1 and 2 px lines), each as 10-bit HEVC BT.709,
# 10-bit HEVC BT.2020 PQ and 8-bit H.264 BT.709, 3 frames at 24 fps.
# Needs FFmpeg with libx265 and libx264. Nothing here goes into the repository.
set -eu
dir=${1:?usage: hevc10_clips.sh <dir>}
mkdir -p "$dir/ae"
cd "$dir"
sips -s format png -z 1920 1920 "/System/Library/Desktop Pictures/Sonoma.heic" --out sonoma-sq.png >/dev/null
sips -c 1080 1920 sonoma-sq.png --out natural.png >/dev/null
python3 - <<'PY'
W, H = 1920, 1080
img = bytearray(W * H * 3)
def put(x, y, c):
    i = (y * W + x) * 3
    img[i:i + 3] = bytes(c)
blocks = [(255, 0, 0), (0, 255, 0), (0, 0, 255), (255, 255, 0), (0, 255, 255), (255, 0, 255),
          (255, 255, 255), (128, 128, 128), (200, 30, 60), (30, 200, 90), (60, 90, 220), (16, 16, 16)]
for y in range(H):
    for x in range(W):
        if y < 540:
            c = blocks[(x // 320) + 6 * (y // 270)]
        elif y < 680:
            v = x * 255 // (W - 1)
            c = (v, v, v)
        else:
            c = (96, 96, 96) if x < W // 2 else (0, 0, 0)
        put(x, y, c)
for k, col in enumerate([(255, 0, 0), (0, 255, 0), (0, 0, 255), (255, 255, 255), (255, 255, 0), (255, 0, 255)]):
    x0 = 100 + k * 150
    for y in range(700, 1060):
        for x in (x0, x0 + W // 2, x0 + 40, x0 + 41, x0 + 40 + W // 2, x0 + 41 + W // 2):
            put(x, y, col)
    for x in range(60, W - 60):
        put(x, 720 + k * 50, col)
open("pattern.ppm", "wb").write(b"P6 %d %d 255\n" % (W, H) + bytes(img))
PY
for src in natural.png pattern.ppm; do
    base=${src%.*}
    ffmpeg -v error -y -loop 1 -i "$src" -frames:v 3 -r 24 \
        -vf "scale=out_color_matrix=bt709:out_range=tv,format=yuv420p10le" -c:v libx265 \
        -x265-params "log-level=error:crf=4:colorprim=bt709:transfer=bt709:colormatrix=bt709:range=limited" \
        -color_primaries bt709 -color_trc bt709 -colorspace bt709 -color_range tv -tag:v hvc1 "$base-hevc10-709.mp4"
    ffmpeg -v error -y -loop 1 -i "$src" -frames:v 3 -r 24 \
        -vf "scale=out_color_matrix=bt2020:out_range=tv,format=yuv420p10le" -c:v libx265 \
        -x265-params "log-level=error:crf=4:colorprim=bt2020:transfer=smpte2084:colormatrix=bt2020nc:range=limited" \
        -color_primaries bt2020 -color_trc smpte2084 -colorspace bt2020nc -color_range tv -tag:v hvc1 "$base-hevc10-pq.mp4"
    ffmpeg -v error -y -loop 1 -i "$src" -frames:v 3 -r 24 \
        -vf "scale=out_color_matrix=bt709:out_range=tv,format=yuv420p" -c:v libx264 -crf 4 \
        -color_primaries bt709 -color_trc bt709 -colorspace bt709 -color_range tv "$base-h264-709.mp4"
done
ls -1 "$dir"/*.mp4

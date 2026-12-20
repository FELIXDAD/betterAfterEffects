"""Generate the tiny 10-bit HEVC clips with different color tags used by the
macOS decode tests (FFmpeg CLI with libx265).

Each clip is 8 frames of 96x64 at 30 fps, coded losslessly (the decoded
samples are the converted ones), one keyframe every 4 frames. The
top 16 rows are gray 24 + 7 i in frame i (they name the frame); below them
eight saturated color bars, so the Y'CbCr matrix and range matter. The tags
are written both into the HEVC stream (VUI) and the container.
"""

import argparse
import subprocess
from pathlib import Path

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--out", type=Path, default=Path(__file__).parent)
args = parser.parse_args()

WIDTH, HEIGHT, FRAMES = 96, 64, 8
BARS = [
    (255, 255, 255), (255, 255, 0), (0, 255, 255), (0, 255, 0),
    (255, 0, 255), (255, 0, 0), (0, 0, 255), (32, 32, 32),
]

# name, primaries, transfer, matrix (FFmpeg and x265 names), range
CASES = [
    ("hevc10-bt709-full.mp4", "bt709", "bt709", "bt709", "full"),
    ("hevc10-bt2020-pq.mp4", "bt2020", "smpte2084", "bt2020nc", "limited"),
    ("hevc10-bt2020-hlg-full.mp4", "bt2020", "arib-std-b67", "bt2020nc", "full"),
]


def frame(index):
    rows = []
    gray = 24 + 7 * index
    for y in range(HEIGHT):
        row = bytearray()
        for x in range(WIDTH):
            if y < 16:
                row += bytes([gray, gray, gray])
            else:
                row += bytes(BARS[x * len(BARS) // WIDTH])
        rows.append(bytes(row))
    return b"".join(rows)


for name, primaries, transfer, matrix, color_range in CASES:
    x265_range = "full" if color_range == "full" else "limited"
    with subprocess.Popen(
        [
            "ffmpeg", "-v", "error", "-y",
            "-f", "rawvideo", "-pix_fmt", "rgb24", "-s", f"{WIDTH}x{HEIGHT}",
            "-r", "30", "-i", "-",
            "-vf",
            f"scale=out_color_matrix={'bt2020' if matrix == 'bt2020nc' else matrix}"
            f":out_range={'full' if color_range == 'full' else 'tv'},format=yuv420p10le",
            "-c:v", "libx265", "-pix_fmt", "yuv420p10le",
            "-x265-params",
            f"log-level=error:pools=2:lossless=1:keyint=4:min-keyint=4:scenecut=0:bframes=2"
            f":colorprim={primaries}:transfer={transfer}:colormatrix={matrix}:range={x265_range}",
            "-color_primaries", primaries, "-color_trc", transfer,
            "-colorspace", matrix,
            "-color_range", "pc" if color_range == "full" else "tv",
            "-tag:v", "hvc1",
            str(args.out / name),
        ],
        stdin=subprocess.PIPE,
    ) as proc:
        for index in range(FRAMES):
            proc.stdin.write(frame(index))
        proc.stdin.close()
        if proc.wait():
            raise SystemExit(f"{name} failed")
    print(name, (args.out / name).stat().st_size, "bytes")

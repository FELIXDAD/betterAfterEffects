"""Generate tiny, non-proprietary decoder fixtures with a developer's ffmpeg."""

import argparse
import subprocess
from pathlib import Path

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("output", type=Path)
parser.add_argument("--throughput", action="store_true", help="generate the 4K performance clips instead")
args = parser.parse_args()
out = args.output
out.mkdir(parents=True, exist_ok=False)


def encode(name, *args):
    subprocess.run(
        ["ffmpeg", "-nostdin", "-v", "error", "-n", *args, str(out / name)],
        check=True,
    )


if args.throughput:
    for name, codec, pixel, extra in [
        ("bench.mp4", "libx264", "yuv422p10le", ["-profile:v", "high422"]),
        ("bench.mov", "libx265", "yuv422p10le", ["-tag:v", "hvc1"]),
        ("h2648.mp4", "libx264", "yuv420p", []),
        ("h26410.mp4", "libx264", "yuv420p10le", []),
        ("hevc8.mp4", "libx265", "yuv420p", ["-tag:v", "hvc1"]),
        ("hevc10.mp4", "libx265", "yuv420p10le", ["-tag:v", "hvc1"]),
        ("prores.mov", "prores_ks", "yuv422p10le", ["-profile:v", "2"]),
    ]:
        benchmark = name.startswith("bench.")
        opts = [] if codec == "prores_ks" else [
            "-preset", "superfast" if benchmark else "ultrafast", "-g", "30", "-bf", "2"
        ]
        if codec == "libx265":
            workers = "pools=3:frame-threads=2" if benchmark else "pools=none:frame-threads=1"
            opts.extend(["-x265-params", "log-level=error:" + workers])
        encode(name, "-f", "lavfi", "-i", "testsrc2=s=3840x2160:r=30000/1001:d=3",
               "-threads", "4" if benchmark else "1", "-c:v", codec,
               *opts, "-pix_fmt", pixel, *extra)
    raise SystemExit


def tone(hz):
    return ["-f", "lavfi", "-i", f"sine=f={hz}:r=48000:d=0.24"]


def clip(name, codec, pixel, *opts, size="192x128", camera=False, audio=None):
    inputs = ["-f", "lavfi", "-i", f"testsrc2=s={size}:r=25:d=0.24"]
    if camera:
        inputs += tone(440) + tone(880)
        inputs += ["-map", "0:v", "-map", "1:a", "-map", "2:a",
                   "-c:a", "pcm_s24le", "-timecode", "01:02:03:04"]
    if audio:
        inputs += tone(440) + ["-c:a", audio]
    if codec == "libx265":
        opts = (*opts, "-x265-params", "log-level=error:pools=1:frame-threads=1")
    encode(name, *inputs, "-threads", "1", "-c:v", codec, "-pix_fmt", pixel, *opts)


for codec in ("libx264", "libx265"):
    for chroma in ("420", "422", "444"):
        for bits in (8, 10):
            pixel = f"yuv{chroma}p" + ("10le" if bits == 10 else "")
            tag = ["-tag:v", "hvc1"] if codec == "libx265" else []
            name = f"{codec}-{chroma}-{bits}.mp4"
            if codec == "libx264" and chroma == "422" and bits == 10:
                name = "avc422.mp4"
                tag = ["-profile:v", "high422"]
            clip(name, codec, pixel, *tag)

for profile, name in enumerate(("proxy", "lt", "standard", "hq", "4444", "4444xq")):
    clip(name + ".mov", "prores_ks", "yuva444p10le" if profile >= 4 else "yuv422p10le",
         "-profile:v", str(profile), camera=profile >= 3)

clip("hevc422.mov", "libx265", "yuv422p10le", "-tag:v", "hvc1", camera=True)
clip("mjpeg.avi", "mjpeg", "yuvj422p")
clip("intra.mxf", "mpeg2video", "yuv422p", "-b:v", "5M", size="720x576")
clip("mpeg.mts", "libx264", "yuv420p", "-f", "mpegts")
clip("windows.wmv", "wmv2", "yuv420p")
clip("vp9.webm", "libvpx-vp9", "yuv420p", "-deadline", "realtime", audio="libopus")
clip("av1.mkv", "libaom-av1", "yuv420p", "-cpu-used", "8", audio="libvorbis")
clip("animation.mov", "qtrle", "argb")
clip("png.mov", "png", "rgba")
clip("cfhd.mov", "cfhd", "yuv422p10le")
clip("anim.gif", "gif", "rgb8")
clip("dnxhr.mov", "dnxhd", "yuv422p", "-profile:v", "dnxhr_sq", size="320x240")
clip("dnxhd.mov", "dnxhd", "yuv422p", "-b:v", "120M", size="1920x1080")

for ext, enc in [("mp3", "libmp3lame"), ("aac", "aac"), ("m4a", "aac"),
                 ("flac", "flac"), ("wav", "pcm_s16le"), ("aiff", "pcm_s24be"),
                 ("ogg", "libvorbis"), ("wma", "wmav2")]:
    encode("tone." + ext, *tone(1000), "-c:a", enc)

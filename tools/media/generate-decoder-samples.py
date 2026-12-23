"""Generate tiny, non-proprietary decoder fixtures with a developer's ffmpeg."""

import argparse
import subprocess
from pathlib import Path

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("output", type=Path)
parser.add_argument("--throughput", action="store_true", help="generate the 4K performance clips instead")
parser.add_argument("--additional", action="store_true", help="generate the additional demuxer and decoder samples")
parser.add_argument("--hap-encoder", default="ffmpeg", help="FFmpeg build with the Hap encoder")
parser.add_argument("--ape-encoder", default="mac", help="Monkey's Audio command-line encoder")
args = parser.parse_args()
out = args.output
out.mkdir(parents=True, exist_ok=False)


def encode(name, *args, encoder="ffmpeg"):
    subprocess.run(
        [encoder, "-nostdin", "-v", "error", "-n", *args, str(out / name)],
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


if args.additional:
    clip("movie.mpg", "mpeg1video", "yuv420p")
    clip("dvd.vob", "mpeg2video", "yuv420p", "-f", "vob")
    clip("sorenson.flv", "flv", "yuv420p")
    clip("pal.dv", "dvvideo", "yuv420p", size="720x576")
    encode("ntsc.dv", "-f", "lavfi", "-i", "testsrc2=s=720x480:r=30000/1001:d=0.24",
           "-threads", "1", "-c:v", "dvvideo", "-pix_fmt", "yuv411p")
    clip("h263.avi", "h263", "yuv420p", size="176x144")
    clip("theora.ogv", "libtheora", "yuv420p")
    clip("ffv1.mkv", "ffv1", "yuva444p10le")
    clip("lossless.avi", "huffyuv", "yuv422p")
    clip("utvideo.avi", "utvideo", "yuv422p")
    clip("magicyuv.avi", "magicyuv", "yuv422p")
    encode("hap.mov", "-f", "lavfi", "-i", "testsrc2=s=192x128:r=25:d=0.24",
           "-threads", "1", "-c:v", "hap", "-pix_fmt", "rgba", encoder=args.hap_encoder)
    for name, codec in [
        ("alaw.wav", "pcm_alaw"), ("mulaw.wav", "pcm_mulaw"),
        ("float.caf", "pcm_f64le"), ("pcm.w64", "pcm_s16le"),
        ("dolby.ac3", "ac3"), ("surround.dts", "dca"),
        ("narrow.amr", "libopencore_amrnb"), ("wide.awb", "libvo_amrwbenc"),
    ]:
        opts = []
        if codec == "dca":
            opts = ["-strict", "experimental", "-ac", "2"]
        elif name.endswith((".amr", ".awb")):
            opts = ["-ar", "8000" if name.endswith(".amr") else "16000", "-f", "amr"]
        encode("tone-" + name, *tone(880), "-c:a", codec, *opts)
    encode("input.wav", *tone(880), "-c:a", "pcm_s16le")
    subprocess.run([args.ape_encoder, str(out / "input.wav"),
                    str(out / "tone-lossless.ape"), "-c2000"], check=True)
    (out / "input.wav").unlink()
    raise SystemExit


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

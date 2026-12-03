from pathlib import Path
import subprocess
import sys
import imageio_ffmpeg

w, h = 322, 242
ffmpeg = imageio_ffmpeg.get_ffmpeg_exe()
common = [ffmpeg, "-hide_banner", "-loglevel", "error", "-y"]
if sys.argv[1] == "generate":
    yuv = bytearray()
    for i in range(40):
        top = 24 + i * 41 % 208
        for value in [top, 255 - top]:
            yuv += bytes([16 + round(219 * value / 255)]) * (w*h//2)
        yuv += bytes([128]) * (w*h//2)
    cmd = [*common, "-f", "rawvideo", "-pix_fmt", "yuv420p", "-s", f"{w}x{h}", "-r", "25", "-i", "pipe:0", "-c:v", "libx264", "-crf", "10", "-g", "10", "-bf", "0", "-sc_threshold", "0", "-colorspace", "smpte170m", "-color_range", "tv", "-color_trc", "bt709", "-color_primaries", "smpte170m", "external.mp4"]
    subprocess.run(cmd, input=yuv, check=True)
else:
    for movie, start in [("external.mp4", 13), ("result.mp4", 0)]:
        if not Path(movie).exists():
            print(movie, "unavailable")
            continue
        buf = subprocess.check_output([*common, "-i", movie, "-f", "rawvideo", "-pix_fmt", "rgb24", "pipe:1"])
        frame = memoryview(buf)[start*w*h*3:(start+1)*w*h*3]
        print(movie, [tuple(frame[(y*w+x)*3:(y*w+x)*3+3]) for x,y in [(0,0),(0,h-1),(100,60),(100,180)]])

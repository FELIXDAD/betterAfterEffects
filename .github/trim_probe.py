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
    stride = w*h*3
    previous = None
    for trial in range(3):
        movie = f"result{trial}.mp4"
        buf = subprocess.check_output([*common, "-i", movie, "-f", "rawvideo", "-pix_fmt", "rgb24", "pipe:1"])
        assert len(buf) == 14*stride
        if previous is not None:
            assert previous == buf
        worst = 0
        for i in range(14):
            f = memoryview(buf)[i*stride:(i+1)*stride]
            top = 24+(13+i)*41%208
            for y, expected in [(0,top),(h-1,255-top)]:
                row = f[3*w*y:3*w*(y+1)]
                error = max(abs(int(v)-expected) for v in row)
                worst = max(worst,error)
                assert error < 6, (i,y,error,row[:3].tolist(),expected)
        print(f"PROBE {movie} 14 visible frames, {w}x{h}, all {2*w} top/bottom pixels RGB within max {worst}, repeats match")
        previous=buf

#!/bin/bash
# footage.sh OUT: movies of 10 s whose frames show their number: ten bars, the lowest bit left, white is 1.
set -e; mkdir -p "$1"; cd "$1"
one() { # name rate frames
  python3 - "$3" <<'P' | ffmpeg -v error -y -f rawvideo -pix_fmt gray -s 320x180 -r "$2" -i - -c:v prores_ks -profile:v 0 -pix_fmt yuv422p10le "coded_$1.mov"
import sys
n=int(sys.argv[1]); w=sys.stdout.buffer
for f in range(n):
    row=b"".join((b"\xeb" if f>>(x//32)&1 else b"\x10") for x in range(320)); w.write(row*180)
P
}
one 23976 24000/1001 240 & one 25 25 250 & one 2997 30000/1001 300 & one 60 60 600 & wait
ffmpeg -v error -y -f lavfi -i "sine=frequency=1000:sample_rate=48000:duration=10" -ac 2 -filter:a "volume=0.5" tone10.wav
printf '1\n00:00:01,000 --> 00:00:02,000\nOne\n\n2\n00:00:03,000 --> 00:00:04,500\nTwo\n' > two.srt
ls -la

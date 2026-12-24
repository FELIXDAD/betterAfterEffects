#!/bin/bash
# Footage for the preview survey (docs/perf.md, "预览速度普查"): the same files
# on every machine, so BAE and AE are measured on the same material.
#
#   tools/perf/make_footage.sh [dir]    (default /private/tmp/bae-perf)
#
# Needs ffmpeg (with prores_ks and libx264). Makes 10-second 1080p30 test
# patterns as ProRes 422 HQ (.mov) and H.264 (.mp4), the same at 60 fps in 1080p
# and 4K, and PNG stills of four sizes (about 3 GB). Nothing here goes into the
# repository.
set -euo pipefail
dir="${1:-/private/tmp/bae-perf}"
mkdir -p "$dir"
ff() { ffmpeg -hide_banner -loglevel error -y "$@"; }
[ -f "$dir/prores_1080.mov" ] || ff -f lavfi -i "testsrc2=size=1920x1080:rate=30" -t 10 \
  -c:v prores_ks -profile:v 3 -pix_fmt yuv422p10le "$dir/prores_1080.mov"
[ -f "$dir/h264_1080.mp4" ] || ff -f lavfi -i "testsrc2=size=1920x1080:rate=30" -t 10 \
  -c:v libx264 -preset fast -crf 18 -pix_fmt yuv420p "$dir/h264_1080.mp4"
for size in 1920x1080 3840x2160; do
  height="${size##*x}"
  clip() { ff -f lavfi -i "testsrc2=size=$size:rate=60" -t 10 "$@"; }
  [ -f "$dir/prores_${height}p60.mov" ] ||
    clip -c:v prores_ks -profile:v 3 -pix_fmt yuv422p10le "$dir/prores_${height}p60.mov"
  [ -f "$dir/h264_${height}p60.mp4" ] ||
    clip -c:v libx264 -preset fast -crf 18 -pix_fmt yuv420p "$dir/h264_${height}p60.mp4"
done
# Names without digits at the end: those would import as image sequences.
for still in square:512x512 medium:800x600 large:1024x768 wide:1280x720; do
  name="${still%%:*}"; size="${still##*:}"
  [ -f "$dir/still_$name.png" ] || ff -f lavfi -i "testsrc2=size=$size:rate=1" -frames:v 1 \
    "$dir/still_$name.png"
done
ls -la "$dir"

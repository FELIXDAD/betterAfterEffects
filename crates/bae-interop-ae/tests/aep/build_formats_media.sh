#!/bin/bash
# Media for build_formats.jsx, one small file in each format After Effects
# 26.2.1 (macOS) imports, all made here with ffmpeg and sips. Writes
# /private/tmp/bae-aep-formats.
set -eu
out=/private/tmp/bae-aep-formats
rm -rf "$out" && mkdir -p "$out" && cd "$out"
ff() { ffmpeg -v error -y "$@"; }
# copies FROM EXTENSION...
copies() { from=$1; shift; for e in "$@"; do cp "$from" "${from%.*}.$e"; done; }

for e in png jpg tif tga bmp gif webp sgi dpx hdr; do
    ff -f lavfi -i testsrc=size=160x120:rate=1:duration=1 -frames:v 1 "still.$e"
done
sips -s format exr still.png --out still.exr > /dev/null
for e in heic pdf psd; do sips -s format "$e" still.png --out "still.$e" > /dev/null; done
copies still.jpg jpeg jpe jfif
copies still.tif tiff
copies still.tga vda icb vst
copies still.bmp dib rle
copies still.sgi bw rgb
copies still.dpx cin
copies still.exr sxr mxr
copies still.hdr rgbe xyze
copies still.heic heif
copies still.psd psb
copies still.pdf ai
printf '<svg xmlns="http://www.w3.org/2000/svg" width="160" height="120"><rect width="100" height="60" fill="red"/></svg>' > still.svg
printf '%%!PS-Adobe-3.0 EPSF-3.0\n%%%%BoundingBox: 0 0 160 120\n%%%%EndComments\n1 0 0 setrgbcolor 0 0 100 60 rectfill\nshowpage\n%%%%EOF\n' > still.eps

ff -f lavfi -i testsrc=size=160x120:rate=25:duration=1 -f lavfi -i sine=frequency=440:duration=1:sample_rate=48000 \
    -pix_fmt yuv420p -c:v libx264 -c:a aac -ac 2 -shortest movie.mp4
for e in mov m4v mkv 3gp ts; do ff -i movie.mp4 -c copy "movie.$e"; done
copies movie.ts m2t mts m2ts avc
copies movie.mp4 f4v
ff -i movie.mp4 -an -c copy movie.264
ff -i movie.mp4 -c:v mpeg2video -c:a mp2 movie.mpg
copies movie.mpg mpeg mpe m1v m2p vob
ff -i movie.mp4 -an -c:v mpeg2video movie.m2v
copies movie.m2v mpv
ff -i movie.mp4 -c:v mjpeg -c:a pcm_s16le movie.avi
ff -i movie.mp4 -c:v mpeg2video -c:a pcm_s16le movie.mxf

for e in wav aif mp3 m4a aac ac3 mp2; do
    ff -f lavfi -i sine=frequency=440:duration=1:sample_rate=48000 -ac 2 "sound.$e"
done
copies sound.wav bwf
copies sound.aif aiff
copies sound.mp3 mpa

printf 'v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n' > model.obj
printf '{"a":[1,2,3]}' > data.json
printf 'a,b\n1,2\n' > data.csv
printf 'a\tb\n1\t2\n' > data.tsv

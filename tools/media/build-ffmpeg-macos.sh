#!/bin/bash
# Build the optional arm64 decoder from FFmpeg's signed upstream source.
set -euo pipefail
[[ "$(uname -s)" == Darwin && "$(uname -m)" == arm64 ]] || exit 2
version=8.1.3
base="https://ffmpeg.org/releases/ffmpeg-$version.tar.xz"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
out="$PWD/BAE-FFmpeg-arm64.tar.gz"
cd "$work"
export GNUPGHOME="$work/gnupg"
mkdir -m 700 "$GNUPGHOME"
fetch() { curl --proto '=https' --fail --location --retry 3 "$1" -o "$2"; }
fetch https://ffmpeg.org/ffmpeg-devel.asc key.asc
fetch "$base" source.tar.xz
fetch "$base.asc" source.tar.xz.asc
gpg --batch --import key.asc
gpg --batch --status-fd=1 --verify source.tar.xz.asc source.tar.xz > signature
grep -q '^\[GNUPG:\] VALIDSIG FCF986EA15E6E293A5644F10B4322F04D67658D8 ' signature
tar -xf source.tar.xz
cd "ffmpeg-$version"
prefix="$work/ffmpeg"
./configure --prefix="$prefix" --arch=arm64 --target-os=darwin \
  --disable-everything --disable-static --enable-shared --disable-programs \
  --disable-doc --disable-debug --disable-autodetect --disable-network \
  --disable-gpl --disable-nonfree --disable-version3 --disable-avfilter \
  --disable-avdevice --disable-swscale --enable-swresample --enable-zlib \
  --install-name-dir=@loader_path --enable-protocol=file \
  --enable-demuxer=mov,matroska,avi,mxf,mpegts,asf,gif,wav,aiff,mp3,aac,flac,ogg \
  --enable-demuxer=mpegps,mpegvideo,flv,dv,ac3,ape,w64,caf,dts,amr,h263 \
  --enable-parser=aac,aac_latm,h264,hevc,av1,vp9,vp8,mpegvideo,mpegaudio,ac3,flac,opus,vorbis,dnxhd,mjpeg,h263,dca \
  --enable-decoder=h264,hevc,av1,vp9,vp8,prores,dnxhd,qtrle,png,mjpeg,cfhd,gif,mpeg2video,mpeg4,wmv1,wmv2,wmv3,vc1,rawvideo \
  --enable-decoder=mpeg1video,dvvideo,flv,h263,theora,ffv1,huffyuv,utvideo,hap,magicyuv,prores_raw \
  --enable-decoder=aac,aac_latm,ac3,eac3,alac,flac,vorbis,opus,mp2,mp3,wmav1,wmav2,wmapro,wmalossless \
  --enable-decoder=pcm_s16le,pcm_s16be,pcm_s24le,pcm_s24be,pcm_s32le,pcm_s32be,pcm_f32le,pcm_f32be,pcm_u8 \
  --enable-decoder=pcm_alaw,pcm_mulaw,pcm_f64le,dca,amrnb,amrwb,ape
make -j "$(sysctl -n hw.logicalcpu)"
make install-libs
mkdir -p "$work/package/ffmpeg/lib"
for name in avutil.60 avformat.62 avcodec.62 swresample.6; do
  lib="$work/package/ffmpeg/lib/lib$name.dylib"
  cp -L "$prefix/lib/lib$name.dylib" "$lib"
  codesign -s - --force "$lib"
  otool -L "$lib"
done
cp COPYING.LGPLv2.1 "$work/package/ffmpeg/LICENSE.txt"
cd "$work/package"
python3 - <<'PY'
import ctypes
from pathlib import Path
for name, abi in [('avutil',60), ('swresample',6), ('avcodec',62), ('avformat',62)]:
    lib=ctypes.CDLL(str(Path(f'ffmpeg/lib/lib{name}.{abi}.dylib').resolve()))
    assert getattr(lib, name+'_version')() >> 16 == abi
PY
COPYFILE_DISABLE=1 tar -czf "$out" ffmpeg

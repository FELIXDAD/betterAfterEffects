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
fetch() { curl --proto-redir '=https' --proto '=https' --fail --location --retry 3 "$1" -o "$2"; }
fetch https://ffmpeg.org/ffmpeg-devel.asc key.asc
fetch "$base" source.tar.xz
fetch "$base.asc" source.tar.xz.asc
gpg --batch --import key.asc
gpg --batch --status-fd=1 --verify source.tar.xz.asc source.tar.xz > signature
grep -q '^\[GNUPG:\] VALIDSIG FCF986EA15E6E293A5644F10B4322F04D67658D8 ' signature
# Build the software AV1 decoder into libavcodec, without a Homebrew
# dylib reference. Pin the source archive published by VideoLAN.
dav=dav1d-1.5.5
fetch "https://download.videolan.org/pub/videolan/dav1d/1.5.5/$dav.tar.xz" "$dav.tar.xz"
echo "ca96b1d0ba3f01f55de7231d775892b64994ba061aaeeaaa4f662a390b3abf9e  $dav.tar.xz" | shasum -a 256 -c - >/dev/null
tar -xf "$dav.tar.xz"
meson setup dav-build "$dav" --prefix="$work/dav" --libdir=lib --buildtype=release \
  --default-library=static -Db_staticpic=true -Denable_tools=false \
  -Denable_tests=false -Denable_examples=false -Denable_docs=false
meson install -C dav-build
export PKG_CONFIG_LIBDIR="$work/dav/lib/pkgconfig"
unset PKG_CONFIG_PATH
tar -xf source.tar.xz
cd "ffmpeg-$version"
prefix="$work/ffmpeg"
./configure --prefix="$prefix" --arch=arm64 --target-os=darwin \
  --disable-everything --disable-static --enable-shared --disable-programs \
  --disable-doc --disable-debug --disable-autodetect --disable-network \
  --disable-gpl --disable-nonfree --disable-version3 --disable-avfilter \
  --disable-avdevice --disable-swscale --enable-swresample --enable-zlib \
  --enable-libdav1d --pkg-config-flags=--static --enable-decoder=libdav1d \
  --enable-videotoolbox --enable-hwaccel=av1_videotoolbox \
  --install-name-dir=@loader_path --enable-protocol=file \
  --enable-demuxer=mov,matroska,avi,mxf,mpegts,asf,gif,wav,aiff,mp3,aac,flac,ogg \
  --enable-demuxer=mpegps,mpegvideo,flv,dv,ac3,ape,w64,caf,dts,amr,h263 \
  --enable-parsers \
  --enable-decoder=h264,hevc,av1,vp9,vp8,prores,dnxhd,qtrle,png,mjpeg,cfhd,gif,mpeg2video,mpeg4,wmv1,wmv2,wmv3,vc1,rawvideo \
  --enable-decoder=mpeg1video,dvvideo,flv,h263,theora,ffv1,huffyuv,utvideo,hap,magicyuv,prores_raw \
  --enable-decoder=aac,aac_latm,ac3,eac3,alac,flac,vorbis,opus,mp2,mp3,wmav1,wmav2,wmapro,wmalossless \
  --enable-decoder=pcm_s16le,pcm_s16be,pcm_s24le,pcm_s24be,pcm_s32le,pcm_s32be,pcm_f32le,pcm_f32be,pcm_u8 \
  --enable-decoder=pcm_alaw,pcm_mulaw,pcm_f64le,dca,amrnb,amrwb,ape
grep -q '^#define CONFIG_AV1_VIDEOTOOLBOX_HWACCEL 1$' config_components.h
grep -q '^#define CONFIG_GIF_PARSER 1$' config_components.h
make -j "$(sysctl -n hw.logicalcpu)"
make install-libs
mkdir -p "$work/package/ffmpeg/lib"
for name in avutil.60 avformat.62 avcodec.62 swresample.6; do
  lib="$work/package/ffmpeg/lib/lib$name.dylib"
  cp -L "$prefix/lib/lib$name.dylib" "$lib"
  codesign -s - --force "$lib"
  deps="$(otool -L "$lib")"
  if [[ "$deps" == *libdav1d* ]]; then
    echo "Unexpected external decoder dependency" >&2
    exit 1
  fi
done
cp "$work/$dav/COPYING" "$work/package/ffmpeg/LICENSE.dav1d.txt"
cp COPYING.LGPLv2.1 "$work/package/ffmpeg/LICENSE.txt"
cd "$work/package"
python3 - <<'PY'
import ctypes
from pathlib import Path
for name, abi in [('avutil',60), ('swresample',6), ('avcodec',62), ('avformat',62)]:
    lib=ctypes.CDLL(str(Path(f'ffmpeg/lib/lib{name}.{abi}.dylib').resolve()))
    assert getattr(lib, name+'_version')() >> 16 == abi
    if name == 'avcodec':
        find=lib.avcodec_find_decoder_by_name
        find.argtypes=[ctypes.c_char_p]
        find.restype=ctypes.c_void_p
        for codec in (b'libdav1d', b'av1', b'gif', b'cfhd', b'dnxhd'):
            assert find(codec), codec
PY
COPYFILE_DISABLE=1 tar -czf "$out" ffmpeg

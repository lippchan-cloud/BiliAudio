#!/bin/bash
# Build native macOS tools or cross-compile Windows tools on Linux x64.
set -euo pipefail
cd "$(dirname "$0")/.."
target=$1
python3 scripts/sources.py "$target"
base="$PWD/.build/components"
src="$base/sources"
build="$base/$target"
out="$build/bin"
prefix="$build/local"
mkdir -p "$prefix" "$out"
export LC_ALL=C
extra=''
host=''
suffix=''
case "$target" in
  macos-arm64|macos-x64)
    export MACOSX_DEPLOYMENT_TARGET=13.0
    arch=$(uname -m)
    if [[ "$target" = macos-arm64 ]]; then test "$arch" = arm64; else test "$arch" = x86_64; fi
    lipo "$out/yt-dlp" -verify_arch "$arch"
    export CC=clang
    ;;
  windows-arm64|windows-x64)
    mkdir -p "$build/llvm"
    tar xJf "$src/llvm-mingw-20261215-ucrt-ubuntu-22.04-x86_64.tar.xz" --strip-components=1 -C "$build/llvm"
    export PATH="$build/llvm/bin:$PATH"
    arch=x86_64; if [[ "$target" = windows-arm64 ]]; then arch=aarch64; fi
    cross="$arch-w64-mingw32"
    export CC="$cross-clang" AR=llvm-ar RANLIB=llvm-ranlib NM=llvm-nm STRIP=llvm-strip
    host="--host=$cross --build=x86_64-pc-linux-gnu"
    extra="--target-os=mingw32 --arch=$arch --enable-cross-compile --cross-prefix=$cross- --cc=$CC --ar=llvm-ar --ranlib=llvm-ranlib --nm=llvm-nm --strip=llvm-strip"
    suffix=.exe
    ;;
  *) exit 2;;
esac
cd "$build"
# The PNG decoder requires zlib. Keep it static for the Windows cross-build too.
tar xzf "$src/zlib-1.4.tar.gz"
(
  cd zlib-1.4
  mkdir -p "$prefix/include" "$prefix/lib"
  "$CC" -O2 -I. -DHAVE_UNISTD_H -DZLIB_BUILD -c ./*.c
  "${AR:-ar}" rcs "$prefix/lib/libz.a" ./*.o
  cp zconf.h zlib.h "$prefix/include/"
  cp LICENSE "$out/zlib-LICENSE.txt"
)
tar xzf "$src/lame-3.100.tar.gz"
tar xJf "$src/ffmpeg-9.1.tar.xz"
cd lame-3.100
if ! ./config.sub aarch64-w64-mingw32 >/dev/null 2>&1; then
  mv config.sub config.original
  cat >config.sub <<'SH'
#!/bin/sh
case "$1" in
  aarch64-w64-mingw32|arm64-apple-darwin*|aarch64-apple-darwin*) echo "$1";;
  *) exec "$(dirname "$0")/config.original" "$@";;
esac
SH
  chmod +x config.sub
fi
CFLAGS="-O2 -Wno-error=implicit-function-declaration" ./configure $host --prefix="$prefix" --disable-shared --enable-static --disable-frontend --disable-decoder --disable-gtktest --disable-nasm
make -j4
make install
cp COPYING "$out/LAME-COPYING.txt"
cd ../ffmpeg-9.1
./configure $extra --prefix="$prefix" --disable-doc --disable-debug --disable-network --disable-autodetect --disable-x86asm --disable-everything \
  --enable-ffmpeg --enable-ffprobe --enable-static --disable-shared \
  --enable-zlib --enable-libmp3lame --extra-cflags="-I$prefix/include" --extra-ldflags="-L$prefix/lib" \
  --enable-protocol=file,pipe,fd --enable-indev=lavfi \
  --enable-filter=aresample,anull,aformat,format,scale,copy,null,sine,color,atrim,trim,asetpts,setpts,apad,volume \
  --enable-demuxer=mov,aac,flac,mp3,matroska,ogg,wav,flv,mpegts,image2,image_jpeg_pipe,image_png_pipe,image_webp_pipe \
  --enable-muxer=ipod,mov,mp3,mp4,matroska,ogg,opus,adts,image2,webm,flac,wav,null \
  --enable-decoder=aac,aac_latm,flac,mp3,mp3float,mp2,alac,opus,vorbis,ac3,eac3,mjpeg,png,webp,pcm_s16le,pcm_f32le,wrapped_avframe \
  --enable-encoder=libmp3lame,aac,mjpeg,pcm_s16le,wrapped_avframe \
  --enable-parser=aac,aac_latm,ac3,flac,mpegaudio,opus,vorbis,mjpeg,png,webp,h264,hevc \
  --enable-bsf=aac_adtstoasc,extract_extradata --disable-nonfree --disable-gpl
grep -q "^#define CONFIG_PNG_DECODER 1" config_components.h
make -j4
cp COPYING.LGPLv2.1 "$out/FFmpeg-COPYING.txt"
for name in ffmpeg ffprobe; do cp "$name$suffix" "$out/"; done
if [[ "$target" = macos-* ]]; then
  for name in ffmpeg ffprobe yt-dlp; do chmod +x "$out/$name"; codesign -f -s - "$out/$name"; done
fi
file "$out"/*

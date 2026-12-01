#!/bin/sh
# Builds the ffmpeg and ffprobe kwant ships in the Docker image and inside the Mac app, so bots can
# look inside videos wherever kwant runs (src/server/video.rs). One build for both, from the pinned
# release tarball (./pin), checked by sha256 before anything in it runs.
#
# LGPL-2.1-or-later: no --enable-gpl, no --enable-nonfree, no external libraries (--disable-autodetect).
# Only what video reads need, which also keeps the untrusted-media surface small:
#   in:  mov/mp4 and matroska/webm (video.rs forces the demuxer), wav; H.264, HEVC, VP8, VP9, MPEG-4,
#        ProRes, MJPEG; AAC, MP3, Opus, Vorbis, FLAC, ALAC, AC-3/E-AC-3, PCM. No AV1 (FFmpeg's own
#        AV1 decoder needs a hardware one; dav1d would be an external library). No PNG: it needs zlib.
#   out: JPEG frames (image2), 16 kHz audio as WAV, FLAC or AAC (m4a), and the null muxer.
#   filters: all of FFmpeg's built-in ones (scale, tile, select, silencedetect, transpose...).
#   protocols: file and pipe only, no network.
#
# Usage: build.sh <target> <out-dir> [<tarball>]
#   target: linux-amd64 | linux-arm64 | macos-arm64 | macos-x86_64
#   tarball: an already downloaded ffmpeg-<version>.tar.xz (checked the same way); else downloaded.
# Writes <out-dir>/ffmpeg, <out-dir>/ffprobe and <out-dir>/LICENSE-ffmpeg.txt.
# Linux targets cross-compile with <triple>-gcc when the build machine is the other architecture
# (the Dockerfile runs this stage on the build platform, so arm64 images don't compile under QEMU).
# x86_64 targets need nasm.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
target=${1:?usage: build.sh <target> <out-dir> [<tarball>]}
out=${2:?usage: build.sh <target> <out-dir> [<tarball>]}
tarball=${3:-}
# shellcheck source=packaging/ffmpeg/pin
. "$here/pin"

jobs=$(getconf _NPROCESSORS_ONLN 2>/dev/null || sysctl -n hw.ncpu 2>/dev/null || echo 2)
work=$(mktemp -d "${TMPDIR:-/tmp}/kwant-ffmpeg.XXXXXX")
trap 'rm -rf "$work"' EXIT

sha256() {
  if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1" | cut -d' ' -f1; else shasum -a 256 "$1" | cut -d' ' -f1; fi
}

if [ -z "$tarball" ]; then
  tarball="$work/ffmpeg-$FFMPEG_VERSION.tar.xz"
  curl -fsSL --retry 3 -o "$tarball" "https://ffmpeg.org/releases/ffmpeg-$FFMPEG_VERSION.tar.xz"
fi
got=$(sha256 "$tarball")
if [ "$got" != "$FFMPEG_SHA256" ]; then
  echo "build.sh: $tarball has sha256 $got, the pin says $FFMPEG_SHA256" >&2
  exit 1
fi
tar -xJf "$tarball" -C "$work"
src="$work/ffmpeg-$FFMPEG_VERSION"

set --
case "$target" in
  linux-amd64|linux-arm64)
    arch=${target#linux-}
    triple=$( [ "$arch" = amd64 ] && echo x86_64-linux-gnu || echo aarch64-linux-gnu )
    case "$(uname -m)" in x86_64) host=amd64 ;; aarch64|arm64) host=arm64 ;; *) host=other ;; esac
    set -- --target-os=linux --arch="${triple%%-*}"
    if [ "$host" != "$arch" ]; then
      set -- "$@" --enable-cross-compile --cross-prefix="$triple-"
    fi
    ;;
  macos-arm64|macos-x86_64)
    arch=${target#macos-}
    # The app's floor (tauri.conf.json minimumSystemVersion)
    set -- --target-os=darwin --arch="$arch" --enable-cross-compile --cc="clang -arch $arch" \
      --extra-cflags=-mmacosx-version-min=11.0 --extra-ldflags=-mmacosx-version-min=11.0
    ;;
  *)
    echo "build.sh: unknown target $target (linux-amd64, linux-arm64, macos-arm64, macos-x86_64)" >&2
    exit 2
    ;;
esac
case "$target" in
  *-amd64|*-x86_64) command -v nasm >/dev/null || { echo "build.sh: $target needs nasm" >&2; exit 1; } ;;
esac

mkdir -p "$work/build"
cd "$work/build"
# image2 is muxer and demuxer: video.rs writes the frames as f01.jpg… and reads them back
# (`-f image2 -i c%02d.jpg`) to tile the contact sheet; scripts/ffmpeg_watch_smoke.sh runs both passes.
"$src/configure" "$@" \
  --prefix=/nonexistent \
  --enable-static --disable-shared \
  --disable-everything --disable-autodetect --disable-network --disable-doc --disable-debug \
  --disable-ffplay --disable-avdevice \
  --enable-protocol=file,pipe \
  --enable-demuxer=mov,matroska,wav,image2 \
  --enable-decoder=h264,hevc,vp8,vp9,mpeg4,prores,mjpeg \
  --enable-decoder=aac,aac_latm,mp3,mp3float,opus,vorbis,flac,alac,ac3,eac3 \
  --enable-decoder=pcm_s16le,pcm_s16be,pcm_s24le,pcm_s24be,pcm_s32le,pcm_f32le,pcm_f32be \
  --enable-parser=h264,hevc,vp8,vp9,mpeg4video,mjpeg,aac,aac_latm,mpegaudio,opus,vorbis,flac,ac3 \
  --enable-encoder=mjpeg,pcm_s16le,flac,aac \
  --enable-muxer=image2,image2pipe,wav,flac,ipod,mp4,null \
  --enable-filters \
  > configure.log 2>&1 || { tail -n 40 configure.log >&2; tail -n 60 ffbuild/config.log >&2 || true; exit 1; }
grep -q 'License: LGPL version 2.1 or later' configure.log \
  || { echo "build.sh: configure didn't settle on LGPL 2.1+" >&2; grep -i license configure.log >&2; exit 1; }
make -j"$jobs" ffmpeg ffprobe > make.log 2>&1 || { tail -n 60 make.log >&2; exit 1; }

mkdir -p "$out"
cp ffmpeg ffprobe "$out/"
chmod 755 "$out/ffmpeg" "$out/ffprobe"
{
  echo "ffmpeg and ffprobe in kwant are FFmpeg $FFMPEG_VERSION (https://ffmpeg.org), unmodified, built"
  echo "by packaging/ffmpeg/build.sh in kwant's repository (https://github.com/alexsergivan/kwant) from"
  echo "https://ffmpeg.org/releases/ffmpeg-$FFMPEG_VERSION.tar.xz (sha256 $FFMPEG_SHA256),"
  echo "under the GNU Lesser General Public License version 2.1 or later, which follows."
  echo "That tarball is the complete corresponding source; the configure line was:"
  echo
  grep -o '#define FFMPEG_CONFIGURATION ".*"' config.h | sed 's/^#define FFMPEG_CONFIGURATION //' || true
  echo
  echo "-------------------------------------------------------------------------------"
  echo
  cat "$src/COPYING.LGPLv2.1"
} > "$out/LICENSE-ffmpeg.txt"
chmod 644 "$out/LICENSE-ffmpeg.txt"
ls -l "$out"

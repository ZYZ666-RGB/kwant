#!/bin/sh
# The Mac app's ffmpeg and ffprobe: build.sh for arm64 and for x86_64, then one universal binary of
# each, named the way Tauri's externalBin wants them (apps/mac/tauri.macos.conf.json):
#   <out>/ffmpeg-aarch64-apple-darwin and -x86_64-apple-darwin: each architecture's cargo build
#     (tauri-build) checks its own;
#   <out>/ffmpeg-universal-apple-darwin: what the universal .app ships, as Contents/MacOS/ffmpeg;
#   the same three for ffprobe, and <out>/LICENSE-ffmpeg.txt (Contents/Resources/).
# Usage: mac.sh <out-dir>    macOS with the Xcode command line tools, and nasm for the x86_64 half
# (brew install nasm). From apps/mac: ../../packaging/ffmpeg/mac.sh binaries
set -eu

here=$(cd "$(dirname "$0")" && pwd)
out=${1:?usage: mac.sh <out-dir>}
# shellcheck source=packaging/ffmpeg/pin
. "$here/pin"
work=$(mktemp -d "${TMPDIR:-/tmp}/kwant-ffmpeg-mac.XXXXXX")
trap 'rm -rf "$work"' EXIT

tarball="$work/ffmpeg-$FFMPEG_VERSION.tar.xz"
curl -fsSL --retry 3 -o "$tarball" "https://ffmpeg.org/releases/ffmpeg-$FFMPEG_VERSION.tar.xz"
for arch in arm64 x86_64; do
  start=$(date +%s)
  "$here/build.sh" "macos-$arch" "$work/$arch" "$tarball"
  echo "ffmpeg $FFMPEG_VERSION for $arch: $(( $(date +%s) - start )) s"
done

mkdir -p "$out"
for tool in ffmpeg ffprobe; do
  cp "$work/arm64/$tool" "$out/$tool-aarch64-apple-darwin"
  cp "$work/x86_64/$tool" "$out/$tool-x86_64-apple-darwin"
  lipo -create -output "$out/$tool-universal-apple-darwin" "$work/arm64/$tool" "$work/x86_64/$tool"
  chmod 755 "$out/$tool-"*-apple-darwin
  archs=$(lipo -archs "$out/$tool-universal-apple-darwin")
  case "$archs" in *arm64*x86_64*|*x86_64*arm64*) ;; *) echo "mac.sh: $tool is $archs, not universal" >&2; exit 1 ;; esac
  # Nothing but the system's own libraries, so it runs on any Mac without Homebrew. On a universal
  # binary otool prints a "<file> (architecture …):" header per slice; only the indented lines are libraries.
  libs=$(otool -L "$out/$tool-universal-apple-darwin" | awk '/^[[:space:]]/ {print $1}' | grep -v '^/usr/lib/' | grep -v '^/System/' || true)
  if [ -n "$libs" ]; then echo "mac.sh: $tool links $libs" >&2; exit 1; fi
done
cp "$work/arm64/LICENSE-ffmpeg.txt" "$out/LICENSE-ffmpeg.txt"
"$out/ffprobe-universal-apple-darwin" -version | sed -n 1p
ls -l "$out"

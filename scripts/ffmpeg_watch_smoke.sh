#!/bin/sh
# watch-videos part B: runs a bundled ffmpeg/ffprobe exactly the way watch-videos part A's
# src/server/video.rs does (#1450), on tests/fixtures/testsrc.{mp4,mov,webm}, and fails if any pass
# writes nothing. In particular the contact sheet is a second pass that reads the JPEGs the first one
# wrote (`-f image2 -i c%02d.jpg`), so it needs the image2 *demuxer* (packaging/ffmpeg/build.sh), which
# a one-pass `tile` straight from the clip doesn't.
#
#   sh scripts/ffmpeg_watch_smoke.sh <ffmpeg> <ffprobe> <absolute clips dir> <work dir>
#   RUN="arch -x86_64" sh scripts/ffmpeg_watch_smoke.sh …   # run each tool under a prefix (Mac halves)
#
# POSIX sh: it also runs inside the kwnt image, which has no bash. Keep it in step with video.rs:
# input_opts(), frame_pass(), tile_sheets()/sheets()/grid(), listen() and the probe in describe_with().
set -eu
ff=$1 fp=$2 clips=$3 work=$4
run=${RUN:-}
mkdir -p "$work"

magic() { head -c "$2" "$1" | od -An -tx1 | tr -d ' \n'; }
fail() { echo "::error::ffmpeg_watch_smoke: $*" >&2; exit 1; }
# video.rs grid(): columns for k frames on one sheet
cols_for() { case $1 in 1|2|3) echo "$1" ;; 4) echo 2 ;; *) echo 3 ;; esac; }

# input_opts(): the demuxer is forced from the sniffed type, file protocol only, no external refs
probe() { # clip fmt
  if [ "$2" = matroska ]; then set -- "$1" -f matroska; else set -- "$1" -f mov -enable_drefs 0; fi
  clip=$1; shift
  $run "$fp" -v error -hide_banner -protocol_whitelist file "$@" -max_pixels 40000000 \
    -show_entries "format=duration:stream=codec_type,codec_name,width,height,avg_frame_rate:stream_side_data=rotation:stream_tags=rotate" \
    -of json "file:$clips/$clip" > "$work/probe-$clip.json"
  grep -q '"codec_type": "video"' "$work/probe-$clip.json" || fail "ffprobe found no video in $clip"
}

# frame_pass(): one decode pass writing f01.jpg… with the picks listed in picked.txt
frames() { # dir clip fmt select-expression cap
  dir=$1 clip=$2 fmt=$3 sel=$4 cap=$5
  rm -rf "$dir"
  mkdir -p "$dir"
  if [ "$fmt" = matroska ]; then set -- -f matroska; else set -- -f mov -enable_drefs 0; fi
  (cd "$dir" && $run "$ff" -nostdin -v error -hide_banner -threads 2 -protocol_whitelist file "$@" -max_pixels 40000000 \
    -i "file:$clips/$clip" -map 0:v:0 -an -sn -dn \
    -vf "select='$sel',metadata=mode=add:key=kwnt:value=1,metadata=mode=print:file=picked.txt,scale=w='min(640,iw)':h='min(640,ih)':force_original_aspect_ratio=decrease" \
    -fps_mode passthrough -frames:v "$cap" -q:v 5 -f image2 -y 'f%02d.jpg')
  [ -s "$dir/f01.jpg" ] || fail "the frames pass wrote no JPEG for $clip"
  [ -s "$dir/picked.txt" ] || fail "the frames pass wrote no picked.txt for $clip"
}

# tile_sheets(): the picks (at most 12) move to s/c00.jpg…, then one pass per sheet (sheets(): one of
# up to 6, or two halves) reads them back with the image2 demuxer and tiles them
sheets() { # dir
  dir=$1
  mkdir -p "$dir/s"
  n=0
  for f in "$dir"/f[0-9][0-9].jpg; do
    [ -e "$f" ] && [ "$n" -lt 12 ] || break
    mv "$f" "$dir/s/$(printf 'c%02d.jpg' "$n")"
    n=$((n + 1))
  done
  if [ "$n" -le 6 ]; then set -- "$n"; else set -- $(((n + 1) / 2)) $((n / 2)); fi
  start=0
  for k in "$@"; do
    c=$(cols_for "$k")
    r=$(((k + c - 1) / c))
    name=$(printf 'sheet%02d.jpg' "$start")
    (cd "$dir/s" && $run "$ff" -nostdin -v error -hide_banner -threads 2 -protocol_whitelist file -f image2 \
      -framerate 1 -start_number "$start" -i 'c%02d.jpg' \
      -vf "trim=end_frame=$k,tile=${c}x$r:padding=4:color=white" \
      -frames:v 1 -q:v 5 -update 1 -y "$name") || fail "the sheet pass failed in $dir ($k frames from c$start)"
    [ -s "$dir/s/$name" ] && [ "$(magic "$dir/s/$name" 3)" = ffd8ff ] || fail "no sheet written in $dir ($name)"
    echo "  $dir/s/$name: $k frames, ${c}x$r, $(wc -c < "$dir/s/$name") bytes"
    start=$((start + k))
  done
}

# select_expr() for an evenly spaced plan, and the scene-cut variant a clip over 12 s gets
even() { echo "gt(floor((t-$1)/$2),floor((prev_selected_t-$1)/$2))"; }
plain() { echo "if(isnan(prev_selected_t),gte(t,$1),$(even "$1" "$2"))"; }
scene() { echo "if(isnan(prev_selected_t),gte(t,$1),$(even "$1" "$2")+gt(scene,0.3)*gte(t-prev_selected_t,$3))"; }

# story() for these clips: 3 s gives 3 frames 1 s apart from 0.5 s, 2 s gives 2
for c in testsrc.mp4:mov:3 testsrc.mov:mov:2 testsrc.webm:matroska:2; do
  clip=${c%%:*} rest=${c#*:}
  fmt=${rest%%:*} n=${rest#*:}
  echo "== $clip"
  probe "$clip" "$fmt"
  frames "$work/$clip" "$clip" "$fmt" "$(plain 0.500 1.000)" "$n"
  sheets "$work/$clip"
done
# A long clip's plan (scene cuts, up to 40 candidates, so up to two sheets), scaled to 3 s
echo "== testsrc.mp4, scene plan"
frames "$work/scene" testsrc.mp4 mov "$(scene 0.125 0.250 0.125)" 40
sheets "$work/scene"

# listen(): the sound as 16 kHz mono AAC in an mp4 (audio.m4a), silencedetect in the same pass
mkdir -p "$work/audio"
(cd "$work/audio" && $run "$ff" -nostdin -v error -hide_banner -threads 2 -protocol_whitelist file -f mov -enable_drefs 0 \
  -max_pixels 40000000 -t 3.000 -i "file:$clips/testsrc.mp4" -map 0:a:0 -vn -sn -dn -ac 1 -ar 16000 \
  -af "silencedetect=n=-50dB:d=0.5,ametadata=mode=print:file=silence.txt" -c:a aac -b:a 48k -f mp4 -y audio.m4a)
[ "$(head -c 8 "$work/audio/audio.m4a" | tail -c 4)" = ftyp ] || fail "no audio.m4a"
[ -e "$work/audio/silence.txt" ] || fail "no silence.txt"
echo "  audio.m4a: $(wc -c < "$work/audio/audio.m4a") bytes"
echo "ffmpeg_watch_smoke: ok"

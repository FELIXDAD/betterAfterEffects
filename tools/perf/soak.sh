#!/bin/bash
# Stress runs on a Mac: does the app grow or slow down? A table for each
# (docs/perf.md, "长时间播放和反复打开关闭").
#
#   tools/perf/soak.sh play [minutes]       loops a 4K comp (30)
#   tools/perf/soak.sh open [times] [kind]  opens, plays and closes a project
#                                           of 1000 layers (50), bae or aep
#   tools/perf/soak.sh app [minutes]        plays the movies in the window of
#                                           BAE_APP (/Applications/BAE.app)
#
# BAE_PLAY_PROJECT=<file> takes that project for the first two, which run the
# whole app without a window and leave the screen alone.
# Needs ffmpeg for the movies. Results stay in $BAE_SOAK_OUT (/tmp/bae-soak).
set -euo pipefail
cd "$(dirname "$0")/../.."
what="${1:-}" out="${BAE_SOAK_OUT:-/tmp/bae-soak}" cargo="${CARGO:-cargo}"
mkdir -p "$out/footage"
table="$out/$what-$(date +%m%d-%H%M%S).tsv"

footage() {
  ff() { ffmpeg -hide_banner -loglevel error -y "$@"; }
  [ -f "$out/footage/a_h264_4k60.mp4" ] || ff -f lavfi -i "testsrc2=size=3840x2160:rate=60" -t 20 \
    -c:v h264_videotoolbox -b:v 60M -pix_fmt yuv420p "$out/footage/a_h264_4k60.mp4"
  [ -f "$out/footage/b_prores_4k30.mov" ] || ff -f lavfi -i "testsrc2=size=3840x2160:rate=30" -t 5 \
    -c:v prores_ks -profile:v 2 -pix_fmt yuv422p10le "$out/footage/b_prores_4k30.mov"
}

# Optimized, but not the release build.
harness() {
  "$cargo" test -p bae-shell --lib --config profile.dev.opt-level=2 --config profile.dev.debug-assertions=false \
    -- "acceptance::soak::$1" --exact --ignored --nocapture --test-threads 1 |
    tee "$out/$what.log" | grep --line-buffered -E $'^#|\t' | tee "$table"
}

# Each column's mean near the start and at the end. The first rows fill the
# caches.
summary() {
  awk -F'\t' '
    /^#/ { next }
    !names { split($0, name); names = NF; next }
    { rows++; for (i = 1; i <= NF; i++) cell[rows, i] = $i }
    END {
      n = int(rows / 4); if (n > 5) n = 5
      if (n < 1) { print "too few rows to compare"; exit }
      printf "\n%-24s %10s %10s %8s\n", "", "early", "late", "change"
      for (i = 2; i <= names; i++) {
        a = b = 0
        for (r = 1; r <= n; r++) { a += cell[n + r, i] / n; b += cell[rows - n + r, i] / n }
        printf "%-24s %10.1f %10.1f %7.1f%%\n", name[i], a, b, a ? (b / a - 1) * 100 : 0
      }
    }' "$table" | tee "$table.summary"
}

case "$what" in
  play)
    footage
    BAE_SOAK_MINUTES="${2:-30}" BAE_SOAK_FOOTAGE="$out/footage" harness long_playback
    ;;
  open)
    BAE_SOAK_TIMES="${2:-50}" BAE_SOAK_AS="${3:-bae}" harness open_and_close
    ;;
  app)
    footage
    minutes="${2:-30}" home="$(mktemp -d)"
    BAE_HOME="$home" BAE_PLAY_FOOTAGE="$out/footage" BAE_PLAY_FPS=60 BAE_PLAY_REPORT=$((minutes * 60)) \
      "${BAE_APP:-/Applications/BAE.app}/Contents/MacOS/bae" >"$out/app.log" 2>"$out/app.err" &
    pid=$!
    trap 'kill $pid 2>/dev/null || true; rm -rf "$home"' EXIT
    printf 'minute\tprocess MiB\tMetal MiB\n' | tee "$table"
    sleep 20
    for minute in $(seq 1 "$minutes"); do
      footprint -f bytes -p $pid 2>/dev/null | tee "$out/app.footprint" | awk -v m="$minute" '
        /phys_footprint:/ { process = $2 }
        /IOAccelerator|IOSurface|graphics/ { metal += $1 }
        END { if (process) printf "%d\t%.0f\t%.0f\n", m, process / 1048576, metal / 1048576 }' | tee -a "$table"
      sleep 60 & wait $! || true
      kill -0 $pid 2>/dev/null || break
    done
    wait $pid || echo "BAE ended with $?"
    grep -A9 "play report" "$out/app.log" || { echo "no report:"; tail -20 "$out/app.err"; }
    ;;
  *)
    sed -n '2,13p' "$0"
    exit 2
    ;;
esac
summary
echo "table: $table"

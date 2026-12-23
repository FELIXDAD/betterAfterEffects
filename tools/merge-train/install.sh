#!/bin/bash
# Install the merge train and the progress board as launchd agents. See README.md.
#   install.sh [--dry-run] [--ref <git ref>] [--no-board] [--print-path]
#   --dry-run     merge train only logs what it would do (no merges, comments or messages)
#   --ref         ref to check the runner clone out at first (default: runner_ref,
#                 origin/dev); afterwards the runner follows runner_ref by itself
#   --no-board    do not install the progress-board job
#   --print-path  only print the PATH the launchd jobs would get, check it, and exit
#
# The runner is a separate full clone under ~/Library/Application Support: launchd jobs
# cannot read ~/Documents (macOS privacy protection), so neither the main checkout nor a
# worktree of it (whose objects stay in ~/Documents/.../.git) works.
set -euo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
DRY=0; REF=""; BOARD=1; PRINT_PATH=0
while [ $# -gt 0 ]; do
  case "$1" in
    --dry-run) DRY=1 ;;
    --ref) REF="$2"; shift ;;
    --no-board) BOARD=0 ;;
    --print-path) PRINT_PATH=1 ;;
    -h|--help) sed -n '2,12p' "$0"; exit 0 ;;
    *) echo "unknown option: $1" >&2; exit 2 ;;
  esac
  shift
done

# PATH for the launchd jobs. launchd starts them with a bare PATH, and machines keep the
# tools in different places (Homebrew in /opt/homebrew, /usr/local or ~/homebrew; orca in
# the app bundle), so take the directories where this shell finds gh, orca, cargo and git,
# then the usual defaults.
JOB_PATH=""
add_path() { case ":$JOB_PATH:" in *":$1:"*) ;; *) JOB_PATH="${JOB_PATH:+$JOB_PATH:}$1" ;; esac; }
for tool in gh orca cargo git; do
  found="$(command -v "$tool" 2>/dev/null || true)"
  case "$found" in /*) add_path "$(dirname "$found")" ;; esac
done
for d in "$HOME/.cargo/bin" /opt/homebrew/bin /usr/local/bin \
         /Applications/Orca.app/Contents/Resources/bin /usr/bin /bin /usr/sbin /sbin; do
  add_path "$d"
done
missing=""
for tool in gh orca git; do
  (PATH="$JOB_PATH"; command -v "$tool" >/dev/null) || missing="$missing $tool"
done
if [ -n "$missing" ]; then
  echo "not found for the launchd jobs:$missing (PATH=$JOB_PATH)." >&2
  echo "Put them on this shell's PATH and run install.sh again." >&2; exit 1
fi
(PATH="$JOB_PATH"; command -v cargo >/dev/null) ||
  echo "warning: cargo not found; Cargo.lock conflict repairs will fail" >&2
if [ "$PRINT_PATH" = 1 ]; then
  echo "$JOB_PATH"
  for tool in gh orca cargo git; do
    echo "  $tool: $(PATH="$JOB_PATH"; command -v "$tool" || echo missing)"
  done
  exit 0
fi

cfg() { sed -n "s/^$1 = \"\(.*\)\"/\1/p" "$HERE/config.toml" | head -1; }
RUNNER="$(cfg runner_dir)"; RUNNER="${RUNNER/#\~/$HOME}"
REF="${REF:-$(cfg runner_ref)}"
URL="$(git -C "$HERE" remote get-url origin)"
case "$RUNNER" in "$HOME/Documents"*|"$HOME/Desktop"*|"$HOME/Downloads"*)
  echo "runner_dir $RUNNER is in a folder launchd jobs cannot read; use ~/Library/..." >&2; exit 1 ;;
esac

if [ -f "$RUNNER/.git" ]; then
  echo "$RUNNER is a worktree (its objects live in the main checkout); remove it first:" >&2
  echo "  git worktree remove \"$RUNNER\"" >&2; exit 1
elif [ ! -d "$RUNNER/.git" ]; then
  echo "cloning $URL into $RUNNER"
  mkdir -p "$(dirname "$RUNNER")"
  git clone -q "$URL" "$RUNNER"
fi
git -C "$RUNNER" fetch -q --prune origin
git -C "$RUNNER" checkout -q --detach "$REF"
echo "runner clone $RUNNER at $(git -C "$RUNNER" rev-parse --short HEAD) ($REF)"
test -f "$RUNNER/tools/merge-train/merge_train.py" || {
  echo "$REF has no tools/merge-train/merge_train.py" >&2; exit 1; }

AGENTS="$HOME/Library/LaunchAgents"
mkdir -p "$AGENTS" "$HOME/Library/Logs"
EXTRA=""
[ "$DRY" = 1 ] && EXTRA=$'\n    <string>--dry-run</string>'

render() {  # template -> installed plist
  local src="$1" dst
  dst="$AGENTS/$(basename "$1")"
  /usr/bin/python3 - "$src" "$dst" "$RUNNER" "$HOME" "$EXTRA" "$JOB_PATH" <<'PY'
import re, sys
from xml.sax.saxutils import escape
src, dst, runner, home, extra, path = sys.argv[1:]
s = open(src).read().replace("__RUNNER__", escape(runner)).replace("__HOME__", escape(home))
s = s.replace("__EXTRA_ARGS__", extra).replace("__PATH__", escape(path))
left = sorted(set(re.findall(r"__[A-Z_]+__", re.sub(r"<!--.*?-->", "", s, flags=re.S))))
if left:  # template and install.sh from different versions
    sys.exit("%s: unfilled %s; run the install.sh of the runner's version" % (src, ", ".join(left)))
open(dst, "w").write(s)
PY
  plutil -lint "$dst" >/dev/null
  launchctl bootout "gui/$(id -u)" "$dst" 2>/dev/null || true
  launchctl bootstrap "gui/$(id -u)" "$dst"
  echo "loaded $(basename "$dst")"
}

echo "creating labels (merge-ready, merge-train-paused, blocked, reference-data) if missing"
/usr/bin/python3 "$RUNNER/tools/merge-train/merge_train.py" setup || true

render "$RUNNER/tools/merge-train/launchd/com.bae.merge-train.plist"
if [ "$BOARD" = 1 ]; then
  render "$RUNNER/tools/merge-train/launchd/com.bae.progress-board.plist"
else
  launchctl bootout "gui/$(id -u)/com.bae.progress-board" 2>/dev/null || true
  rm -f "$AGENTS/com.bae.progress-board.plist"
fi
echo "launchd PATH: $JOB_PATH"
echo "done. mode: $([ "$DRY" = 1 ] && echo dry-run || echo live). log: ~/Library/Logs/bae-merge-train.log"
echo "run once now: launchctl kickstart -k gui/$(id -u)/com.bae.merge-train"

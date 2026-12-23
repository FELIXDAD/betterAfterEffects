#!/usr/bin/env bash
# `aectl free` and `aep_check` leave After Effects alone when someone may be using it, and say what is on the
# screen; a script that keeps AE busy is not taken for a dialog or a hang. Uses aectl's functions with a made-up AE; After
# Effects itself is not touched.
set -uo pipefail
TOOLS=$(cd "$(dirname "$0")/.." && pwd)
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
export BAE_AE_STATE="$dir/state" BAE_AE_LOCK_DIR="$dir/locks" AE_APP="$dir/fake.app" BAE_AE_SOURCE_ONLY=1
mkdir -p "$AE_APP/Contents/MacOS" "$dir/state"
cat > "$AE_APP/Contents/Info.plist" <<'PLIST'
{ CFBundleIdentifier = "test.fake"; CFBundleShortVersionString = "99.9"; }
PLIST
# shellcheck source=/dev/null
source "$TOOLS/aectl" status
set +e
failed=0
ae=123 stack="" screen=""
ae_pid() { echo "$ae"; }
main_thread() { echo "$stack"; }
ae_windows() { [[ -n "$screen" ]] && echo "$screen"; }
nap() { :; }
# expect NAME CODE TEXT: what `free` returns and has in its message.
expect() {
  local said rc
  said=$(free 2>&1); rc=$?
  if [[ $rc != "$2" ]] || ! grep -qF -- "$3" <<<"$said"; then
    echo "FAIL: $1: exit code $rc, said: $said"; failed=1
  fi
}

ae=""; expect "AE is not running" 0 ""
ae=123
screen="open: Adobe After Effects 2026 - /work/film.aep"
expect "someone started it" 6 "was not started by aectl"
expect "someone started it: the project" 6 "/work/film.aep"
echo 123 > "$dir/state/aectl.pid"
expect "aectl's, with a saved project" 0 ""
screen="open: Adobe After Effects 2026 - /work/film.aep *"
expect "changes not saved" 6 "changes that are not saved"
expect "changes not saved: the project" 6 "/work/film.aep *"
screen="open: Adobe After Effects 2026 - film.aep
dialog: After Effects | This file is damaged | OK"
stack="+ 739 dvaui::ui::OS_Dialog::ModalLoop()  (in dvaui) + 148"
expect "a dialog" 6 "dialog: After Effects | This file is damaged | OK"
stack="+ 751 -[NSApplication runModalForWindow:]  (in AppKit) + 292"
expect "a file dialog" 6 "waits for an answer to a dialog"
# As sampled on 2026-12-23 while AE made a Puppet mesh again in the middle of a script.
stack="+ 739 -[AEDoScriptFileCommand performDefaultImplementation]  (in AfterFXLib) + 420
+ 739 dvaui::ui::OS_Dialog::RunModalSession()  (in dvaui) + 68
+ 739 -[NSApplication runModalSession:]  (in AppKit) + 148
+ 739 -[NSApplication _doModalLoop:peek:]  (in AppKit) + 216
+ 739 FEE_TessellateMeshCallback(FRP_MeshAtom*)  (in AfterFXLib) + 80"
expect "a busy script" 6 "still runs another script"
[[ $(doing 123) == script ]] || { echo "FAIL: a busy script counts as $(doing 123)"; failed=1; }

# Three samples: of a script, of nothing (`sample` failed), of a wait in the system.
says_frozen "$stack
+ 739 ScScript::RealEngine::exec()  (in extendscript)" && { echo "FAIL: a script counts as frozen"; failed=1; }
says_frozen "" && { echo "FAIL: no sample counts as frozen"; failed=1; }
says_frozen "+ 739 -[NSXPCConnection _sendInvocation:]  (in Foundation) + 80" || { echo "FAIL: a wait does not count as frozen"; failed=1; }

# aep_check asks before it opens anything, and stops at the first file.
mkdir "$dir/bin"
cp "$TOOLS/aep_check" "$TOOLS/aep_readback.jsx" "$dir/bin/"
cat > "$dir/bin/aectl" <<'FAKE'
#!/usr/bin/env bash
echo "$*" >> "$(dirname "$0")/calls"
case "$1" in
  lock) while [[ "$1" != -- ]]; do shift; done; shift; "$@" ;;
  free) echo "aectl: After Effects (pid 5) was not started by aectl" >&2; echo "  open: film.aep" >&2; exit 6 ;;
esac
FAKE
chmod +x "$dir/bin/aectl"
touch "$dir/a.aep" "$dir/b.aep"
said=$("$dir/bin/aep_check" "$dir/a.aep" "$dir/b.aep" 2>&1); rc=$?
[[ $rc == 6 ]] || { echo "FAIL: aep_check returned $rc"; failed=1; }
grep -q 'open: film.aep' <<<"$said" || { echo "FAIL: aep_check does not name the open project: $said"; failed=1; }
grep -qE '^(run|start|stop)' "$dir/bin/calls" && { echo "FAIL: aep_check went on: $(cat "$dir/bin/calls")"; failed=1; }
[[ $(grep -c '^lock' "$dir/bin/calls") == 1 ]] || { echo "FAIL: aep_check went on to the next file"; failed=1; }
(( failed )) || echo "PASS"
exit "$failed"

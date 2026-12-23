#!/usr/bin/env bash
# The unsaved project that scripts leave open is closed when their lock ends, but never one that was there before
# or that somebody else changed. aectl's own scripts run against a made-up After Effects (fake_ae.js, its project in a
# file); After Effects itself is not touched. The cases run at the same time, each with a folder of its own.
set -uo pipefail
HERE=$(cd "$(dirname "$0")" && pwd)
export AECTL="$HERE/../aectl" HERE
top=$(cd "$(mktemp -d)" && pwd -P)
trap 'rm -rf "$top"' EXIT
export ADD='app.project.add(2)'

fail() { echo "FAIL: $name: $*" | tee -a "$top/failed"; }
# setup FILE ITEMS DIRTY: an idle After Effects that aectl started, with this project open.
setup() {
  export BAE_AE_STATE="$dir/state" BAE_AE_LOCK_DIR="$dir/locks" AE_APP="$dir/fake.app"
  mkdir -p "$AE_APP/Contents/MacOS" "$dir/state" "$dir/bin"
  cat > "$AE_APP/Contents/Info.plist" <<'PLIST'
{ CFBundleIdentifier = "test.fake"; CFBundleShortVersionString = "99.9"; }
PLIST
  echo '{}' > "$dir/state/ready.json"
  echo 123 > "$dir/state/aectl.pid"
  printf '#!/usr/bin/env bash\necho "123 S %s"\n' "$AE_APP/Contents/MacOS/After Effects" > "$dir/bin/ps"
  # AE's main thread, waiting for something to do.
  printf '#!/usr/bin/env bash\necho "    800 Thread_1 DispatchQueue_1: com.apple.main-thread  (serial)"\n' > "$dir/bin/sample"
  cat > "$dir/bin/osascript" <<FAKE
#!/usr/bin/env bash
echo event >> "$dir/events"
exec /usr/bin/osascript -l JavaScript "$HERE/fake_ae.js" "$dir/project.json" "\$*"
FAKE
  chmod +x "$dir/bin/"*
  export BAE_AE_PS="$dir/bin/ps" BAE_AE_OSASCRIPT="$dir/bin/osascript" PATH="$dir/bin:$PATH"
  echo "{\"file\": $1, \"numItems\": $2, \"dirty\": $3, \"revision\": $((1 + $2))}" > "$dir/project.json"
  : > "$dir/events"
}
# left FILE ITEMS DIRTY: what has to be open in the end.
left() {
  local now; now=$(python3 -c 'import json,sys; p=json.load(open(sys.argv[1])); print(json.dumps(p["file"]), p["numItems"], json.dumps(p["dirty"]))' "$dir/project.json")
  [[ "$now" == "$1 $2 $3" ]] || fail "open is $now, not $1 $2 $3"
  [[ -z "$(ls "$dir/state" | grep '^project-')" ]] || fail "notes stay in the state folder"
  [[ ! -e "$dir/locks/ae.lock" ]] || fail "the lock stays"
}
# Somebody adds an item in After Effects.
by_hand() { python3 -c 'import json,sys; p=json.load(open(sys.argv[1])); p["numItems"]+=1; p["revision"]+=1; p["dirty"]=True; json.dump(p,open(sys.argv[1],"w"))' "$dir/project.json"; }
export -f by_hand

a_script() {
  setup null 0 false
  local said; said=$("$AECTL" eval "$ADD" 2>&1) || fail "$said"
  left null 0 false
  grep -q "closed the unsaved project" <<<"$said" || fail "says nothing: $said"
}
a_script_that_fails() {
  setup null 0 false
  "$AECTL" eval "$ADD; throw new Error('no')" >/dev/null 2>&1
  local rc=$?; [[ $rc == 1 ]] || fail "exit code $rc"
  left null 0 false
}
# Whoever reads the output has seen enough: the lock goes all the same.
output_that_nobody_reads() {
  setup null 0 false
  "$AECTL" eval "$ADD" 2>&1 | head -1 >/dev/null
  left null 0 false
  "$AECTL" lock -- "$AECTL" eval "$ADD" 2>&1 | true
  left null 0 false
}
a_script_that_saves() {
  setup null 0 false
  "$AECTL" eval "$ADD; app.project.save('/work/a.aep')" >/dev/null 2>&1
  left '"/work/a.aep"' 2 false
  [[ $(wc -l < "$dir/events") -eq 1 ]] || fail "AE was asked again"
}
a_lock_keeps_it_between_scripts() {
  setup null 0 false
  "$AECTL" lock -- bash -c '
    "$AECTL" eval "$ADD" && "$AECTL" lock -- "$AECTL" eval "$ADD"
    "$AECTL" eval "app.project.numItems" > "$1/seen"
    exit 23' _ "$dir" >/dev/null 2>&1
  local rc=$?; [[ $rc == 23 ]] || fail "exit code $rc"
  grep -q '"value":"4"' "$dir/seen" || fail "it went away: $(cat "$dir/seen")"
  left null 0 false
}
no_script() {
  setup null 0 false
  "$AECTL" lock -- true
  left null 0 false
  [[ ! -s "$dir/events" ]] || fail "AE was asked"
}
# There before: never closed, whatever the scripts do.
unsaved_before() {
  setup null 3 true
  "$AECTL" eval "$ADD" >/dev/null 2>&1
  left null 5 true
}
saved_before() {
  setup '"/work/film.aep"' 3 false
  "$AECTL" lock -- "$AECTL" eval "$ADD" >/dev/null 2>&1
  left '"/work/film.aep"' 5 true
}
closed_by_the_script() {
  setup null 3 true
  "$AECTL" lock -- bash -c '"$AECTL" eval "app.project.close(0)"; "$AECTL" eval "$ADD"' >/dev/null 2>&1
  left null 2 true
}
# Somebody works in After Effects while the lock is held.
by_hand_after_the_script() {
  setup null 0 false; export dir
  "$AECTL" lock -- bash -c '"$AECTL" eval "$ADD"; by_hand' >/dev/null 2>&1
  left null 3 true
}
by_hand_between_scripts() {
  setup null 0 false; export dir
  "$AECTL" lock -- bash -c '"$AECTL" eval "$ADD"; by_hand; "$AECTL" eval "$ADD"' >/dev/null 2>&1
  left null 5 true
}

for name in a_script a_script_that_fails output_that_nobody_reads a_script_that_saves a_lock_keeps_it_between_scripts no_script unsaved_before \
  saved_before closed_by_the_script by_hand_after_the_script by_hand_between_scripts; do
  dir="$top/$name"; mkdir "$dir"
  ( "$name" ) &
done
wait
[[ ! -e "$top/failed" ]] || exit 1
echo "PASS"

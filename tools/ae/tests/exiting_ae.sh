#!/usr/bin/env bash
# A killed After Effects held in the process table by Adobe's crash reporter
# (`ps` state "UE", `AdobeCrashReport -p <pid>` waiting for a click): aectl must not
# count it as running, must end the reporter after killing AE, and must give up with
# a reason when something else keeps AE there. Uses a fake `ps` and sleep processes
# standing in for AE and the reporter; After Effects itself is not touched.
set -uo pipefail
HERE=$(cd "$(dirname "$0")" && pwd)
AECTL="$HERE/../aectl"
dir=$(mktemp -d)
pids=()
trap 'kill "${pids[@]}" 2>/dev/null; rm -rf "$dir"' EXIT
export BAE_AE_STATE="$dir/state" BAE_AE_LOCK_DIR="$dir/locks" AE_APP="$dir/fake.app"
mkdir -p "$AE_APP/Contents/MacOS"
cat > "$AE_APP/Contents/Info.plist" <<'PLIST'
{ CFBundleIdentifier = "test.fake"; CFBundleShortVersionString = "99.9"; }
PLIST
export FAKE_EXE="$AE_APP/Contents/MacOS/After Effects" FAKE_DIR="$dir"
# Fake ps: the fake AE runs ("S") while its stand-in lives; once that is gone it stays
# listed as exiting ("UE") while the reporter's stand-in lives, or for good when
# $dir/stuck exists.
cat > "$dir/ps" <<'PS'
#!/usr/bin/env bash
alive() { kill -0 "$1" 2>/dev/null; }
read -r ae < "$FAKE_DIR/ae"
reporter=$(cat "$FAKE_DIR/reporter" 2>/dev/null)
case "$*" in
  *comm=*)
    if alive "$ae"; then echo "$ae S $FAKE_EXE"
    elif [[ -f "$FAKE_DIR/stuck" ]] || { [[ -n "$reporter" ]] && alive "$reporter"; }; then echo "$ae UE $FAKE_EXE"
    fi ;;
  *command=*)
    [[ -n "$reporter" ]] && alive "$reporter" \
      && echo "$reporter /Library/Application Support/Adobe/Adobe Crash Reporter/AdobeCrashReport.app/Contents/MacOS/AdobeCrashReport -p $ae -l en_US" ;;
esac
PS
chmod +x "$dir/ps"
export BAE_AE_PS="$dir/ps"
fail() { echo "FAIL: $*"; exit 1; }
# A stand-in process (no job-control noise when the test kills it).
spawn() { sleep 300 >/dev/null 2>&1 & disown; echo $!; }
status() { "$AECTL" status; }

# 1. AE killed, the reporter holding it: not running, listed as exiting.
ae=$(spawn); pids+=("$ae")
reporter=$(spawn); pids+=("$reporter")
echo "$ae" > "$dir/ae"; echo "$reporter" > "$dir/reporter"
status | grep -q '"running": true' || fail "a live AE is not running: $(status)"
kill -9 "$ae"; while kill -0 "$ae" 2>/dev/null; do sleep 0.05; done
out=$(status)
grep -q '"running": false' <<<"$out" || fail "an exiting AE counts as running: $out"
grep -q "\"exiting\": \[$ae\]" <<<"$out" || fail "the exiting AE is not reported: $out"

# 2. Killing AE ends the reporter that holds it, then AE is gone.
ae=$(spawn); pids+=("$ae")
echo "$ae" > "$dir/ae"
t0=$(date +%s)
log=$(BAE_AE_SOURCE_ONLY=1 bash -c 'source "$0" status && kill_ae "$1"' "$AECTL" "$ae" 2>&1) || fail "kill_ae failed: $log"
kill -0 "$reporter" 2>/dev/null && fail "the crash reporter was not ended"
grep -q "ending Adobe's crash reporter (pid $reporter)" <<<"$log" || fail "no log line: $log"
status | grep -q '"exiting": \[\]' || fail "AE still listed: $(status)"
(( $(date +%s) - t0 < 10 )) || fail "kill_ae took too long"

# 3. Something else keeps the killed AE there: kill_ae gives up with the reason.
ae=$(spawn); pids+=("$ae")
echo "$ae" > "$dir/ae"; : > "$dir/reporter"; touch "$dir/stuck"
t0=$(date +%s)
log=$(BAE_AE_SOURCE_ONLY=1 BAE_AE_EXIT_WAIT=1 bash -c 'source "$0" status && kill_ae "$1"' "$AECTL" "$ae" 2>&1) \
  && fail "kill_ae succeeded while AE stayed in the process table"
grep -q "still exiting after 1s (ps state UE)" <<<"$log" || fail "wrong reason: $log"
(( $(date +%s) - t0 < 5 )) || fail "kill_ae waited past its limit"
rm "$dir/stuck"

# 4. AE crashes while it starts and the reporter holds it: `start` ends the reporter
# and says so at once instead of waiting for AE to be ready.
export NEW_AE=$(spawn) NEW_REPORTER=$(spawn); pids+=("$NEW_AE" "$NEW_REPORTER")
: > "$dir/ae"; : > "$dir/reporter"
t0=$(date +%s)
log=$(BAE_AE_SOURCE_ONLY=1 bash -c '
  source "$0" status
  install() { :; }
  open() {
    echo "$NEW_AE" > "$FAKE_DIR/ae"; echo "$NEW_REPORTER" > "$FAKE_DIR/reporter"
    (sleep 0.8; kill -9 "$NEW_AE") >/dev/null 2>&1 &
  }
  start' "$AECTL" 2>&1) && fail "start succeeded with an AE that crashed"
grep -q "crashed while starting (pid $NEW_AE)" <<<"$log" || fail "wrong reason: $log"
kill -0 "$NEW_REPORTER" 2>/dev/null && fail "the crash reporter was not ended"
(( $(date +%s) - t0 < 10 )) || fail "start waited for an AE that had crashed"
echo PASS

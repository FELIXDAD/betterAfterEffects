#!/bin/bash
# Evaluates cases.tsv in the After Effects on this machine and stores the
# results next to it as ae-javascript.tsv / ae-extendscript.tsv.
#   tools/ae/aectl lock -- crates/bae-anim/tests/expr_compat/run_ae.sh javascript
#   tools/ae/aectl lock -- crates/bae-anim/tests/expr_compat/run_ae.sh extendscript
# AE may not read ~/Documents, so the files go through /private/tmp. Cases
# that crash AE are listed in ae_crash.txt (a crashed run adds the case it was
# on; run again until it passes).
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../../../.." && pwd)"
case "${1:-javascript}" in
  javascript) engine="javascript-1.0"; name=javascript ;;
  extendscript) engine="extendscript"; name=extendscript ;;
  *) echo "usage: $0 javascript|extendscript" >&2; exit 2 ;;
esac
dir=/private/tmp/bae-expr-compat
mkdir -p "$dir"
cp "$here/cases.tsv" "$here/wrapper.js" "$here/ae_crash.txt" "$dir/"
rm -f "$dir/ae-$name.tsv" "$dir/progress.txt"
{
  printf 'var DIR = "%s";\nvar ENGINE = "%s";\n' "$dir" "$engine"
  cat "$here/ae_scene.jsx"
} > "$dir/run-$name.jsx"
# A case that crashes AE leaves it hanging on its crash reporter.
pkill -f AdobeCrashReport.app || true
"$root/tools/ae/aectl" status | grep -q '"owned_by_aectl": true' || "$root/tools/ae/aectl" start >/dev/null
if ! "$root/tools/ae/aectl" run "$dir/run-$name.jsx" --timeout "${AE_TIMEOUT:-900}"; then
  # It crashed or hung: the case it was on goes to ae_crash.txt (run again).
  if [[ -s "$dir/progress.txt" ]]; then
    echo "AE stopped at $(cat "$dir/progress.txt"); added to ae_crash.txt" >&2
    { cat "$dir/progress.txt"; echo; } >> "$here/ae_crash.txt"
  fi
  pkill -f AdobeCrashReport.app || true
  "$root/tools/ae/aectl" stop --force >/dev/null 2>&1 || true
  exit 1
fi
cp "$dir/ae-$name.tsv" "$here/ae-$name.tsv"
echo "wrote $here/ae-$name.tsv"

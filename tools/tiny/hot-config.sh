#!/bin/bash
# A cargo configuration that has every function compiled for size but those the time goes to
# (tools/tiny/hot.txt, made by hot.py).
#
#   tools/tiny/hot-config.sh <bae with symbols, or its bitcode> <symdump program> <target triple> > hot.toml
#   cargo build --config hot.toml ...
#
# The names in the program change with the packages, their features and the compiler, not with
# the options here: take them from any build of the same sources without this configuration.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
bin=${LLVM_BIN:-$(rustc --print sysroot)/lib/rustlib/$(rustc -vV | sed -n 's/^host: //p')/bin}
names=$(mktemp); trap 'rm -f "$names" "$names.readable"' EXIT
"$bin/llvm-nm" --defined-only -j "$1" | sort -u > "$names"
"$2" --names < "$names" > "$names.readable"
echo "[target.$3]"
echo "rustflags = ["
case $3 in *windows*) echo '  "-Cstrip=none", "-Ctarget-feature=+sse4.2,+popcnt,+cmpxchg16b",' ;; esac
echo '  "-Zlocation-detail=none",'
echo '  "-Cllvm-args=-force-attribute=minsize",'
paste "$names" "$names.readable" | awk -F'\t' -v hot="$here/hot.txt" '
  BEGIN { while ((getline line < hot) > 0) if (line !~ /^#/) { keep[line] = 1; want++ } }
  $2 in keep && $1 ~ /^_+R/ {
    n = $1; sub(/^__R/, "_R", n)
    print "  \"-Cllvm-args=-force-remove-attribute=" n ":minsize\","; kept++; seen[$2] = 1
  }
  END { for (k in seen) found++; printf "%d of the %d hot functions found (%d copies)\n", found, want, kept > "/dev/stderr" }'
echo "]"

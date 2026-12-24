#!/bin/bash
# Options for LLVM's `forceattrs` pass that have everything compiled for size but the
# functions the time goes to (tools/tiny/hot.txt, made by hot.py), as a response file.
#
#   tools/tiny/hot.sh <in.bc> <symdump program> > hot.rsp
#   opt -passes='forceattrs,lto<O2>' @hot.rsp ...
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
bin=$(rustc --print sysroot)/lib/rustlib/$(rustc -vV | sed -n 's/^host: //p')/bin
names=$(mktemp); trap 'rm -f "$names" "$names.readable"' EXIT
# (Mach-O names have one more underscore in the list than in the code itself.)
"$bin/llvm-nm" --defined-only -j "$1" | sort -u > "$names"
"$2" --names < "$names" > "$names.readable"
echo "-force-attribute=minsize"
echo "-force-attribute=optsize"
paste "$names" "$names.readable" | awk -F'\t' -v hot="$here/hot.txt" '
  BEGIN { while ((getline line < hot) > 0) if (line !~ /^#/) { keep[line] = 1; want++ } }
  $2 in keep {
    n = $1; sub(/^__R/, "_R", n); sub(/^__ZN/, "_ZN", n); if (n == $1 && apple) sub(/^_/, "", n)
    print "-force-remove-attribute=" n ":minsize"; print "-force-remove-attribute=" n ":optsize"; kept++
  }
  END { printf "%d of the %d hot functions are in there, everything else for size\n", kept, want > "/dev/stderr" }'

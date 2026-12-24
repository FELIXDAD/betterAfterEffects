#!/bin/bash
# One set of options for the last optimization step and the code generator, on a bitcode file
# from cross.sh: prints the size of the program's sections, as they are and packed.
#
#   tools/tiny/try.sh <in.bc> <target triple> <name> "<passes>" "<opt options>" "<llc options>"
#
# The program is linked with what is missing (system and C libraries) left open: sizes are
# those of the Rust code.
set -euo pipefail
in=$1 target=$2 name=$3 passes=$4 optargs=$5 llcargs=$6
here=$(cd "$(dirname "$0")" && pwd)
bin=$(rustc --print sysroot)/lib/rustlib/$(rustc -vV | sed -n 's/^host: //p')/bin
work=${WORK:-$(mktemp -d)}; mkdir -p "$work"
# `@hot` in the options: everything for size but the functions of hot.txt.
if [[ $optargs == *@hot* ]]; then
  "$here/hot.sh" "$in" "$SYMDUMP" > "$work/$name.rsp" 2> "$work/$name.hot"
  optargs=${optargs/@hot/@$work/$name.rsp}
fi
s=$(date +%s)
"$bin/opt" -passes="$passes" $optargs "$in" -o "$work/$name.bc"
m=$(date +%s)
"$bin/llc" -O2 -filetype=obj -relocation-model=pic -function-sections -data-sections $llcargs "$work/$name.bc" -o "$work/$name.o"
rm "$work/$name.bc"
e=$(date +%s)
case $target in
  *apple*) "$bin/rust-lld" -flavor darwin -arch arm64 -platform_version macos 12.0 26.0 -dead_strip \
      -undefined dynamic_lookup -o "$work/$name" "$work/$name.o" ;;
  *) "$bin/rust-lld" -flavor link /nologo /force:unresolved /nodefaultlib /entry:main /subsystem:console \
      /opt:ref,icf "/out:$work/$name" "/map:$work/$name.map" "$work/$name.o" 2> "$work/$name.log" || { tail -5 "$work/$name.log"; exit 1; } ;;
esac
rm "$work/$name.o"
echo "### $name: opt $((m - s)) s, llc $((e - m)) s"
echo "\`$passes\` \`$optargs\` \`$llcargs\`"
[ -f "$work/$name.hot" ] && cat "$work/$name.hot"
python3 "$here/squeeze.py" "$work/$name"
# What each function costs, for the map.
if [ -n "${COST:-}" ] && [ -n "${MAPS:-}" ]; then
  case $target in *apple*) "$SYMDUMP" "$work/$name" > "$work/$name.tsv" ;; *) "$SYMDUMP" --coff "$work/$name" "$work/$name.map" > "$work/$name.tsv" ;; esac
  "$COST" "$work/$name" "$work/$name.tsv" "$MAPS/$name.cost.tsv" 2> "$work/$name.kinds" || true
  echo; head -1 "$work/$name.kinds"
  gzip -f "$MAPS/$name.cost.tsv"
fi

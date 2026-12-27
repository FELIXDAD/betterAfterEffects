#!/bin/bash
# In a checkout with bpr built: every dialog and panel of the tables, in both languages, into out/
set -u; B=$PWD/target/debug/bpr; W=$PWD/crates/bae-ui-edit/windows; export BAE_WINDOWS=$W
one() { # LANG KIND ID
  export BAE_LANG=$1 BAE_HOME=$(mktemp -d); f=out/$1-$3
  if [ $2 = dialog ]; then BAE_SMOKE_SIZE=1100x900 BAE_SMOKE_INVOKE=$3 BAE_SMOKE_SCREENSHOT=$f.bmp $B --headless --smoke-test 260 > $f.txt 2>&1
  else BAE_SMOKE_SIZE=720x900 BAE_SMOKE_PANELS="$3@340x860,$3@320x540" BAE_SMOKE_SCREENSHOT=$f.bmp $B --headless --smoke-test 6 > $f.txt 2>&1; fi
  convert $f.bmp $f.png && rm -f $f.bmp $f.txt; rm -rf "$BAE_HOME"; }
export -f one; export B
for l in zh-CN en; do sed -nE "s/^(dialog|panel) ([a-z_.]+) .*/$l \1 \2/p" $W/*.txt | grep -v " context\."; done > list
wc -l list; time xargs -P 4 -n 3 bash -c 'one "$@"' _ < list; ls out | wc -l; ls out/*.txt 2>/dev/null | head; head -c 1500 $(ls out/*.txt 2>/dev/null | head -1) /dev/null

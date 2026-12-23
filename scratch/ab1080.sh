#!/bin/bash
# ab1080.sh <rounds> <bin>...: playback_4k with each binary in turn.
cd /private/tmp/speed; n=$1; shift
for i in $(seq $n); do for b in "$@"; do ./$b --ignored --nocapture --test-threads 1 playback_4k::playback_4k 2>&1 | awk -v b=$b '/fps=/{o=b;for(i=1;i<=NF;i++)if($i~/^(effects|layers|fps|cpu_ms|pool_mib)=/){split($i,a,"=");o=o" "a[2]}print o} /panick/'; done; done

#!/bin/zsh
# Runs the FMT driver in BAE on macOS (test only).
#   fmt-drive.sh <bae binary> <felix-motion-toolbox checkout> <work folder> [native|quickjs]
# Builds FMT into <work>/home (BAE_HOME), installs the driver next to it,
# waits for "FMTD … done" (the driver quits BAE) and prints the results.
setopt nonomatch
HERE=${0:A:h}; BAE=$1; FMT=$2; WORK=$3; ENGINE=${4:-native}
H=$WORK/home; X=$H/data/CEP/extensions; OUT=$WORK/fmt-$ENGINE.txt
mkdir -p $X
rm -rf $X/com.felix.motiontoolbox $X/bae.test.fmtdriver
python3 -I $HERE/build-fmt.py $FMT $X/com.felix.motiontoolbox || exit 1
cp -R $HERE/../bae.test.fmtdriver $X/
if [ "$ENGINE" = quickjs ]; then export BAE_SCRIPT_ENGINE=quickjs; else unset BAE_SCRIPT_ENGINE; fi
(BAE_HOME=$H $BAE --log info > $OUT 2>&1 & echo $! > $WORK/pid)
P=$(cat $WORK/pid)
for i in $(seq 1 600); do grep -q 'FMTD.*done' $OUT && break; kill -0 $P 2>/dev/null || break; sleep 1; done
Q=killed; for i in $(seq 1 20); do kill -0 $P 2>/dev/null || { Q=exited-itself; break; }; sleep 1; done
kill $P 2>/dev/null
rm -rf $X/bae.test.fmtdriver
echo "$ENGINE: $Q, ok $(grep -c 'FMTD.* ok' $OUT), FAIL $(grep -c 'FMTD.*FAIL' $OUT), log $OUT"
grep -a 'FMTD' $OUT | sed 's/.*FMTD [0-9.]*s //' | grep 'FAIL' | cut -c1-200

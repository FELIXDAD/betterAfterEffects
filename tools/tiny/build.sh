#!/bin/bash
# One build of the size experiment, on either system.
#
#   tools/tiny/build.sh <variant>
#
# Leaves bae[.exe] with symbols, the list of its symbols, the packed cost of each function
# and the whole program's code before the last optimization step (merged.bc) in $OUT
# (default target/tiny/<variant>).
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
variant=$1
host=$(rustc -vV | tr -d '\r' | sed -n 's/^host: //p')
OUT=${OUT:-target/tiny/$variant}
mkdir -p "$OUT"
export RUSTC_BOOTSTRAP=1 CARGO_INCREMENTAL=0
CARGO=${CARGO_CMD:-cargo}
target=$host
source tools/tiny/variant.sh
case $host in *windows*) ;; *) export CARGO_PROFILE_RELEASE_DEBUG=0 ;; esac
export RUSTFLAGS="$flags"
$CARGO rustc --locked --release -p bae --bin bae --target "$host" "${args[@]}" -- \
  -C save-temps --print link-args | tee "$OUT/link-args.txt" | cut -c1-300
dir=$(ls -dt target/$host/release/build/bae/*/out | head -1)
mv "$dir"/*.lto.after-restriction.bc "$OUT/merged.bc"
rm -f "$dir"/*.bc "$dir"/*.rcgu.o
case $host in
  *windows*) cp target/$host/release/bae.exe target/$host/release/bae.pdb "$OUT/" ;;
  *) cp target/$host/release/bae "$OUT/" ;;
esac

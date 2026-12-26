#!/bin/bash
# One smaller build of `bae-cli` and the plug-in helper, on either system.
#
#   tools/headless/build.sh <options, comma separated> <output folder>
#
#   plain   as every release is built
#   std     the standard library compiled with the program
#   hot     everything for size but the functions the time goes to (hot.txt, made by sample.py). Their
#           names are taken from a build without it, which is left in <output folder>/before
#   fresh   the list is made anew from that build before it is used (on a Mac)
#   anyway  a list that is out of date does not stop the build
#
# Leaves the two programs, their symbols and sizes.tsv.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
options=",$1,"; out=$2
has() { [[ $options == *",$1,"* ]]; }
host=$(rustc -vV | tr -d '\r' | sed -n 's/^host: //p')
windows=; [[ $host == *windows* ]] && windows=1
exe=${windows:+.exe}
py=$(command -v python3 || command -v python)
root=$PWD; [ -z "$windows" ] || root=$(cygpath -m "$PWD")
export CARGO_INCREMENTAL=0
flags=; [ -z "$windows" ] || flags="-Cstrip=none"
args=(--release --target "$host" -p bae -p bae-aex-runner)
if has std; then
  rustup component add rust-src
  export RUSTC_BOOTSTRAP=1
  args+=(-Zbuild-std=std,panic_abort)
fi
args+=(--locked)

build() { # <more flags> <folder>
  mkdir -p "$2"; touch "$2/began"
  local release=target/$host/release
  RUSTFLAGS="$flags $1" cargo build "${args[@]}" --bin bae-aex-runner
  # (link.exe reads LINK: a map with the names of all functions beside each program. With a
  # slash, Git's shell takes it for a path.)
  if [ -n "$windows" ]; then
    LINK=-MAP RUSTFLAGS="$flags $1" cargo build "${args[@]}" --bin bae-cli
    local map; map=$(find "$release" -name 'bae?cli*.map' -newer "$2/began" | head -1)
    [ -n "$map" ] || { echo "no map of bae-cli:"; find "$release" -name '*.map' | head; exit 1; }
    grep -oE '\b_R[A-Za-z0-9_.$]+' "$map" | sort -u > "$2/names"
    cp "$release/bae_cli.pdb" "$2/"
  else
    RUSTFLAGS="$flags $1" cargo build "${args[@]}" --bin bae-cli
    local symbols; symbols=$(find "$release" -maxdepth 1 -name 'bae?cli.dSYM')
    cp -RL "$symbols" "$2/bae-cli.dSYM" # (a link to the build folder)
    "$(rustc --print sysroot)/lib/rustlib/$host/bin/llvm-nm" --defined-only -j "$2"/bae-cli.dSYM/Contents/Resources/DWARF/* | sort -u > "$2/names"
  fi
  cp "$release/bae-cli$exe" "$release/bae-aex-runner$exe" "$2/"
  # (Address, size and readable name of every function: for tools/headless/sample.py.)
  if [ -n "$windows" ]; then "$symdump" "$2/bae-cli$exe" "$2/bae_cli.pdb"; else "$symdump" "$2"/bae-cli.dSYM/Contents/Resources/DWARF/*; fi | gzip -9 > "$2/symbols.tsv.gz"
  "$py" tools/headless/sections.py "$2/bae-cli$exe" "$2/bae-aex-runner$exe" | tee "$2/sizes.tsv"
  wc -l "$2/names"
}

rustup component add llvm-tools
(cd tools/tiny/symdump && cargo build --release --target-dir "$root/target/tools")
symdump=$root/target/tools/release/symdump
if has hot; then
  build "" "$out/before"
  if has fresh; then
    "$py" tools/headless/sample.py "$out/before/bae-cli" "$out/before/symbols.tsv.gz" --write || has anyway
  fi
  cp tools/headless/hot.txt "$out/"
  anyway=; if has anyway; then anyway=--anyway; fi
  "$py" tools/headless/hot.py "$out/before/names" "$symdump" tools/headless/hot.txt $anyway ${windows:+--system windows} > hot.rsp
  build "-Cllvm-args=@$root/hot.rsp" "$out"
else
  build "" "$out"
fi

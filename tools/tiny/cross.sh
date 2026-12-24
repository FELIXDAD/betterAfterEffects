#!/bin/bash
# The whole program's code before the last optimization step (one bitcode file), for either
# system, on a Linux machine: the C libraries are left out (stubs) and nothing is linked.
#
#   tools/tiny/cross.sh <target triple> <variant> <out.bc>
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
target=$1 variant=$2 out=$(realpath -m "$3")
stubs=$(mktemp -d); trap 'rm -rf "$stubs"' EXIT
cat > "$stubs/cc" <<'S'
#!/bin/bash
# Stands in for the C compiler, the librarian and the linker: every output is made, empty.
make() { [ -n "$1" ] || return 0; mkdir -p "$(dirname "$1")"; case $1 in *.lib|*.a) printf '!<arch>\n' > "$1" ;; *) : > "$1"; chmod +x "$1" ;; esac; }
prev=
for a in "$@"; do
  case $prev in -o|/Fo|-Fo) make "$a"; prev=; continue ;; esac
  case $a in
    -o|/Fo|-Fo) prev=$a; continue ;;
    /Fo*|-Fo*) make "${a:3}" ;;
    /out:*|-out:*|/OUT:*|-OUT:*) make "${a:5}" ;;
    *.lib|*.a) [ -e "$a" ] || make "$a" ;;
  esac
  prev=
done
exit 0
S
chmod +x "$stubs/cc"
under=${target//-/_}; upper=$(echo "$under" | tr a-z A-Z)
export "CC_$under=$stubs/cc" "CXX_$under=$stubs/cc" "AR_$under=$stubs/cc" "CARGO_TARGET_${upper}_LINKER=$stubs/cc"
export RUSTC_BOOTSTRAP=1 CARGO_INCREMENTAL=0 CARGO_PROFILE_RELEASE_DEBUG=0 SDKROOT=/ MACOSX_DEPLOYMENT_TARGET=11.0
source tools/tiny/variant.sh
if [ -n "$patched" ]; then
  # Into the toolchain itself: this machine is thrown away afterwards.
  [ -n "${GITHUB_ACTIONS:-}" ] || { echo "only on a GitHub machine: std.patch changes the toolchain" >&2; exit 2; }
  patch -p1 -d "$(rustc --print sysroot)/lib/rustlib/src/rust" < tools/tiny/std.patch
fi
export RUSTFLAGS="$flags"
# The compiler is stopped once that file is whole: what it would do next is what try.sh does.
cargo rustc --locked --release -p bae --bin bae --target "$target" "${args[@]}" -- -C save-temps -C strip=none &
build=$! last=0 file=
while kill -0 $build 2>/dev/null; do
  sleep 10
  file=$(ls target/$target/release/build/bae/*/out/*.lto.after-restriction.bc 2>/dev/null | head -1 || true)
  [ -n "$file" ] || continue
  size=$(stat -c %s "$file")
  if [ "$size" -gt 100000000 ] && [ "$size" = "$last" ]; then pkill -x rustc || true; break; fi
  last=$size
done
wait $build || [ -n "$file" ]
ls -la "$(dirname "$file")"
mkdir -p "$(dirname "$out")"
mv "$file" "$out"
rm -rf target/$target/release/build/bae

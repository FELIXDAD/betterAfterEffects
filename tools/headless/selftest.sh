#!/bin/bash
# Runs build.sh on a workspace of three small functions: a mistake in the script shows in a
# minute, not after the half hour the real programs take.
#
#   tools/headless/selftest.sh <options of build.sh>
set -euo pipefail
root=$(git rev-parse --show-toplevel)
options=$(echo "$1" | tr , '\n' | grep -v '^serde$' | paste -sd, - || true)
[ -n "$options" ] || options=plain
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT
cd "$work"
mkdir -p tools/tiny apps/bae/src crates/bae-aex-runner/src
cp -R "$root/tools/headless" tools/
mkdir tools/tiny/symdump && cp -R "$root"/tools/tiny/symdump/{Cargo.toml,Cargo.lock,src} tools/tiny/symdump/
cp "$root/rust-toolchain.toml" .
cat > Cargo.toml <<'T'
[workspace]
members = ["apps/bae", "crates/bae-aex-runner"]
exclude = ["tools"]
resolver = "2"
T
# The release profile as it is, without the overrides of packages.
awk '/^\[/ { on = ($0 == "[profile.release]") } on' "$root/Cargo.toml" >> Cargo.toml
printf '[package]\nname = "bae"\nversion = "0.0.0"\nedition = "2024"\n[[bin]]\nname = "bae-cli"\npath = "src/main.rs"\n' > apps/bae/Cargo.toml
printf '[package]\nname = "bae-aex-runner"\nversion = "0.0.0"\nedition = "2024"\n' > crates/bae-aex-runner/Cargo.toml
echo 'fn main() { println!("runner"); }' > crates/bae-aex-runner/src/main.rs
cat > apps/bae/src/main.rs <<'T'
#[inline(never)]
fn hot(x: &mut [f32]) { for v in x.iter_mut() { *v = *v * 3.0 + 1.0; } }
#[inline(never)]
fn cold(x: &mut [f32]) { for v in x.iter_mut() { *v = *v * 5.0 + 2.0; } }
fn main() {
    let mut a: Vec<f32> = std::env::args().map(|s| s.len() as f32).collect();
    hot(&mut a);
    cold(&mut a);
    println!("{a:?}");
}
T
echo 'bae_cli::hot' > tools/tiny/hot.txt
cargo generate-lockfile -q
git init -q . && git add -A . && git -c user.name=x -c user.email=x@example.com commit -qm x
bash tools/headless/build.sh "$options" out > log.txt 2>&1 || { tail -30 log.txt; echo "build.sh does not work"; exit 1; }
grep -E "hot functions found|^bae" log.txt
exe=; [ -f out/bae-cli.exe ] && exe=.exe
"out/bae-cli$exe" x > /dev/null
test -s out/names && test -s out/sizes.tsv
if [[ ",$options," == *,hot,* ]]; then
  # Eight at a time when hot, one when small: the cold one is shorter, only with the options.
  size() { awk -v n="$2" -F'\t' '$1 ~ n { print $2 }' "$1"; }
  before=$(size out/before/sizes.tsv '^bae-cli') after=$(size out/sizes.tsv '^bae-cli')
  echo "$before bytes before, $after after"
  grep -q "force-remove-attribute=.*3hot:minsize" hot.rsp
fi
echo "build.sh works ($options)"

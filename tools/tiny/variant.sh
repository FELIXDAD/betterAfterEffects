# Sourced by build.sh and cross.sh. In: $variant, $target. Out: $flags (RUSTFLAGS), $args
# (cargo's), $patched (whether the standard library gets std.patch).
flags= args=() level= patched=
case $target in
  # What .cargo/config.toml sets there: RUSTFLAGS replaces it.
  *windows*) flags="-C strip=none -C target-feature=+sse4.2,+popcnt,+cmpxchg16b" ;;
esac
std=(-Zbuild-std=std,panic_abort)
case $variant in
  # As it is released.
  base) ;;
  # Everything for size, and the standard library with it.
  z) level=z; args+=("${std[@]}") ;;
  # And no source positions in panics.
  zl) level=z; flags="$flags -Zlocation-detail=none"; args+=("${std[@]}") ;;
  # And the standard library's own small variants.
  zls) level=z; flags="$flags -Zlocation-detail=none"; args+=("${std[@]}" -Zbuild-std-features=optimize_for_size) ;;
  # And our own standard library: one sort, one map growth, one tree (std.patch).
  zp) level=z; flags="$flags -Zlocation-detail=none"; args+=("${std[@]}"); patched=1 ;;
  # And no texts for what fails inside: a trap (to see what it would save).
  zpt) level=z; flags="$flags -Zlocation-detail=none"; args+=("${std[@]}" --config 'profile.release.panic="immediate-abort"' -Zpanic-immediate-abort); patched=1 ;;
  # And more of the compiler's own passes before LLVM.
  zpm) level=z; flags="$flags -Zlocation-detail=none -Zmir-opt-level=3"; args+=("${std[@]}"); patched=1 ;;
  # As it is released, with the patched standard library compiled along.
  p) flags="$flags -Zlocation-detail=none"; args+=("${std[@]}"); patched=1 ;;
  *) echo "unknown variant $variant" >&2; exit 2 ;;
esac
if [ -n "$level" ]; then
  args+=(--config "profile.release.opt-level=\"$level\"")
  for p in $(sed -n 's/^\[profile.release.package.\(.*\)\]/\1/p' Cargo.toml); do
    args+=(--config "profile.release.package.$p.opt-level=\"$level\"")
  done
fi
args+=(--config 'profile.release.package.bae.strip="none"')

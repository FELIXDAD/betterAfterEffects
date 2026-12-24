# Sourced by build.sh and cross.sh. In: $variant, $target. Out: $flags (RUSTFLAGS), $args (cargo's).
flags= args=() level=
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
  *) echo "unknown variant $variant" >&2; exit 2 ;;
esac
if [ -n "$level" ]; then
  args+=(--config "profile.release.opt-level=\"$level\"")
  for p in $(sed -n 's/^\[profile.release.package.\(.*\)\]/\1/p' Cargo.toml); do
    args+=(--config "profile.release.package.$p.opt-level=\"$level\"")
  done
fi
args+=(--config 'profile.release.package.bae.strip="none"')

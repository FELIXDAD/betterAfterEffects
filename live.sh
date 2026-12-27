# 1798411800
x11() { sed -i "s/features = \[\"rwh_06\"\]/features = [\"rwh_06\", \"x11\"]/" Cargo.toml; sed -i "s/features = \[\"wgpu_no_default_features\"\]/features = [\"wgpu_no_default_features\", \"x11\"]/" crates/bae-ui/Cargo.toml; }
[ "$(uname)" = Linux ] && x11
echo "== cargo test -q --no-fail-fast -p bae-interop-ai -p bae-draw 2>&1 | grep -A8 'FAILED|panicke"
cargo test -q --no-fail-fast -p bae-interop-ai -p bae-draw 2>&1 | grep -A8 'FAILED\|panicked\|^error' | head -30; echo "-- ended with $?"

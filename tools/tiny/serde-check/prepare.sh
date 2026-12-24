#!/bin/bash
# Makes old/ from cargo's copies of serde 1.0.229 (run `cargo fetch` in the repository first).
set -euo pipefail
cd "$(dirname "$0")"
from=$(ls -d "${CARGO_HOME:-$HOME/.cargo}"/registry/src/*/serde_core-1.0.229 | head -1)
dir=$(dirname "$from")
v=1.0.229
rm -rf old && mkdir old
for c in serde serde_derive; do
  [ -d "$dir/$c-$v" ] || { mkdir -p old/dl && curl -sL "https://static.crates.io/crates/$c/$c-$v.crate" | tar xz -C old/dl; }
  cp -R "$([ -d "$dir/$c-$v" ] && echo "$dir" || echo old/dl)/$c-$v" "old/$c"
done
cp -R "$from" old/serde_core
chmod -R u+w old
python3 - <<'P'
import re
p = 'old/serde/Cargo.toml'; s = open(p).read()
s = s.replace('name = "serde"\nversion', 'name = "serde_old"\nversion', 1).replace('name = "serde"\npath', 'name = "serde_old"\npath')
s = re.sub(r'(\[dependencies\.serde_derive\]\n)version = "[^"]*"', r'\1package = "serde_derive_old"\npath = "../serde_derive"', s)
open(p, 'w').write(s)
p = 'old/serde_derive/Cargo.toml'; s = open(p).read()
open(p, 'w').write(s.replace('name = "serde_derive"\nversion', 'name = "serde_derive_old"\nversion', 1))
P

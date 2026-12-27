#!/bin/bash
export BAE_HOME=$(mktemp -d); P=crates/bae-interop-edit/tests/data/premiere_sample.prproj
for l in zh-CN en; do for s in 495x625 320x540; do
BAE_LANG=$l BAE_SMOKE_SIZE=$s BAE_SMOKE_PANELS=edit_project@$s BAE_SMOKE_SCREENSHOT=out/$l-$s.bmp target/debug/bpr --headless --smoke-test 60 $P > out/$l-$s.txt 2>&1; convert out/$l-$s.bmp out/$l-$s.png; rm -f out/*.bmp; done
BAE_LANG=$l BAE_SMOKE_SIZE=1920x1080 BAE_SMOKE_SCREENSHOT=out/$l-all.bmp target/debug/bpr --headless --smoke-test 60 $P > out/$l-all.txt 2>&1; convert out/$l-all.bmp out/$l-all.png; rm -f out/*.bmp; done; ls -la out

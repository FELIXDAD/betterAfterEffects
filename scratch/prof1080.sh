#!/bin/bash
cd /private/tmp/speed
rm -f pass1080.log
BAE_PASS_LOG=/private/tmp/speed/pass1080.log BAE_BENCH_FRAMES=${1:-60} ./prof-bin --ignored --nocapture --test-threads 1 playback_4k::playback_4k 2>&1 | grep -o "effects=.*fps=[0-9.]*"

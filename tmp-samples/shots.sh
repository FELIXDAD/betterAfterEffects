shot() { BAE_SMOKE_SCREENSHOT=$PWD/out/$1.bmp BAE_SMOKE_INVOKE="$3" target/debug/bai --headless --smoke-test 4000 "$2" 2>&1 | tail -2; }
shot rgb tmp-samples/0.bae 'draw.rulers|draw.fit_all'
shot cmyk tmp-samples/1.bae 'draw.fit_all'
shot hard tmp-samples/2.bae 'draw.fit_artboard'
BAE_SMOKE_SCALE=2 BAE_SMOKE_SIZE=1000x700 shot retina tmp-samples/2.bae 'draw.fit_artboard|draw.zoom_in'

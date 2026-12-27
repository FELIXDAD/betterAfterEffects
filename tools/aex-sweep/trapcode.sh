#!/bin/bash
# Everything that is measured of the Trapcode effects, against After Effects. Wants them installed, and a licence or a
# running trial. One After Effects at a time.
#
#   trapcode.sh ae   <python> [name]        what After Effects draws. First, and at once: a trial runs out. It is kept,
#                                           and goes on where it stopped.
#   trapcode.sh bae  <python> <bae> [name]  BAE draws the same, and the tables are made. Any time, as often as BAE changes.
#   trapcode.sh back <python> <bae> [name]  After Effects draws what BAE saved: its last part that needs the trial.
#
# <python> has numpy and Pillow; [name] is a part of an effect's name. BAE_SWEEP is the folder of it all (~/bae-sweep).
# TRAPCODE_AS=<match name> tries the script itself out with another effect in the place of each, TRAPCODE_ONLY=<part of a
# parameter's name> with a few pictures, TRAPCODE_PLUG_INS=<folder> with plug-ins that are not installed.
set -u
step=$1 python=$2 bae= only=
case $step in ae) only=${3:-} ;; bae | back) bae=$3 only=${4:-} ;; *) sed -n '2,13p' "$0"; exit 2 ;; esac
here=$(cd "$(dirname "$0")" && pwd)
root=${BAE_SWEEP:-$HOME/bae-sweep}
mkdir -p "$root"
[[ -f $root/beats.wav ]] || python3 "$here/setups/sound.py" "$root"
more=()
[[ -n ${TRAPCODE_PLUG_INS:-} ]] && more+=(--plug-ins "$TRAPCODE_PLUG_INS")
# A licence may only be found in the usual home folder: then After Effects runs with its window.
if [[ ! -f $root/app.txt ]]; then
    if "$python" "$here/sweep.py" --list --out "$root" ${more[@]+"${more[@]}"} > "$root/effects.txt" 2> "$root/list.err" && [[ -s $root/effects.txt ]]; then
        echo no > "$root/app.txt"
    else
        "$python" "$here/sweep.py" --list --app --out "$root" > "$root/effects.txt" || exit 1
        echo yes > "$root/app.txt"
    fi
fi
[[ $(cat "$root/app.txt") == yes ]] && more+=(--app)
case $step in bae) more+=(--bae "$bae") ;; back) more+=(--bae "$bae" --back) ;; esac

run() { # name in the list, scene, further arguments
    local want=$1 scene=$2 match folder start=$SECONDS
    shift 2
    [[ -n $only && $want != *"$only"* ]] && return
    match=${TRAPCODE_AS:-$(awk -F'\t' -v n="$want" 'tolower($2) == tolower(n) || tolower($1) == tolower("tc " n) { print $1; exit }' "$root/effects.txt")}
    [[ -z $match ]] && { echo "== $want: not installed"; return; }
    folder=$root/${want// /-}-$scene
    [[ " $* " == *" --depth 16 "* ]] && folder+=-16
    [[ " $* " == *" --presets "* ]] && folder+=-presets
    [[ " $* " == *" --speed "* ]] && folder+=-speed
    echo "== $want, $scene"
    local setup=()
    [[ -f $here/setups/$scene.jsx ]] && setup=(--setup "$here/setups/$scene.jsx")
    "$python" "$here/sweep.py" --effect "$match" --out "$folder" ${setup[@]+"${setup[@]}"} "$@" ${more[@]+"${more[@]}"} ${TRAPCODE_ONLY:+--only "$TRAPCODE_ONLY"} 2>&1 | tail -14
    echo "   $((SECONDS - start)) s"
}
# The presets that come with an effect, if they are files (.ffx).
presets() {
    local at
    at=$(find /Applications/Adobe\ After\ Effects\ */{Plug-ins,Presets} "/Library/Application Support/Adobe/Common/Plug-ins" -type d -iname "*$1*" 2>/dev/null |
        while read -r d; do find "$d" -name '*.ffx' -print -quit | grep -q . && { echo "$d"; break; }; done)
    [[ -n $at ]] && run "$1" "$2" --presets "$at"
}
# (Not in the last step: it is about what is saved.)
fast() { [[ $step == back ]] || run "$1" "$2" --speed "${@:3}"; }
# The defaults at other times, too: what grows, and what starts late.
times=(--time 1,0,0.2,2.5)

run Particular camera "${times[@]}"
run Particular plain "${times[@]}"
run Particular camera --depth 16 --only "Color"
run Particular camera-lights --only "Emitter"
run Particular text-mask --only "Emitter"
run Particular layers-3d --only "Layer"
run Form camera "${times[@]}"
run Form plain "${times[@]}"
run Form layers-3d --only "Layer"
run Form sound --only "Audio"
run Mir camera "${times[@]}"
run Mir camera-lights --only "Shad"
run Tao camera "${times[@]}"
run Tao text-mask --only "Path"
run "3D Stroke" text-mask "${times[@]}"
run "3D Stroke" camera --only "Camera"
run Shine text-mask "${times[@]}"
run Shine plain --adjust --only "Source"
run Starglow plain --adjust "${times[@]}"
run Starglow text-mask --only "Preset"
run Lux camera-lights --adjust "${times[@]}"
run Horizon camera "${times[@]}"
run Echospace layers-3d "${times[@]}"
run "Sound Keys" sound "${times[@]}"
run Geo layers-3d "${times[@]}"
run Geo text-mask --only "Text"
for name in Particular Form Mir Tao Lux; do presets "$name" camera; done
presets "3D Stroke" text-mask
presets Shine text-mask
presets Starglow plain
for name in Particular Form Mir Tao Horizon; do fast "$name" camera; done
fast "3D Stroke" text-mask
fast Shine text-mask
fast Starglow plain --adjust
fast Lux camera-lights --adjust
fast Echospace layers-3d
fast Geo layers-3d

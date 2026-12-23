#!/bin/zsh
# Both benchmark programs inside .app bundles, in turn; the first round is thrown away.
# chain-measure.sh <rounds>
cd /private/tmp/speed; set -e
for v in before after; do
  a=/private/tmp/speed/bench-$v.app
  [[ -d $a ]] || cp -cR /Applications/BAE.app $a
  cp chain-$v $a/Contents/MacOS/bae; codesign -f -s - $a >/dev/null 2>&1
done
while ! mkdir /private/tmp/bae-locks/perf.lock 2>/dev/null; do sleep 5; done
echo "5b24bb69 $(date)" > /private/tmp/bae-locks/perf.lock/owner
trap 'rm -rf /private/tmp/bae-locks/perf.lock' EXIT
for r in $(seq 0 $1); do for v in before after; do
  /private/tmp/speed/bench-$v.app/Contents/MacOS/bae > cm-$v-$r.txt 2>&1
done; done
for v in before after; do echo "== $v"; for r in $(seq 1 $1); do cat cm-$v-$r.txt; done | grep effects | sort | awk '{k=$1" "$3; b=$7; m=$5; if(!(k in B)||b<B[k])B[k]=b; S[k]=S[k]" "m} END{for(k in B)print k, "best", B[k], "medians" S[k]}' | sort; done

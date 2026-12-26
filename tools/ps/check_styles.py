"""Cross-check multiple live effects against the PSD lmfx list and native composite."""
import json
import sys
from pathlib import Path

import numpy as np
from psd_tools import PSDImage

from pixels import pixels

X = {"dropShadow":95, "frameFX":83, "solidFill":48}


def verify(folder, line):
    name, desc = line.split("\t")
    kind = name.split("-")[1]
    key = kind + "Multi"
    layers = folder / (name+".psd")
    lmfx = PSDImage.open(layers)[-1].tagged_blocks.get_data(b"lmfx")
    items = [r for r in lmfx[key.encode()] if r[b"enab"]]
    stored = [[int(r[b"Clr "][c]) for c in (b"Rd  ",b"Grn ",b"Bl  ")] for r in items]
    live = [r for r in json.loads(desc)["layerEffects"][key] if r["enabled"]]
    assert stored == [[int(r["color"][c]) for c in ("red","grain","blue")] for r in live]
    opacity = [float(r[b"Opct"]) for r in items]
    assert opacity == [r["opacity"]["_value"] for r in live]
    a = pixels(layers)
    assert np.array_equal(a, pixels(folder / (name+"-flat.psd")))
    xs = [81,87,92,96] if name.endswith("-bands") else [X[kind]]
    samples = [[x,48,a[:,48,x].tolist()] for x in xs]
    if opacity[0] == 100:
        assert samples[0][2] == stored[0]
    result = dict(key=key, stored=stored, opacity=opacity, samples=samples)
    if kind == "frameFX":
        result["widths"] = [float(r[b"Sz  "]) for r in items]
    return result


if __name__ == "__main__":
    folder = Path(sys.argv[1])
    states = (folder / "style-states.txt").read_text("utf-8-sig").splitlines()
    print(json.dumps([verify(folder, line) for line in states], indent=2))

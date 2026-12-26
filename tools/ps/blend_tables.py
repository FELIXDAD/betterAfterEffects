"""Compare flattened samples against both layer planes stored by Photoshop."""
import csv
import json
import sys
from pathlib import Path

import numpy as np
from psd_tools import PSDImage

from blend import FORMATS, ramps
from pixels import pixels, save

TESTS = ("full", "fill", "opacity")


def planes(psd, layer):
    # The files contain opaque, full-canvas layers with no masks.
    dt = {8:"u1", 16:">u2", 32:">f4"}[psd.depth]
    assert layer.bbox == (0, 0, psd.width, psd.height)
    out = []
    for info, channel in zip(layer._record.channel_info, layer._channels, strict=True):
        if info.id.value < 0:
            continue
        data = channel.get_data(layer.width, layer.height, psd.depth)
        out.append(np.frombuffer(data, dt).reshape(layer.height, layer.width))
    return np.stack(out)


def tuples(values):
    for y, x in np.ndindex(values[0].shape[1:]):
        result = [x, y]
        for array in values:
            px = array[:, y, x]
            if array.dtype.kind == "f":
                result.append("/".join(format(v, ".9g") for v in px))
            else:
                result.append("/".join(map(str, px)))
        yield result


def measure(folder, output, name):
    with (folder / f"{name}.txt").open(encoding="utf-8-sig") as f:
        log = list(csv.reader(f, delimiter="\t"))
    keys = list(dict.fromkeys(row[1] for row in log))
    assert len(keys) == 27
    blocked = [r[1:] for r in log if r[3] != "ok"]
    psd = PSDImage.open(folder / f"{name}-layers.psd")
    assert len(psd) == 2
    layers = [planes(psd, l) for l in psd]
    mode, depth = next((m,b) for m,b in FORMATS if m+str(b) == name)
    assert all(np.array_equal(l, ramps(mode, depth, k)) for k, l in enumerate(layers))
    samples = {}
    for test in TESTS:
        modes = [row[1] for row in log if row[2:4] == [test, "ok"]]
        values = {key:pixels(folder / f"{name}-{key}-{test}.psd") for key in modes}
        if test == "full":
            assert np.array_equal(values["NORMAL"], layers[1])
        samples[test] = values
        header = ["x", "y", "base", "top"] + modes
        save(output / f"blend-{name}-{test}.csv", header, tuples(layers + list(values.values())))
    results = {}
    for key in keys:
        tests = [test for test in TESTS if key in samples[test]]
        row = dict(tests=tests)
        if "fill" in tests and "opacity" in tests:
            a, b = samples["fill"][key], samples["opacity"][key]
            different = np.any(a != b, axis=0)
            row.update(changed=int(different.sum()), maxDelta=float(np.max(np.abs(a.astype(float)-b))))
            if different.any():
                y, x = [int(i) for i in np.argwhere(different)[0]]
                row.update(x=x, y=y, fill=a[:, y, x].tolist(), opacity=b[:, y, x].tolist())
            if key == "DISSOLVE":
                for test, a in (("fill",a),("opacity",b)):
                    matches = [np.all(a == l,axis=0) for l in layers]
                    row[test+"Only"] = [int(np.sum(v & ~matches[1-i])) for i,v in enumerate(matches)]
                    row[test+"Neither"] = int(np.sum(~matches[0] & ~matches[1]))
        results[key] = row
    return dict(format=name, blocked=blocked, results=results,
                pairs=sorted({(float(r[4]), float(r[5])) for r in log if r[3]=="ok"}))


if __name__ == "__main__":
    source, target = map(Path, sys.argv[1:])
    data = [measure(source, target, mode+str(depth)) for mode, depth in FORMATS]
    (source / "results.json").write_text(json.dumps(data, indent=2), encoding="utf8")

#!/usr/bin/env python3
"""Saves the animation presets of this folder with After Effects (macOS): build.jsx through tools/ae/ae_script, then the
XMP after each file's data is cut off (when, and with which program, it was made). `style.ffx`: the layer "stroke keyed"
of tests/aep/t27.aep.gz, whose styles only After Effects' menu can add; `paint.ffx`: the stroke of the comp "Late" of
t45.aep.gz, whose path had to be pasted."""
import gzip
import json
import pathlib
import subprocess
import tempfile

here = pathlib.Path(__file__).resolve().parent
ae_script = here.parents[3] / "tools/ae/ae_script"
FROM = """
app.open(new File(OUT + "/%s.aep"));
for (var i = 1; i <= app.project.numItems; i++) {
    var comp = app.project.item(i);
    if (comp instanceof CompItem && comp.name == "%s") {
        var layer = comp.layer("%s");
        layer.property("%s").property("%s").selected = true;
        layer.savePreset(new File(OUT + "/%s.ffx"));
    }
}
"""
STYLE = "t27", "Styles", "stroke keyed", "ADBE Layer Styles", "frameFX/enabled", "style"
PAINT = "t45", "Late", "l", "ADBE Effect Parade", "ADBE Paint", "paint"
with tempfile.TemporaryDirectory() as folder:
    out = pathlib.Path(folder)
    for project in STYLE[0], PAINT[0]:
        (out / f"{project}.aep").write_bytes(gzip.decompress((here.parent / f"aep/{project}.aep.gz").read_bytes()))
    for name, script in ("build", (here / "build.jsx").read_text()), ("style", FROM % STYLE), ("paint", FROM % PAINT):
        file = out / f"{name}.jsx"
        file.write_text(f"var OUT = {json.dumps(str(out))};\n{script}")
        subprocess.run([ae_script, file], check=True)
    for preset in out.glob("*.ffx"):
        data = preset.read_bytes()
        (here / preset.name).write_bytes(data[: 8 + int.from_bytes(data[4:8], "big")])

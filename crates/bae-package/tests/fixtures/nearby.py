"""Generate public-domain test media and an AE project-building script in an empty folder."""
import binascii
import json
import struct
import sys
import zlib
from pathlib import Path


def png(path, color):
    def chunk(tag, data):
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", binascii.crc32(tag + data))

    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", 16, 16, 8, 2, 0, 0, 0))
                     + chunk(b"IDAT", zlib.compress((b"\0" + bytes(color) * 16) * 16)) + chunk(b"IEND", b""))


if len(sys.argv) not in (2, 3) or sys.argv[2:] not in ([], ["move"]):
    sys.exit("Usage: python3 nearby.py EMPTY_FOLDER [move]")
root = Path(sys.argv[1]).resolve()
original = root / "old"
marker = root / ".bae-nearby-fixture"
if sys.argv[2:] == ["move"]:
    if not marker.is_file() or not (root / "project/nearby.aep").is_file():
        sys.exit("Generate the fixture here and save its AEP before moving the test media.")
    original.rename(root / "relocated")
    (root / "relocated/missing.png").unlink()
    (root / "relocated/乙/duplicate.png").unlink()
    (root / "relocated/near").rename(root / "project/near")
    sys.exit()

root.mkdir(parents=True, exist_ok=True)
if any(root.iterdir()):
    sys.exit("Choose an empty fixture folder.")
names = ["anchor.png", "sibling.png", "子/child.png", "甲/duplicate.png", "乙/duplicate.png",
         "near/project.png", "frames/shot_1001.png", "missing.png"]
for i, name in enumerate(names + ["frames/shot_1002.png", "frames/shot_1003.png"]):
    png(original / name, (120, 10 * i, 90))
png(root / "online.png", (80, 70, 50))
(root / "project").mkdir()
paths = [str(original / name) for name in names] + [str(root / "online.png")]
(root / "create.jsx").write_text("""
(function () {
    if (app.project && (app.project.numItems || app.project.dirty))
        throw Error("Create the fixture in an empty project.");
    var comp = app.project.items.addComp("Relink", 64, 64, 1, 1, 24);
    var paths = %s;
    for (var i = 0; i < paths.length; i++) {
        var opt = new ImportOptions(File(paths[i]));
        opt.sequence = i === 6;
        var item = app.project.importFile(opt);
        if (opt.sequence) item.mainSource.conformFrameRate = 12;
        comp.layers.add(item);
    }
    comp.openInViewer();
    app.project.save(File(%s));
}());
""" % (json.dumps(paths), json.dumps(str(root / "project/nearby.aep"))), encoding="utf-8")
marker.touch()

#!/usr/bin/env python3
"""Packs the folder that goes to the computer with Premiere (README.md).

  pack.py OUT --footage DIR --project FILE.prproj

--footage  what footage.sh made
--project  what `cargo run -p bae-interop-edit --example premiere_sample` wrote
"""
import argparse, gzip, os, re, shutil, sys, zipfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
CHECK = HERE.parent / "check"


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("out", type=Path)
    p.add_argument("--footage", type=Path, required=True)
    p.add_argument("--project", type=Path, required=True)
    a = p.parse_args()
    if a.out.exists():
        sys.exit(f"{a.out} is there already")
    files = a.out / "files"
    shutil.copytree(a.footage, files / "media")
    text = gzip.decompress(a.project.read_bytes()).decode("utf-8")
    text = re.sub(re.escape(str(a.footage.absolute())) + r"/([^<]*)", lambda m: "@ROOT@\\files\\media\\" + m[1], text)
    if left := re.findall(r"(?:/private/tmp|/tmp|/Users)/[^<\"]*", text):
        sys.exit(f"still names {sorted(set(left))[:3]}")
    (files / "sample.prproj.template").write_bytes(text.encode("utf-8"))
    text = (a.project.parent / "hold.xml").read_text(encoding="utf-8")
    text = re.sub(r"file://localhost/[^<]*/([^/<]*)", r"file://localhost/@ROOTURL@/files/media/\1", text)
    (files / "hold.xml.template").write_text(text, encoding="utf-8")
    shutil.copy(HERE / "sample.jsx", a.out / "check.jsx")
    shutil.copy(HERE.parent / "host.jsx", a.out)
    for f in ("menus.ps1", "keys.ps1", "after.ps1", "README.md"):
        shutil.copy(HERE / f, a.out)
    for f in ("run.ps1", "run.cmd"):
        shutil.copy(CHECK / f, a.out)
    shutil.copytree(CHECK / "extension", a.out / "extension")
    with zipfile.ZipFile(str(a.out) + ".zip", "w", zipfile.ZIP_DEFLATED) as z:
        for f in sorted(a.out.rglob("*")):
            if f.is_file():
                z.write(f, Path(a.out.name) / f.relative_to(a.out))
    print(f"{a.out}.zip: {os.path.getsize(str(a.out) + '.zip') / 1e6:.1f} MB")


main()

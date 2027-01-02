"""Stage the same Windows runtime the host validates before launching."""
import argparse
import hashlib
from pathlib import Path
import shutil
import zipfile


def package(runtime, licenses, out):
    here = Path(__file__).resolve().parent
    required = here.parents[1] / "crates/bae-render/src/cycles/windows-runtime.txt"
    files = {}
    for name in required.read_text(encoding="utf8").splitlines():
        files[name] = (here if name.endswith(".py") else runtime) / name
    for name in ("Cycles.txt", "Cycles-notices.txt", "Dependencies.md", "Embree-LICENSE.txt"):
        files["license/" + name] = licenses / name
    for path in licenses.iterdir():
        if path.suffix.lower() in {".txt", ".md"}:
            files["license/" + path.name] = path
    missing = [k for k, p in files.items() if not p.is_file() or not p.stat().st_size]
    if missing:
        raise ValueError(f"Incomplete runtime: {', '.join(missing)}")
    root = out / "components/rimcycles"
    out.mkdir(parents=True, exist_ok=False)
    with zipfile.ZipFile(out / "rimcycles.zip", "x", zipfile.ZIP_DEFLATED) as archive, (
        out / "SHA256.txt"
    ).open("x", encoding="utf8") as checksums:
        for name, src in sorted(files.items()):
            target = root / name
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(src, target)
            relative = target.relative_to(out).as_posix()
            archive.write(target, relative)
            digest = hashlib.sha256(target.read_bytes()).hexdigest()
            print(f"{digest}  {relative}", file=checksums)
    with zipfile.ZipFile(out / "rimcycles.zip") as archive:
        damaged = archive.testzip()
        if damaged:
            raise ValueError(f"CRC mismatch: {damaged}")
        print("Installed bytes", sum(f.file_size for f in archive.infolist()))
    print("Download bytes", (out / "rimcycles.zip").stat().st_size)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("runtime", type=Path)
    parser.add_argument("licenses", type=Path)
    parser.add_argument("out", type=Path)
    package(**vars(parser.parse_args()))

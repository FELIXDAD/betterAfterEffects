#!/usr/bin/env python3
"""Packages `bae-cli` and measures it next to the full version, both as released.

    package.py <folder of the release programs> <output folder> [--full <unpacked full package>] [--full-archive <file>]

Writes `BAE-cli/` (what a user unpacks), `BAE-cli.zip` and `sizes.md`."""
import argparse, os, shutil, subprocess, sys, tempfile, zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
NOTICES = {"tools/media/FFmpeg.txt": "FFmpeg.txt", "assets/licenses/ufbx.txt": "ufbx.txt"}
EXE = ".exe" if os.name == "nt" else ""


def zipped(folder, to):
    with zipfile.ZipFile(to, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
        for file in sorted(p for p in folder.rglob("*") if p.is_file() and not p.is_symlink()):
            z.write(file, file.relative_to(folder).as_posix())
    return to.stat().st_size


def total(folder):
    return sum(p.stat().st_size for p in folder.rglob("*") if p.is_file() and not p.is_symlink())


def main():
    a = argparse.ArgumentParser()
    a.add_argument("programs", type=Path)
    a.add_argument("out", type=Path)
    a.add_argument("--full", type=Path)
    a.add_argument("--full-archive", type=Path)
    a = a.parse_args()
    stage = a.out / "BAE-cli"
    shutil.rmtree(stage, ignore_errors=True)
    stage.mkdir(parents=True)
    for name in ("bae-cli", "bae-aex-runner"):
        shutil.copy2(a.programs / (name + EXE), stage)
    for name in ("LICENSE", "README.md"):
        shutil.copy2(ROOT / name, stage)
    for source, name in NOTICES.items():
        (stage / "ThirdPartyNotices").mkdir(exist_ok=True)
        shutil.copy2(ROOT / source, stage / "ThirdPartyNotices" / name)
    if os.name == "nt":
        with tempfile.TemporaryDirectory() as baked:
            subprocess.run([a.programs / "bae-cli.exe", "--bake-fxc", baked], check=True)
            shaders = stage / "shaders/fxc/v1"
            shaders.mkdir(parents=True)
            for file in (Path(baked) / "v1").glob("*.dxbc"):
                shutil.copy2(file, shaders)
    rows = {"program": (a.programs / ("bae" + EXE), stage / ("bae-cli" + EXE)),
            "plug-in helper": (a.programs / ("bae-aex-runner" + EXE), stage / ("bae-aex-runner" + EXE))}
    table = [(k, f.stat().st_size, c.stat().st_size) for k, (f, c) in rows.items()]
    ours = zipped(stage, a.out / "BAE-cli.zip")
    if a.full:
        if os.name == "nt":
            count = lambda d: (sum(1 for _ in d.glob("*.dxbc")), sum(p.stat().st_size for p in d.glob("*.dxbc")))
            (n, full), (m, cli) = count(a.full / "shaders/fxc/v1"), count(stage / "shaders/fxc/v1")
            table.append((f"compiled shaders ({n} / {m})", full, cli))
        table.append(("whole folder", total(a.full), total(stage)))
        table.append(("zip, packed the same way", zipped(a.full, a.out / "full.zip"), ours))
        (a.out / "full.zip").unlink()
    if a.full_archive:
        table.append((f"download as released ({a.full_archive.suffix[1:]} / zip)", a.full_archive.stat().st_size, ours))
    with open(a.out / "sizes.md", "w") as f:
        print("| | full | bae-cli | % |\n|---|---:|---:|---:|", file=f)
        for name, full, cli in table:
            print(f"| {name} | {full:,} | {cli:,} | {100 * cli / full:.1f} |", file=f)
    print((a.out / "sizes.md").read_text())


if __name__ == "__main__":
    sys.exit(main())

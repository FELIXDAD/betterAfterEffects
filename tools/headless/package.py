#!/usr/bin/env python3
"""Packages `bae-cli` and measures it next to the full version, both as released.

    package.py <folder of the release programs> <output folder> [--full <unpacked full package>] [--full-archive <file>]

Writes `BAE-CLI/` (what a user unpacks), `BAE-CLI-<version>-<system>.zip` and `sizes.md`."""
import argparse, os, platform, re, shutil, subprocess, sys, tempfile, zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
NOTICES = {"tools/media/FFmpeg.txt": "FFmpeg.txt", "assets/licenses/ufbx.txt": "ufbx.txt"}
EXE = ".exe" if os.name == "nt" else ""


def name():
    version = re.search(r'\[workspace\.package\][^\[]*?\nversion = "([^"]+)"', (ROOT / "Cargo.toml").read_text("utf-8")).group(1)
    return f"BAE-CLI-{version}-" + ("windows-x64" if os.name == "nt" else "macos-" + platform.machine())


def zipped(folder, to, inside=""):
    with zipfile.ZipFile(to, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
        for file in sorted(p for p in folder.rglob("*") if p.is_file() and not p.is_symlink()):
            z.write(file, inside + file.relative_to(folder).as_posix())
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
    stage = a.out / "BAE-CLI"
    shutil.rmtree(stage, ignore_errors=True)
    stage.mkdir(parents=True)
    for program in ("bae-cli", "bae-aex-runner"):
        shutil.copy2(a.programs / (program + EXE), stage)
    shutil.copy2(ROOT / "LICENSE", stage)
    shutil.copy2(ROOT / "docs/headless/README.md", stage)
    for source, notice in NOTICES.items():
        (stage / "ThirdPartyNotices").mkdir(exist_ok=True)
        shutil.copy2(ROOT / source, stage / "ThirdPartyNotices" / notice)
    if os.name == "nt":
        with tempfile.TemporaryDirectory() as baked:
            subprocess.run([a.programs / "bae-cli.exe", "--bake-fxc", baked], check=True)
            shaders = stage / "shaders/fxc/v1"
            shaders.mkdir(parents=True)
            for file in (Path(baked) / "v1").glob("*.dxbc"):
                shutil.copy2(file, shaders)
    names = {"program": ("bae", "bae-cli"), "plug-in helper": ("bae-aex-runner", "bae-aex-runner")}
    size = lambda f: f.stat().st_size if f.exists() else None
    table = [(what, size(a.programs / (full + EXE)) if a.full else None, size(stage / (cli + EXE))) for what, (full, cli) in names.items()]
    # (In a folder of its own, so that unpacking does not strew files.)
    ours = zipped(stage, a.out / f"{name()}.zip", "BAE-CLI/")
    if os.name == "nt":
        count = lambda d: (sum(1 for _ in d.glob("*.dxbc")), sum(p.stat().st_size for p in d.glob("*.dxbc")))
        (n, full), (m, cli) = count(a.full / "shaders/fxc/v1") if a.full else (0, None), count(stage / "shaders/fxc/v1")
        table.append((f"compiled shaders ({n} / {m})", full, cli))
    table.append(("whole folder", total(a.full) if a.full else None, total(stage)))
    if a.full:
        table.append(("zip, packed the same way", zipped(a.full, a.out / "full.zip"), ours))
        (a.out / "full.zip").unlink()
    else:
        table.append(("zip", None, ours))
    if a.full_archive:
        table.append((f"download as released ({a.full_archive.suffix[1:]} / zip)", a.full_archive.stat().st_size, ours))
    with open(a.out / "sizes.md", "w") as f:
        print("| | full | bae-cli | % |\n|---|---:|---:|---:|", file=f)
        for what, full, cli in table:
            print(f"| {what} | {full:,} | {cli:,} | {100 * cli / full:.1f} |" if full else f"| {what} | | {cli:,} | |", file=f)
    print((a.out / "sizes.md").read_text())


if __name__ == "__main__":
    sys.exit(main())

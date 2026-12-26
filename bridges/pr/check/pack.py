#!/usr/bin/env python3
"""Packs the folder that goes to the computer with Premiere (README.md).

  pack.py OUT --footage DIR --base DIR --comp DIR [--ae FILE.prproj]

--footage  what tests/data/make_ae_projects.jsx says how to make
--base     what `cargo run -p bae-interop-edit --example premiere_check` wrote
--comp     where BAE exported Main.prproj, Main.xml and Main.otio to, with their folders
--ae       a project After Effects exported, with /footage for the footage's folder
--premiere-xml  one that Premiere itself exported in an earlier run

The files in it say @ROOT@ where a path of this computer was; run.ps1 puts its own there.
"""
import argparse, gzip, os, re, shutil, subprocess, sys, uuid, zipfile
from pathlib import Path
from urllib.parse import quote

HERE = Path(__file__).resolve().parent


def template(text, kind, places):
    """`places`: folders of this computer, and where they are in the package."""
    if kind == "prproj":
        for place, there in places:
            def windows(m):
                return "@ROOT@\\" + there.replace("/", "\\") + m[1].replace("/", "\\")
            text = re.sub(re.escape(place) + r"((?:/[^<]*)?)(?=<)", windows, text)
        return text
    for place, there in places:
        for form in {quote(place), quote(place, safe="/~"), place}:
            text = text.replace("file://localhost" + form, "file://localhost/@ROOTURL@/" + quote(there))
            text = text.replace("file://" + form, "file:///@ROOTURL@/" + quote(there))
    return text


def older(text):
    """The project with the version numbers Premiere 25.6 writes; what is in it is the same."""
    versions = {"Project": 43, "VideoSettings": 9, "AudioSettings": 7, "ClipLoggingInfo": 9, "AudioComponentChain": 3, "Sequence": 11,
                "AudioStream": 7, "VideoStream": 21, "AudioClipTrack": 6, "AudioTrackInlet": 3, "AudioComponentParam": 9,
                "VideoComponentParam": 9, "PointComponentParam": 3}
    text = re.sub(r'<(\w+) (Object(?:ID|UID)="[^"]*" ClassID="[^"]*") Version="(\d+)"',
                  lambda m: f'<{m[1]} {m[2]} Version="{versions.get(m[1], m[3])}"', text)
    for name, was, now in (("Track", 4, 3), ("AudioTrack", 12, 11), ("TrackItem", 4, 3), ("Component", 7, 6)):
        text = text.replace(f'<{name} Version="{was}">', f'<{name} Version="{now}">')
    return text


def variants(text):
    """An XML with one thing less each, to find what Premiere does not take."""
    def without(t, *names):
        for n in names:
            t = re.sub(rf"[ \t]*<{n}(?: [^>]*)?(?:/>|>.*?</{n}>)\n?", "", t, flags=re.S)
        return t

    def flat(t):
        # (The clips that show a sequence, with all that is in it.)
        out, at = [], 0
        while True:
            start = t.find("<clipitem", at)
            if start < 0:
                return "".join(out) + t[at:]
            depth, i = 0, start
            while True:
                m = re.compile(r"<(/?)clipitem[ >]").search(t, i)
                depth += -1 if m[1] else 1
                i = m.end()
                if depth == 0:
                    break
            clip = t[start:i]
            out.append(t[at:start] + ("" if "<sequence id" in clip else clip))
            at = i

    def named(t):
        n = 0

        def master(m):
            nonlocal n
            n += 1
            return f"{m[0]}<masterclipid>masterclip-{n}</masterclipid>"

        t = re.sub(r"<clipitem [^>]*>", master, t)
        return re.sub(r'(<sequence id="[^"]*">)', lambda m: f"{m[1]}<uuid>{uuid.uuid4()}</uuid>", t)

    return {"flat": flat(text), "unmarked": without(text, "marker"), "unlinked": without(text, "link"),
            "bare": without(text, "compositemode", "stillframe", "pproTicksIn", "pproTicksOut", "alphatype"), "named": named(text)}


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("out", type=Path)
    for name in ("footage", "base", "comp"):
        p.add_argument("--" + name, type=Path, required=True)
    p.add_argument("--ae", type=Path)
    p.add_argument("--premiere-xml", type=Path)
    a = p.parse_args()
    out = a.out
    if out.exists():
        sys.exit(f"{out} is there already")
    files = out / "files"
    (files / "live").mkdir(parents=True)
    media = files / "media"
    media.mkdir()
    for f in ("clip_a.mov", "clip_b.mov", "clip_ntsc.mov", "still.png", "tone.wav"):
        shutil.copy(a.footage / f, media / f)
    # (A save panel says /tmp for /private/tmp.)
    def names(folder):
        full = str(folder.resolve())
        return dict.fromkeys([full, str(folder.absolute()), full.removeprefix("/private")])
    places = [(f, "files/media") for f in names(a.footage)]
    comp = a.comp.resolve()
    for d in comp.glob("Main.* Media"):
        short = "files/" + d.name.replace("Main.", "main-").replace(" ", "-")
        shutil.copytree(d, out / short)
        places[:0] = [(f, short) for f in names(d)]
    sources = [a.base / f"base.{e}" for e in ("prproj", "xml")] + [comp / f"Main.{e}" for e in ("prproj", "xml", "otio")]
    if a.ae:
        sources.append(a.ae)
        places.append(("/footage", "files/media"))
    for f in sources:
        kind = f.suffix[1:]
        data = f.read_bytes()
        text = (gzip.decompress(data) if data[:2] == b"\x1f\x8b" else data).decode("utf-8")
        name = "ae.prproj" if f == a.ae else f.name
        text = template(text, kind, places)
        left = re.findall(r"(?:/private/tmp|/tmp|/Users|/footage)/[^<\"]*", text)
        if left:
            sys.exit(f"{f}: still names {sorted(set(left))[:3]}")
        (files / (name + ".template")).write_bytes(text.encode("utf-8"))
        if f.name == "Main.xml":
            for name, other in variants(text).items():
                (files / f"Main-{name}.xml.template").write_bytes(other.encode("utf-8"))
        if f.name == "base.prproj":
            (files / "base25.prproj.template").write_bytes(older(text).encode("utf-8"))
    if a.premiere_xml:
        text = a.premiere_xml.read_text(encoding="utf-8-sig")
        text = re.sub(r"file://localhost/[^<]*?/files/", "file://localhost/@ROOTURL@/files/", text)
        (files / "premiere.xml.template").write_bytes(text.encode("utf-8"))
    # The panel's: something with transparency, and the same in another color.
    for name, color in (("a", "red"), ("b", "lime")):
        subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i", f"color={color}:s=640x360:r=25:d=4,format=yuva444p10le,colorchannelmixer=aa=0.8",
                        "-c:v", "prores_ks", "-profile:v", "4444", "-pix_fmt", "yuva444p10le", str(files / "live" / f"{name}.mov")], check=True)
    shutil.copy(files / "live" / "a.mov", files / "live" / "a.mov.keep")
    shutil.copy(HERE.parent / "panel" / "host.jsx", out)
    for f in ("check.jsx", "ae.jsx", "run.ps1", "run.cmd", "README.md"):
        shutil.copy(HERE / f, out)
    shutil.copytree(HERE / "extension", out / "extension")
    with zipfile.ZipFile(str(out) + ".zip", "w", zipfile.ZIP_DEFLATED) as z:
        for f in sorted(out.rglob("*")):
            if f.is_file():
                z.write(f, Path(out.name) / f.relative_to(out))
    print(f"{out}.zip: {os.path.getsize(str(out) + '.zip') / 1e6:.0f} MB")


main()

#!/usr/bin/env python3
"""How long BAE and After Effects take for the same scenes.

    run.py --bae 0.2.2=/path/to/bae --bae 0.2.3=/path/to/bae          # After Effects' numbers are those of ae.json
    run.py --bae 0.2.3=/path/to/bae --with-ae                         # measures After Effects too, and writes ae.json
    run.py --bae 0.2.3=/path/to/bae --only video-4k --rounds 1 --no-preview

Final rendering: aerender and `bae render` render the same project (scenes.aep and scenes.bae, which are one) to
uncompressed 8-bit TIFF files with alpha, one after the other in turns, every frame. Counted is the time from the start
of the program until the last file is written, and by itself what a single frame takes: starting, opening and one frame.
Preview: BAE's app plays each scene once from an empty cache; counted is the time from the first frame to the last one.
What is written, how it is read and what it does not say: README.md.
"""
import argparse
import datetime
import json
import os
import pathlib
import platform
import random
import re
import shutil
import signal
import statistics
import struct
import subprocess
import sys
import threading
import time

HERE = pathlib.Path(__file__).resolve().parent
# In scenes.aep: After Effects finds the footage there.
WORK = pathlib.Path("/private/tmp/bae-compare" if sys.platform == "darwin" else "C:/bae-compare")
SCENES = {  # name: (what it is, width, height, frames)
    "video-4k": ("4K ProRes 422 with Levels, Brightness & Contrast, Hue/Saturation", 3840, 2160, 60),
    "blur-shadow-4k": ("4K picture with an animated Gaussian Blur and a Drop Shadow", 3840, 2160, 48),
    "shapes-text": ("50 shape layers and 10 texts", 1920, 1080, 240),
    "blend-100": ("100 picture layers with blending modes", 1920, 1080, 90),
    "matte-blur": ("4 movies with blurred track mattes", 1920, 1080, 240),
    "nested": ("pre-comps four deep", 1920, 1080, 240),
    "scene-3d": ("24 3D layers, a moving camera, two lights", 1920, 1080, 150),
    "s-glow": ("Sapphire S_Glow, the same plug-in in both", 1920, 1080, 120),
}
FPS = 30
# What After Effects took, measured once.
AE_RESULT = HERE / "ae.json"
AE = "/Applications/Adobe After Effects 2026"
# What After Effects calls "TIFF Sequence with Alpha", by the language of its settings.
# (The Chinese name ends with a space.)
TIFF_TEMPLATES = ["TIFF Sequence with Alpha", "带有 Alpha 的 TIFF 序列 "]
BEST_TEMPLATES = ["Best Settings", "最佳设置"]


# Seconds a program may take for a frame.
PATIENCE = 120


def sh(*args):
    return subprocess.run([str(a) for a in args], capture_output=True, text=True).stdout.strip()


class Bae:
    def __init__(self, name, program):
        self.name, self.program = name, pathlib.Path(program).resolve()
        self.home = WORK / f"home-{name}"

    def env(self):
        # Settings and caches of its own: what somebody set in theirs is no matter here.
        return dict(os.environ, BAE_HOME=str(self.home))

    def version(self):
        return sh(self.program, "--version")

    def script(self, source, project=None):
        """Runs ExtendScript `source` in `project`, a new one, or in the app that is open."""
        mode = ["--attach"] if project is None else ["--permission", "any-layer", "--create", str(project)]
        p = subprocess.Popen([str(self.program), "mcp", *mode], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                             stderr=subprocess.DEVNULL, text=True, env=self.env())

        def ask(i, method, params):
            p.stdin.write(json.dumps({"jsonrpc": "2.0", "id": i, "method": method, "params": params}) + "\n")
            p.stdin.flush()
            for line in p.stdout:
                answer = json.loads(line)
                if answer.get("id") == i:
                    return answer.get("result", answer.get("error"))
            raise SystemExit(f"{self.name}: no answer to {method}")

        ask(1, "initialize", {"protocolVersion": "2025-03-26", "capabilities": {},
                              "clientInfo": {"name": "ae-compare", "version": "1"}})
        p.stdin.write('{"jsonrpc":"2.0","method":"notifications/initialized","params":{}}\n')
        text = ask(2, "tools/call", {"name": "script_run", "arguments": {"source": source}})["content"][0]["text"]
        p.stdin.close()
        p.wait(120)
        answer = json.loads(text)
        if not answer.get("ok") or answer.get("output", {}).get("error"):
            raise SystemExit(f"{self.name}: the script failed: {text[:600]}")
        return answer["output"]["result"]

    def render(self, project, comp, frames, out, *more):
        return [str(self.program), "render", str(project), "--comp", comp, "--frames", frames, "-o", str(out), *more]


def prepare(bae):
    """The movie, the still and the scenes, once."""
    movie, still, scenes = WORK / "footage.mov", WORK / "still.png", WORK / "scenes.bae"
    if not (movie.exists() and still.exists()):
        project = WORK / "footage.bae"
        project.unlink(missing_ok=True)
        bae.script((HERE / "footage.js").read_text(), project)
        for command in (bae.render(project, "footage", "all", movie, "-f", "prores422"),
                        [str(bae.program), "render", str(project), "--comp", "footage", "--frame", "40", "-o", str(still)]):
            done = subprocess.run(command, env=bae.env(), capture_output=True, text=True)
            if done.returncode:
                raise SystemExit(done.stderr)
    if not scenes.exists():
        source = f"var FOLDER = {json.dumps(str(WORK))};\n" + (HERE / "scenes.js").read_text()
        bae.script(source, scenes)
    aep = WORK / "scenes.aep"
    if (HERE / "scenes.aep.zip").exists() and not aep.exists():
        shutil.unpack_archive(HERE / "scenes.aep.zip", WORK)


class Gpu:
    """The GPU time the processes in `names` use, as macOS counts it for each program (none elsewhere)."""

    def __init__(self, *names):
        self.names, self.most, self.stop = names, {}, threading.Event()
        self.thread = threading.Thread(target=self.watch, daemon=True)

    def __enter__(self):
        if sys.platform == "darwin":
            self.thread.start()
        return self

    def __exit__(self, *_):
        self.stop.set()
        if self.thread.is_alive():
            self.thread.join()

    def watch(self):
        while not self.stop.wait(0.5):
            used = None
            for line in sh("/usr/sbin/ioreg", "-r", "-c", "AGXDeviceUserClient", "-l").splitlines():
                if "AppUsage" in line:
                    used = sum(int(n) for n in re.findall(r'"accumulatedGPUTime"=(\d+)', line))
                elif "IOUserClientCreator" in line and used is not None:
                    pid, name = re.search(r'"pid (\d+), ([^"]*)"', line).groups()
                    if any(name.startswith(n) for n in self.names):
                        self.most[pid] = max(self.most.get(pid, 0), used)
                    used = None

    def seconds(self):
        return round(sum(self.most.values()) / 1e9, 2) if sys.platform == "darwin" else None


# `nearly` in scenes.js: the values of effects and the opacities (After Effects writes those as parts of 1).
NEARLY, EFFECTS, OPACITIES = 0.0123456789, [1, 1.15, 2, 8, 20, 32, 44, 60, 80], [40, 50, 60, 70, 80, 90, 100]


def fresh_aep():
    """scenes.aep with all layers and effects changed by less than anyone sees: After Effects draws it anew, and does not
    take the frames it kept on the disk (aerender does, whatever the render settings say)."""
    data = (WORK / "scenes.aep").read_bytes()
    for form, part, values in ((">d", 1, EFFECTS[:1] + EFFECTS[2:]), (">f", 1, [1.15]), (">d", 100, OPACITIES)):
        for value in values:
            old = struct.pack(form, (value - NEARLY) / part)
            if old not in data:
                raise SystemExit(f"scenes.aep has no {value - NEARLY}: it is not of this scenes.js")
            data = data.replace(old, struct.pack(form, (value - random.uniform(0.002, 0.02)) / part))
    (WORK / "fresh.aep").write_bytes(data)


class MemoryDisk:
    """Both write their files here: how fast the disk of this machine is, and how full, is no matter then. (macOS;
    elsewhere they go into the work folder.) APFS: HFS+ knows when a file was written to the second only. It has room for
    all frames of a scene, 2 GB: those that are deleted make none before a second or two."""

    def __init__(self, megabytes=2304):
        self.at, self.device, self.megabytes = WORK, None, megabytes

    def __enter__(self):
        if sys.platform == "darwin":
            self.device = sh("/usr/bin/hdiutil", "attach", "-nomount", f"ram://{self.megabytes * 2048}")
            if not self.device.startswith("/dev/disk"):
                raise SystemExit("no memory disk")
            said = sh("/usr/sbin/diskutil", "erasevolume", "APFS", "bae-compare-ram", self.device)
            self.at = pathlib.Path(re.search(r"/Volumes/[^\n]*bae-compare-ram[^\n ]*", said + "\n" + sh("/sbin/mount")).group())
        return self

    def __exit__(self, *_):
        if self.device:
            sh("/usr/bin/hdiutil", "detach", self.device, "-force")


def swapped_out():
    """How many MB the system has moved out of memory since it started."""
    if sys.platform != "darwin":
        return 0
    pages = re.search(r"Swapouts:\s+(\d+)", sh("/usr/bin/vm_stat"))
    return int(pages.group(1)) * os.sysconf("SC_PAGE_SIZE") >> 20


def started_by(pid):
    """The processes that `pid` started, and those they did."""
    found = [int(p) for p in sh("/usr/bin/pgrep", "-P", str(pid)).split()]
    return found + [p for child in found for p in started_by(child)]


def timed(command, out, first, frames, size, env=None):
    """Seconds from the start of `command` until the last of its `frames` files, from `first` on, is written into `out`, and
    the last file.
    (Not to its end: aerender looks only once a second whether After Effects is done.) Files that are complete, `size`
    bytes of pixels, go at once but for the last few, so that `out` need not hold all of them. The command is ended when no
    frame came for PATIENCE."""
    shutil.rmtree(out, ignore_errors=True)
    out.mkdir(parents=True)
    wanted = min(frames * size * 1.02, shutil.disk_usage(out).total * 0.93)
    for _ in range(60):
        if shutil.disk_usage(out).free >= wanted:
            break
        os.sync()
        time.sleep(0.25)
    names = {f"f_{n:04d}.tif" for n in range(first, first + frames)}
    done, last, own = set(), None, set()

    def look(all_of_them=False):
        nonlocal last
        now, there = time.time(), []
        for f in out.iterdir():
            try:
                about = f.stat()
            except FileNotFoundError:
                continue
            if f.name in names and about.st_size >= size and (all_of_them or now - about.st_mtime > 0.3):
                there.append((about.st_mtime, f))
        for written, f in there:
            done.add(f.name)
            last = max(last or (0, None), (written, f))
        for _, f in sorted(there)[:-4]:
            f.unlink()

    with open(WORK / "said.txt", "w+") as said:
        began = time.time()
        program = subprocess.Popen(command, env=env, stdout=said, stderr=said)
        count, since = 0, began
        while program.poll() is None:
            time.sleep(0.05)
            look()
            if len(done) > count:
                count, since = len(done), time.time()
            waited = time.time() - since
            # What it started, before it is too late to ask; rarely, as looking takes time, too.
            if waited > 5 and int(waited * 20) % 100 == 0:
                own.update(started_by(program.pid))
            if waited > PATIENCE:
                for pid in [program.pid, *own, *started_by(program.pid)]:
                    try:
                        os.kill(pid, signal.SIGKILL)
                    except ProcessLookupError:
                        pass
                program.wait()
                raise SystemExit(f"{' '.join(command)}\nno frame for {PATIENCE} s, ended")
        look(True)
        said.seek(0)
        words = said.read()
    # (`bae render` ends with 2 when footage was missing or an effect left out.)
    if len(done) != frames or program.returncode:
        raise SystemExit(f"{' '.join(command)}\n{len(done)} of {frames} files, exit code {program.returncode}\n{words[-2000:]}")
    return last[0] - began, last[1]


def pixels(comp):
    """The bytes of a frame of `comp`, uncompressed."""
    _, width, height, _ = SCENES[comp]
    return width * height * 4


class AfterEffects:
    name = "ae"

    def __init__(self, folder):
        self.program, self.templates, self.failed = pathlib.Path(folder) / "aerender", None, 0

    def version(self):
        return sh(self.program, "-help").splitlines()[0].replace("aerender version ", "")

    def command(self, comp, first, last, out, templates):
        # Several frames at once, as After Effects does by itself.
        return [str(self.program), "-project", str(WORK / "fresh.aep"), "-comp", comp, "-RStemplate", templates[0],
                "-OMtemplate", templates[1], "-output", str(out / "f_[####].tif"), "-s", str(first), "-e", str(last),
                "-mfr", "ON", "100", "-close", "DO_NOT_SAVE_CHANGES"]

    def render(self, comp, first, last, out):
        frames, problems = last - first + 1, []
        # Now and then aerender ends without a word and without a frame: it gets a second try, which is written down.
        for templates in [self.templates] * 2 if self.templates else zip(BEST_TEMPLATES, TIFF_TEMPLATES):
            fresh_aep()
            try:
                result = timed(self.command(comp, first, last, out, templates), out, first, frames, pixels(comp))
                self.templates = templates
                return result
            except SystemExit as e:
                problems.append(str(e))
                self.failed += self.templates is not None
        raise SystemExit("\n".join(problems))


class BaeExport:
    def __init__(self, bae):
        self.bae, self.name = bae, "bae " + bae.name

    def render(self, comp, first, last, out):
        command = self.bae.render(WORK / "scenes.bae", comp, f"{first}-{last}", out / "f_####.tif", "--depth", "8",
                                  "--alpha", "premultiplied")
        return timed(command, out, first, last - first + 1, pixels(comp), self.bae.env())


def difference(a, b):
    """The mean and the largest difference of two pictures, premultiplied, of 255."""
    import numpy
    from PIL import Image

    def read(path):
        pixels = numpy.asarray(Image.open(path).convert("RGBA")).astype(float)
        return numpy.dstack([pixels[..., :3] * pixels[..., 3:] / 255, pixels[..., 3]])

    off = abs(read(a) - read(b))
    return round(float(off.mean()), 3), round(float(off.max()), 1)


def check(programs, scenes, disk):
    """One frame of each scene from After Effects next to the one of each BAE. After Effects' stay in the work folder."""
    found = {}
    for scene in scenes:
        middle, kept, off = SCENES[scene][3] // 2, WORK / "ae-frames" / f"{scene}.tif", {}
        for program in programs:
            frame = program.render(scene, middle, middle, disk / "check")[1]
            if isinstance(program, AfterEffects):
                kept.parent.mkdir(exist_ok=True)
                shutil.copy(frame, kept)
            elif kept.exists():
                off[program.name] = dict(zip(("mean", "most"), difference(kept, frame)))
        shutil.rmtree(disk / "check")
        if off:
            found[scene] = off
            print(scene, "differs from After Effects (of 255):", off, flush=True)
    return found


def export(programs, scenes, rounds, disk, kept):
    """`kept`: the scenes done are written there, and taken from there when the script ended before the last one."""
    results = {scene: {p.name: {"total_s": [], "one_frame_s": []} for p in programs} for scene in scenes}
    before = json.loads(kept.read_text()) if kept.exists() else {}
    for scene in scenes:
        if set(before.get(scene, ())) == set(results[scene]):
            results[scene] = before[scene]
            print(scene, "is there from before", flush=True)
            continue
        frames = SCENES[scene][3]
        for turn in range(rounds):
            # Nobody is always first.
            for program in programs[turn % len(programs):] + programs[: turn % len(programs)]:
                times = results[scene][program.name]
                swapped = swapped_out()
                with Gpu("aerendercore", "After Effects", "bae") as gpu:
                    times["total_s"].append(round(program.render(scene, 0, frames - 1, disk / "out")[0], 3))
                times.setdefault("gpu_s", []).append(gpu.seconds())
                times.setdefault("swapped_out_mb", []).append(swapped_out() - swapped)
                times["one_frame_s"].append(round(program.render(scene, 0, 0, disk / "out")[0], 3))
        shutil.rmtree(disk / "out", ignore_errors=True)
        for name, times in results[scene].items():
            # (Two of three far apart: somebody else was busy.)
            times["spread"] = round(max(times["total_s"]) / min(times["total_s"]) - 1, 2)
            total, one = (statistics.median(times[k]) for k in ("total_s", "one_frame_s"))
            times["median_total_s"], times["median_one_frame_s"] = total, one
            times["ms_per_frame"] = round(1000 * total / frames, 1)
            times["ms_per_further_frame"] = round(1000 * (total - one) / (frames - 1), 1)
            print(f"{scene:15} {name:10} {total:7.1f} s, one frame {one:5.1f} s, {times['ms_per_further_frame']:7.1f} ms "
                  f"a further frame, GPU {statistics.median(times['gpu_s']) if times['gpu_s'][0] is not None else '-'} s", flush=True)
        before[scene] = results[scene]
        kept.write_text(json.dumps(before, indent=2) + "\n")
    return results


STAMP = re.compile(r"^(\S+Z)\s+DEBUG bae_ui_motion::viewer: (rendered|shows) ([\d.]+) s", re.M)


def preview(bae, scene):
    """Plays the scene in the app from an empty cache: the ms a frame takes from the first one drawn to the last."""
    frames, project, log = SCENES[scene][3], WORK / "preview.bae", WORK / "preview.log"
    shutil.copy(WORK / "scenes.bae", project)
    with open(log, "w") as err:
        app = subprocess.Popen([str(bae.program), str(project), "--log", "warn,bae_ui_motion::viewer=debug"],
                               env=bae.env(), stdout=err, stderr=err)
        try:
            deadline = time.time() + 60
            while True:
                try:
                    bae.script(f"""var i, c; for (i = 1; i <= app.project.numItems; i += 1) {{
                        if (app.project.item(i).name === {json.dumps(scene)}) c = app.project.item(i); }}
                        c.openInViewer(); c.time = 0; c.name;""")
                    break
                except (SystemExit, json.JSONDecodeError, TypeError, BrokenPipeError, KeyError):
                    if time.time() > deadline:
                        raise
                    time.sleep(1)
            time.sleep(3)
            before = len(log.read_text())
            # (A script from outside has no menus; a task of the app does.)
            play = "app.executeCommand(app.findMenuCommandId('Play Current Preview'));"
            bae.script(f"app.scheduleTask({json.dumps(play)}, 1, false);")
            seen, quiet = {}, time.time()
            while len(seen) < frames - 1 and time.time() - quiet < 15:
                time.sleep(0.25)
                now = {t: at for at, what, t in STAMP.findall(log.read_text()[before:]) if what == "rendered"}
                if len(now) > len(seen):
                    seen, quiet = now, time.time()
        finally:
            app.send_signal(signal.SIGTERM)
            try:
                app.wait(15)
            except subprocess.TimeoutExpired:
                app.kill()
    at = sorted(datetime.datetime.fromisoformat(v.replace("Z", "+00:00")) for v in seen.values())
    if len(at) < 2:
        raise SystemExit(f"{bae.name}: {scene} did not play, see {log}")
    return round(1000 * (at[-1] - at[0]).total_seconds() / (len(at) - 1), 1), len(at)


def machine():
    if sys.platform == "darwin":
        memory = int(sh("/usr/sbin/sysctl", "-n", "hw.memsize")) >> 30
        return {"chip": sh("/usr/sbin/sysctl", "-n", "machdep.cpu.brand_string"), "cores": os.cpu_count(),
                "memory_gb": memory, "system": "macOS " + sh("/usr/bin/sw_vers", "-productVersion")}
    return {"chip": platform.processor(), "cores": os.cpu_count(), "system": platform.platform()}


def add_after_effects(result):
    """After Effects' times from ae.json: they do not change from one BAE to the next."""
    if not AE_RESULT.exists():
        return
    known = json.loads(AE_RESULT.read_text())
    if known["machine"]["chip"] != result["machine"]["chip"]:
        print(f"ae.json is of another machine ({known['machine']['chip']}): left out")
        return
    result["after_effects"] = {k: v for k, v in known.items() if k != "scenes"}
    for name, scene in result["scenes"].items():
        times = known["scenes"].get(name)
        if times and times["frames"] == scene["frames"] and "export" in scene:
            scene["export"] = {"ae": times, **scene["export"]}


def gpu_setting(aep):
    """What File > Project Settings > Video Rendering and Effects is set to in the .aep."""
    known = {b"6ed1497e-17ad-4a5b-846f-52bb81e20104": "Mercury GPU Acceleration (Metal)",
             b"7ee0ab59-822d-44cc-ac10-16279d041016": "Mercury GPU Acceleration (CUDA)",
             b"f33089e2-1ede-47c1-8a9e-b232bb1cc1a4": "Mercury Software Only"}
    data = aep.read_bytes()
    return next((name for key, name in known.items() if key in data), "not said")


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--bae", action="append", required=True, metavar="NAME=PROGRAM", help="a BAE, more than once")
    parser.add_argument("--with-ae", action="store_true", help="measure After Effects as well, once and for all: into ae.json")
    parser.add_argument("--ae", default=AE, help="After Effects' folder")
    parser.add_argument("--only", action="append", choices=SCENES, help="these scenes only")
    parser.add_argument("--rounds", type=int, default=3)
    parser.add_argument("--no-preview", action="store_true")
    parser.add_argument("--no-export", action="store_true")
    parser.add_argument("--check", action="store_true", help="only compare one frame of each scene")
    parser.add_argument("--out", type=pathlib.Path, default=pathlib.Path("result.json"))
    args = parser.parse_args()
    WORK.mkdir(exist_ok=True)
    baes = [Bae(*b.split("=", 1)) for b in args.bae]
    # The oldest makes the project: every one can open it.
    prepare(baes[0])
    scenes = args.only or list(SCENES)
    ae, bae = AfterEffects(args.ae) if args.with_ae else None, [BaeExport(b) for b in baes]
    result = {
        "date": datetime.date.today().isoformat(),
        "machine": machine(),
        "bae": {b.name: b.version() for b in baes},
        "output": "TIFF sequence, 8 bit, RGB with alpha, uncompressed, into memory",
        "rounds": args.rounds,
        "scenes": {s: dict(zip(("what", "width", "height", "frames"), SCENES[s])) for s in scenes},
    }
    with MemoryDisk() as disk:
        for scene, off in check(([ae] if ae else []) + bae, scenes, disk.at).items():
            result["scenes"][scene]["difference_from_ae"] = off
        if not args.check and not args.no_export:
            kept = args.out.with_suffix(".part.json")
            measured = export(([ae] if ae else []) + bae, scenes, args.rounds, disk.at, kept)
            for scene, times in measured.items():
                result["scenes"][scene]["export"] = times
            if ae:
                AE_RESULT.write_text(json.dumps({
                    "date": result["date"], "machine": result["machine"], "after_effects": ae.version(),
                    "video_rendering_and_effects": gpu_setting(WORK / "scenes.aep"), "multi_frame_rendering": True,
                    "output": result["output"], "rounds": args.rounds, "starts_without_a_frame": ae.failed,
                    "scenes": {s: {"frames": SCENES[s][3], **times.pop("ae")} for s, times in measured.items()},
                }, indent=2, ensure_ascii=False) + "\n")
    add_after_effects(result)
    if not args.check and not args.no_preview:
        for scene in scenes:
            plays = {b.name: [] for b in baes}
            for turn in range(args.rounds):
                for bae in baes if turn % 2 == 0 else baes[::-1]:
                    plays[bae.name].append(preview(bae, scene))
            result["scenes"][scene]["preview"] = {
                name: {"ms_per_frame": [ms for ms, _ in runs], "median_ms_per_frame": statistics.median(ms for ms, _ in runs),
                       "frames": [n for _, n in runs]} for name, runs in plays.items()}
            print(f"{scene:15} preview", {k: v["median_ms_per_frame"] for k, v in result["scenes"][scene]["preview"].items()}, flush=True)
    args.out.write_text(json.dumps(result, indent=2, ensure_ascii=False) + "\n")
    args.out.with_suffix(".part.json").unlink(missing_ok=True)
    print(args.out)


if __name__ == "__main__":
    main()

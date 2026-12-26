#!/usr/bin/env python3
"""Random projects, several at once, for so many minutes; each failure made small.

    random_projects.py --test <test binary> --bae <bae> --out <folder>
        [--runner <bae-aex-runner>] [--films <folder>] [--minutes 30] [--jobs 4]
        [--from 1] [--steps 45] [--plugins half|all|none]

The test binary is what `cargo test -p bae-shell --lib --no-run` names (see
crates/bae-shell/src/acceptance/random_projects.rs). Whoever crashes or hangs costs its own
process only. Projects with plug-ins run one at a time, and on macOS whatever takes more
than --memory is ended and said (two plug-ins took 54 GB once, and the Mac with them). A failure is repeated with fewer and fewer of its steps, as long as the
same check fails; what is left is in <folder>/<seed>.small.steps.
"""
import argparse
import ctypes
import json
import os
import pathlib
import re
import signal
import subprocess
import sys
import threading
import time

HANGS = 240


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--test", required=True, type=pathlib.Path)
    p.add_argument("--bae", required=True, type=pathlib.Path)
    p.add_argument("--out", required=True, type=pathlib.Path)
    p.add_argument("--runner", type=pathlib.Path)
    p.add_argument("--films", type=pathlib.Path)
    p.add_argument("--minutes", type=float, default=30)
    p.add_argument("--jobs", type=int, default=4)
    p.add_argument("--memory", type=float, default=3, help="GB a process may have (default 3)")
    p.add_argument("--from", dest="first", type=int, default=1)
    p.add_argument("--steps", type=int, default=45)
    p.add_argument("--plugins", choices=("half", "all", "none"), default="half")
    p.add_argument("--shrink", type=int, nargs="*", help="only make these seeds small")
    p.add_argument("--because", help="with --shrink: the failure whose text has this in it")
    p.add_argument("--again", type=pathlib.Path, help="the .steps of this folder once more, instead of new ones")
    p.add_argument("--check", help="look for this only: undo, open, aep, export, preview")
    a = p.parse_args()
    a.out.mkdir(parents=True, exist_ok=True)
    run = Run(a)
    if a.shrink is not None:
        for seed in a.shrink:
            steps = a.again and a.again / f"{seed}.steps"
            wrong, _ = run.once(seed, steps, a.check)
            wrong = [w for w in wrong if not a.because or a.because in w]
            run.small(seed, wrong, steps or a.out / f"{seed}.steps")
        return
    if a.again:
        run.left = sorted(int(f.name.split(".")[0]) for f in a.again.glob("*.steps") if ".small" not in f.name)
    threads = [threading.Thread(target=run.work) for _ in range(a.jobs)]
    for t in threads:
        t.start()
    for t in threads:
        t.join()
    run.say(f"{run.done} projects, {len(run.broke)} with failures: {sorted(run.broke)}")
    kinds = {}
    for seed, wrong in run.broke.items():
        for w in wrong:
            for k in kinds_of(w):
                kinds.setdefault(k, set()).add(seed)
    for k, seeds in sorted(kinds.items(), key=lambda x: -len(x[1])):
        run.say(f"{len(seeds):4} {k}  e.g. {sorted(seeds)[:6]}")


def kind(wrong):
    """What of a failure is the same in another project."""
    first = wrong.split("\n")[0]
    return re.sub(r"\d+(\.\d+)?", "#", re.sub(r"/[\w/]+", "/…", first))[:140]


def kinds_of(wrong):
    """One for each thing an `.aep` has no place for; else what [`kind`] says."""
    lines = wrong.split("\n")
    if "not saved" not in lines[0] or len(lines) == 1:
        return [kind(wrong)]
    return sorted({"aep: not saved: " + re.sub(r": [^:]*›.*", "", l.strip()) for l in lines[1:]})


def memory(pid):
    """What a process has, in GB, the graphics part included; None where that is not known."""
    if sys.platform != "darwin":
        return None
    info = (ctypes.c_uint64 * 64)()
    # (`rusage_info_v2`: 16 bytes of id, then the footprint is the eighth number.)
    failed = ctypes.CDLL("/usr/lib/libproc.dylib").proc_pid_rusage(pid, 2, ctypes.byref(info))
    return None if failed else info[2 + 7] / 2**30


def group(leader):
    """The processes of `leader`'s group: what it started, and what those did."""
    all_ = subprocess.run(["ps", "-axo", "pid=,pgid=,comm="], capture_output=True, text=True).stdout
    rows = (line.split(None, 2) for line in all_.splitlines())
    return [(int(r[0]), r[2]) for r in rows if len(r) == 3 and int(r[1]) == leader]


class Run:
    # Of those with plug-ins, one at a time.
    alone = threading.Lock()

    def __init__(self, a):
        self.a, self.next, self.done, self.broke = a, a.first, 0, {}
        self.lock = threading.Lock()
        self.left = None
        self.until = time.time() + a.minutes * 60
        self.log = open(a.out / "log.txt", "a", encoding="utf-8")

    def say(self, text):
        with self.lock:
            print(text, flush=True)
            print(text, file=self.log, flush=True)

    def plugins(self, seed):
        return self.a.runner and (self.a.plugins == "all" or self.a.plugins == "half" and seed % 2 == 0)

    def once(self, seed, replay=None, check=None, out=None):
        """What is wrong with a project, and the seconds it took."""
        out = out or self.a.out
        env = dict(os.environ, BAE_RANDOM_SEEDS=f"{seed}..{seed + 1}", BAE_RANDOM_OUT=str(out),
                   BAE_RANDOM_BAE=str(self.a.bae), BAE_RANDOM_STEPS=str(self.a.steps))
        if self.plugins(seed):
            env.update(BAE_RANDOM_PLUGINS="1", BAE_AEX_RUNNER=str(self.a.runner))
        if self.a.films:
            env["BAE_RANDOM_FOOTAGE"] = str(self.a.films)
        if replay:
            env["BAE_RANDOM_REPLAY"] = str(replay)
        if check:
            env["BAE_RANDOM_CHECK"] = check
        log = out / f"{seed}.log"
        began = time.time()
        if self.plugins(seed):
            with self.alone:
                code = self.watched(env, log)
        else:
            code = self.watched(env, log)
        text = log.read_text(encoding="utf-8", errors="replace")
        took = time.time() - began
        wrong = re.findall(rf"^WRONG\t{seed}\t(.*(?:\n    .*)*)", text, re.M)
        if "\nDONE\t" not in text:
            last = text.strip().splitlines()[-1:] or [""]
            said = re.search(r"panicked at .*\n.*", text)
            wrong.append(f"crash: ended with {code}: {said.group(0) if said else last[0][:200]}")
        return wrong, took

    def watched(self, env, log):
        """Runs one project; how it ended."""
        with open(log, "wb") as said:
            one = subprocess.Popen([self.a.test, "random_projects::random_projects", "--ignored", "--nocapture"],
                                   env=env, stdin=subprocess.DEVNULL, stdout=said, stderr=subprocess.STDOUT,
                                   start_new_session=True)
            until, why = time.time() + HANGS, None
            while one.poll() is None and not why:
                time.sleep(0.1)
                if time.time() > until:
                    why = "hang"
                for pid, name in group(one.pid) if not why else ():
                    has = memory(pid)
                    if has and has > self.a.memory:
                        why = f"{has:.1f} GB in {pathlib.Path(name).name}"
                        break
            if why:
                os.killpg(one.pid, signal.SIGKILL)
            code = one.wait()
            return why or code

    def work(self):
        while True:
            with self.lock:
                if time.time() > self.until:
                    return
                if self.left is None:
                    seed, self.next = self.next, self.next + 1
                elif self.left:
                    seed = self.left.pop(0)
                else:
                    return
            replay = self.a.again and self.a.again / f"{seed}.steps"
            wrong, took = self.once(seed, replay, self.a.check)
            with self.lock:
                self.done += 1
                if wrong:
                    self.broke[seed] = wrong
            for w in wrong:
                self.say(f"{seed}\t{took:.0f} s\t{w[:700]}")

    def small(self, seed, wrong, steps):
        """The fewest steps with which the same check still fails."""
        if not wrong:
            return self.say(f"{seed}: nothing is wrong with it now")
        check, wanted = wrong[0].split(":")[0], kind(wrong[0])
        only = check if check in ("undo", "open", "aep", "export", "preview") else None
        if "the viewer" in wrong[0]:
            only = "preview"
        because = self.a.because
        lines = steps.read_text(encoding="utf-8").splitlines()
        folder = self.a.out / f"small-{seed}"
        folder.mkdir(exist_ok=True)

        def fails(some):
            (folder / "try.steps").write_text("\n".join(some) + "\n", encoding="utf-8")
            now, _ = self.once(seed, folder / "try.steps", only, folder)
            now = [w for w in now if not because or because in w]
            return any(w.split(":")[0] == check and (only or kind(w) == wanted) for w in now)

        if not fails(lines):
            return self.say(f"{seed}: it does not fail again ({wrong[0][:200]})")
        parts = 2
        while len(lines) > 1:
            size = -(-len(lines) // parts)
            for at in range(0, len(lines), size):
                less = lines[:at] + lines[at + size:]
                if less and fails(less):
                    lines, parts = less, max(parts - 1, 2)
                    break
            else:
                if size == 1:
                    break
                parts = min(parts * 2, len(lines))
        fails(lines)
        (self.a.out / f"{seed}.small.steps").write_text("\n".join(lines) + "\n", encoding="utf-8")
        self.say(f"{seed}: {len(lines)} steps are enough for: {wrong[0][:300]}")
        for line in lines:
            self.say("    " + json.dumps(json.loads(line), ensure_ascii=False)[:300])


main()

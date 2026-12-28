"""Runs the tests of BAE's real window one after the other (Windows).

    python tools/windows/run_all.py path/to/bae.exe out_folder [name ...]

Only for a computer nobody uses: they take the keyboard, the pointer and the clipboard. Each has a
folder of its own in `out_folder`, with what it printed (`out.txt`), BAE's log and screenshots. Ends
with 1 where one of them found something. A new test is a line in TESTS (README.md).
"""

import gzip
import os
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
SAMPLES = os.path.join(HERE, "..", "..", "crates", "bae-interop-ae", "tests", "aep")
# Its name, the sample project it opens, how many minutes it may take, further arguments.
TESTS = [
    ("paste_keys", "eyes", 15, []),
    ("press_keys", "eyes", 15, ["--often"]),
    ("reveal_keys", "eyes", 10, []),
    ("use_mouse", "eyes", 15, ["--often"]),
    ("change_scale", "eyes", 5, []),
    ("fetch_ahead", "eyes", 5, []),
    ("saved_art", "eyes", 15, []),
    ("presets", "eyes", 10, []),
    ("quiet_scripts", "eyes", 10, []),
    ("own_folders", "eyes", 15, []),
    ("found_not_used", "eyes", 15, []),
    ("auto_save", "eyes", 25, []),
    ("panel_checks", "eyes", 5, []),
    ("covered_panel", "eyes", 10, []),
    ("fill_expressions", "eyes", 10, []),
]


def main():
    # (A console of Windows has no word for a menu's arrow.)
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    exe, out = os.path.abspath(sys.argv[1]), os.path.abspath(sys.argv[2])
    wanted = sys.argv[3:]
    unknown = set(wanted) - {name for name, *_ in TESTS}
    if unknown:
        sys.exit(f"no such test: {', '.join(sorted(unknown))}")
    found = []
    for name, sample, minutes, more in TESTS:
        if wanted and name not in wanted:
            continue
        folder = os.path.join(out, name)
        os.makedirs(folder, exist_ok=True)
        project = os.path.join(folder, f"{sample}.aep")
        with gzip.open(os.path.join(SAMPLES, f"{sample}.aep.gz")) as packed, open(project, "wb") as unpacked:
            unpacked.write(packed.read())
        log = os.path.join(folder, "out.txt")
        with open(log, "wb") as said:
            command = [sys.executable, os.path.join(HERE, f"{name}.py"), exe, folder, project, *more]
            run = subprocess.Popen(command, stdout=said, stderr=subprocess.STDOUT,
                                   env={**os.environ, "PYTHONIOENCODING": "utf-8"})
            try:
                code = run.wait(minutes * 60)
            except subprocess.TimeoutExpired:
                # (With the BAE it started.)
                subprocess.run(["taskkill", "/F", "/T", "/PID", str(run.pid)], capture_output=True)
                code = f"not done in {minutes} minutes"
        print(f"== {name}: {'as it should be' if code == 0 else code}", flush=True)
        with open(log, encoding="utf-8", errors="replace") as said:
            text = said.read()
        results = [line for line in text.splitlines() if line.startswith("RESULT")]
        print("\n".join(results if results else text.splitlines()[-30:]), flush=True)
        # A test that says nothing measured nothing.
        if code != 0 or not results:
            found.append(name)
            print("\n".join(text.splitlines()[-15:]), flush=True)
    if found:
        sys.exit(f"not as it should be: {', '.join(found)}")


if __name__ == "__main__":
    main()

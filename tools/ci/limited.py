"""Runs a test program for cargo and ends it when it hangs.

A test that never comes back kept a whole full check until its last minute, and what
comes after it was not tested at all. A program that has not finished a test for
`BAE_TEST_SILENCE` minutes (20) is ended with all it started; the tests that were still
running are named in the log and as an annotation, and cargo goes on with the next one.
A program with many tests may take as long as it needs: each that ends counts. Cargo runs
`cargo run` through this too (packaging, which says nothing for long): that is left alone.
Used as cargo's runner (CARGO_TARGET_<triple>_RUNNER), on Windows through
rerun_warp_crash.py.
"""

import os
import re
import subprocess
import sys
import threading
import time
from pathlib import PurePosixPath, PureWindowsPath

HUNG = 124
# Cargo ends the names of test programs so, not those of `cargo run`.
HASH = re.compile(r"-[0-9a-f]{16}$")
SLOW = re.compile(rb"^test (.+?) has been running for over \d+ seconds")
ENDED = re.compile(rb"^test (.+?)(?: - should panic)? \.\.\. (?:ok|FAILED|ignored)")


def stem(program):
    path = PureWindowsPath(program) if "\\" in program else PurePosixPath(program)
    return path.stem


def name(program):
    """What a person calls the test program: its package and target."""
    target = HASH.sub("", stem(program))
    return f"{os.environ.get('CARGO_PKG_NAME', '')} {target}".strip()


def end(process):
    """Ends `process` and what it started: a program of its own may wait for it."""
    if os.name == "nt":
        subprocess.call(["taskkill", "/T", "/F", "/PID", str(process.pid)])
    else:
        os.killpg(process.pid, 9)
    process.wait()


class Output(threading.Thread):
    """Passes on what the program says, and hears which tests are over."""

    def __init__(self, pipe, out):
        super().__init__(daemon=True)
        self.pipe, self.out = pipe, out
        self.heard = time.monotonic()
        self.running = {}

    def run(self):
        for line in self.pipe:
            self.out.write(line)
            self.out.flush()
            text = line.strip()
            slow, ended = SLOW.match(text), ENDED.match(text)
            if slow:
                self.running[slow[1].decode(errors="replace")] = True
            elif text:
                self.heard = time.monotonic()
            if ended:
                self.running.pop(ended[1].decode(errors="replace"), None)


def call(command, minutes=None, out=None):
    """The exit code of `command`, `HUNG` when it had to be ended."""
    minutes = minutes or float(os.environ.get("BAE_TEST_SILENCE") or 20)
    out = out or sys.stdout.buffer
    # (A group of its own: `end` ends all of it.)
    group = {} if os.name == "nt" else {"start_new_session": True}
    process = subprocess.Popen(command, stdout=subprocess.PIPE, **group)
    output = Output(process.stdout, out)
    output.start()
    while True:
        try:
            code = process.wait(timeout=min(1, minutes * 6))
            # (What a program left behind still has the pipe: it is not waited for.)
            output.join(timeout=5)
            return code
        except subprocess.TimeoutExpired:
            pass
        if time.monotonic() - output.heard > minutes * 60:
            break
    end(process)
    output.join(timeout=5)
    tests = "、".join(output.running) or "没有说是哪一条"
    what = f"{name(command[0])}：{minutes:g} 分钟没有一条测完，已结束。还在跑的：{tests}"
    # GitHub reads an annotation at the start of a line only.
    out.write(f"\n{what}\n::error title=测试卡住::{what}\n".encode())
    out.flush()
    return HUNG


def start(command):
    """The exit code of `command`; only a test program is ended when it hangs."""
    return call(command) if HASH.search(stem(command[0])) else subprocess.call(command)


if __name__ == "__main__":
    sys.exit(start(sys.argv[1:]))

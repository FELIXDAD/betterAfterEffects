"""Runs a test program for cargo on the Windows runners, once more when it dies
in the software GPU's shader compiler.

Those runners draw with WARP. Its pixel shader compiler (d3d10warp.dll,
FeCleanup::Pass1, on a thread of its own) now and then reads memory it does not
own, in about 7 % of the runs that compile many shaders and with none of our code
on the stack. Graphics cards do not run that code.

Any other way to fail counts at once, and so does the same crash a second time.
Only the exit code is known here, so our own code reading bad memory now and then
would look the same: every rerun is an annotation in the summary of the run, and a
program that has them often is ours to look into.
Used as cargo's runner (CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUNNER).
"""

import os
import re
import subprocess
import sys
from pathlib import PureWindowsPath

ACCESS_VIOLATION = 0xC0000005
MESSAGE = "软件显卡 d3d10warp.dll 编译着色器时的已知崩溃，已重跑"


def name(program):
    """What a person calls the test program: its package and target."""
    target = re.sub(r"-[0-9a-f]{16}$", "", PureWindowsPath(program).stem)
    return f"{os.environ.get('CARGO_PKG_NAME', '')} {target}".strip()


def run(command, call=subprocess.call):
    """The exit code of `command`."""
    code = call(command)
    if code & 0xFFFFFFFF == ACCESS_VIOLATION:
        # GitHub only reads an annotation at the start of a line, and the crash
        # can leave half of one.
        print(f"\n{MESSAGE}：{command[0]}")
        print(f"::warning title=WARP 0xC0000005 重跑::{name(command[0])}", flush=True)
        code = call(command)
    return code


def signed(code):
    """`code` as sys.exit takes it: a C int."""
    code &= 0xFFFFFFFF
    return code - (1 << 32) if code >= 1 << 31 else code


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    sys.exit(signed(run(sys.argv[1:])))

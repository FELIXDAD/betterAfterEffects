"""Runs a test program for cargo on the Windows runners, once more when it dies
in the software GPU's shader compiler.

Those runners draw with WARP. Its pixel shader compiler (d3d10warp.dll,
FeCleanup::Pass1, on a thread of its own) now and then reads memory it does not
own, in about 7 % of the runs that compile many shaders and with none of our code
on the stack. Graphics cards do not run that code.

Any other way to fail counts at once, and so does the same crash a second time.
Used as cargo's runner (CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUNNER).
"""

import subprocess
import sys

ACCESS_VIOLATION = 0xC0000005
MESSAGE = "软件显卡 d3d10warp.dll 编译着色器时的已知崩溃，已重跑"


def run(command, call=subprocess.call):
    """The exit code of `command`."""
    code = call(command)
    if code & 0xFFFFFFFF == ACCESS_VIOLATION:
        print(f"{MESSAGE}：{command[0]}", flush=True)
        code = call(command)
    return code


def signed(code):
    """`code` as sys.exit takes it: a C int."""
    code &= 0xFFFFFFFF
    return code - (1 << 32) if code >= 1 << 31 else code


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    sys.exit(signed(run(sys.argv[1:])))

#!/usr/bin/env python3
"""Holds memory of an NVIDIA card on Windows, as another program would (a speech or picture model).

    python hold.py <MB> [seconds]

Touches a little of every block all the time, so Windows does not take the memory for unused.
Ends by itself after `seconds` (600), or when it is killed; the memory is free at once then.
"""
import ctypes
import sys
import time

BLOCK = 256 << 20


def main():
    megabytes = int(sys.argv[1])
    seconds = float(sys.argv[2]) if len(sys.argv) > 2 else 600.0
    cuda = ctypes.WinDLL("nvcuda.dll")

    def call(name, *arguments):
        error = getattr(cuda, name)(*arguments)
        if error:
            sys.exit(f"{name}: CUDA error {error}")

    device, context = ctypes.c_int(), ctypes.c_void_p()
    call("cuInit", 0)
    call("cuDeviceGet", ctypes.byref(device), 0)
    # 4: waits for the card without keeping a processor busy.
    call("cuCtxCreate_v2", ctypes.byref(context), 4, device)
    blocks = []
    for _ in range(megabytes * (1 << 20) // BLOCK):
        block = ctypes.c_uint64()
        call("cuMemAlloc_v2", ctypes.byref(block), ctypes.c_size_t(BLOCK))
        call("cuMemsetD8_v2", block, ctypes.c_ubyte(1), ctypes.c_size_t(BLOCK))
        blocks.append(block)
    print(f"holds {len(blocks) * BLOCK >> 20} MB", flush=True)
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        for block in blocks:
            call("cuMemsetD8_v2", block, ctypes.c_ubyte(2), ctypes.c_size_t(1 << 20))
        time.sleep(0.1)


main()

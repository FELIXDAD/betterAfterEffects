"""Estimate the ZIP length with the same entries and headers, using Zopfli."""
from pathlib import Path
import statistics
import sys
import time
from zipfile import ZipFile, ZIP_DEFLATED
import zlib

import zopfli.zlib


def estimate(archive):
    size = archive.stat().st_size
    with ZipFile(archive) as z:
        for name in ["bae-aex-runner.exe", "bae.exe"]:
            f = z.getinfo(name)
            if f.compress_type != ZIP_DEFLATED or f.file_size >= (1 << 31):
                raise ValueError("not an ordinary deflated executable")
            data = z.read(f)
            start = time.monotonic()
            # Strip the zlib header and Adler checksum. ZIP stores raw DEFLATE.
            raw = zopfli.zlib.compress(data, numiterations=5)[2:-4]
            elapsed = time.monotonic() - start
            restore = []
            for _ in range(3):
                start = time.perf_counter_ns()
                actual = zlib.decompress(raw, -15)
                restore.append((time.perf_counter_ns() - start) / 1e6)
                if actual != data:
                    raise ValueError(name)
                del actual
            print(name, f.compress_size, len(raw), f"{elapsed:.2f} s to compress",
                  f"{statistics.median(restore):.2f} ms to decode", flush=True)
            size += len(raw) - f.compress_size
    print("Estimated ZIP bytes with identical headers", size)


if __name__ == "__main__":
    estimate(Path(sys.argv[1]))

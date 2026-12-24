"""Estimate the ZIP length with the same entries, headers and compression method."""
import argparse
from pathlib import Path
import statistics
import time
from zipfile import ZipFile, ZIP_DEFLATED
import zlib


def compress(data, encoder):
    library, level = encoder.split("-")
    if library == "libdeflate":
        import deflate
        return deflate.deflate_compress(data, int(level))
    import zopfli.zlib
    # Strip the zlib header and Adler checksum. ZIP stores raw DEFLATE.
    return zopfli.zlib.compress(data, numiterations=int(level))[2:-4]


def estimate(archive, encoder):
    size = archive.stat().st_size
    print("Encoder", encoder, flush=True)
    with ZipFile(archive) as z:
        for name in ["bae-aex-runner.exe", "bae.exe"]:
            f = z.getinfo(name)
            if f.compress_type != ZIP_DEFLATED or f.file_size >= (1 << 31):
                raise ValueError("not an ordinary deflated executable")
            data = z.read(f)
            start = time.monotonic()
            raw = compress(data, encoder)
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
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    parser.add_argument("--encoder", nargs="+", default=["zopfli-5"],
                        choices=["zopfli-1", "zopfli-5", "libdeflate-9",
                                 "libdeflate-11", "libdeflate-12"])
    args = parser.parse_args()
    for encoder in args.encoder:
        estimate(args.archive, encoder)

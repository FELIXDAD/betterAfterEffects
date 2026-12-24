"""Compare complete Windows ZIPs. Probe the default .NET reader separately."""
import argparse
from copy import copy
from pathlib import Path
import statistics
import time
from zipfile import ZipFile, ZIP_LZMA, ZIP_BZIP2, ZIP_ZSTANDARD

PROGRAMS = {"bae.exe", "bae-aex-runner.exe"}


def load(path):
    with ZipFile(path) as z:
        return [(f.filename, f.date_time, f.external_attr, z.read(f)) for f in z.infolist()]


def measure(path, expected):
    times = []
    for _ in range(3):
        start = time.perf_counter_ns()
        decoded = load(path)
        times.append((time.perf_counter_ns() - start) / 1e6)
        if decoded != expected:
            raise ValueError("different files, dates, permissions, order or contents")
        del decoded
    print(path.name, path.stat().st_size, len(expected), f"{statistics.median(times):.2f} ms",
          flush=True)


def trial(path, directory):
    directory.mkdir(parents=True, exist_ok=False)
    reference = load(path)
    with ZipFile(path) as z:
        names = set(z.namelist())
        if not PROGRAMS <= names or len(names) != len(reference):
            raise ValueError("unexpected input")
        measure(path, reference)
        for name, method, level in [("bzip2", ZIP_BZIP2, 9), ("lzma", ZIP_LZMA, None),
                                    ("zstd", ZIP_ZSTANDARD, 19)]:
            candidate = directory / (name + ".zip")
            with ZipFile(candidate, "x") as trial_zip:
                trial_zip.comment = z.comment
                for f, item in zip(z.infolist(), reference, strict=True):
                    if f.filename in PROGRAMS:
                        trial_zip.writestr(copy(f), item[-1], compress_type=method, compresslevel=level)
                    else:
                        trial_zip.writestr(copy(f), item[-1])
            with ZipFile(candidate) as test:
                programs = [test.getinfo(n) for n in sorted(PROGRAMS)]
                if any(f.compress_type != method for f in programs):
                    raise ValueError("wrong compression method")
                print("Methods and sizes", [(f.compress_type, f.compress_size) for f in programs],
                      flush=True)
            measure(candidate, reference)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("input", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    trial(args.input, args.output)

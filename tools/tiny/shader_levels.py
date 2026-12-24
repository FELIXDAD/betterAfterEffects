"""Choose a Zstd level per shader, retaining the release layout and dictionary."""
from collections import Counter
from compression import zstd
from pathlib import Path
import statistics
import struct
import sys
import time
from zipfile import ZipFile
import zlib

from blake3 import blake3

from check_fxc import ROW, unpack


def rebuild(data, expected):
    _, n, length = struct.unpack_from("<8sII", data)
    start = 16 + ROW.size * n
    source = data[start + length:-32]
    dictionary = zstd.ZstdDict(data[start:start + length])
    result = bytearray(data[:start + length])
    offsets = {}
    winners = Counter()
    by_offset = sorted(ROW.iter_unpack(data[16:start]), key=lambda r: r[2])
    for key, _, pos, size, _ in by_offset:
        if pos in offsets:
            continue
        body = expected[key][32:]
        best = source[pos:pos + size]
        winner = "existing"
        for level in [9, 15, 17, 19, 21, 22]:
            block = zstd.compress(body, level=level, zstd_dict=dictionary.as_digested_dict)
            if len(block) < len(best):
                winner, best = level, block
        winners[winner] += 1
        offsets[pos] = (len(result) - start - length, len(best))
        result.extend(best)
    for row in range(16, start, ROW.size):
        original, = struct.unpack_from("<I", result, row + 64)
        struct.pack_into("<II", result, row + 64, *offsets[original])
    result.extend(blake3(result).digest())
    print("Frames by encoder", dict(winners), flush=True)
    return bytes(result)


def bench(path):
    with ZipFile(path) as archive:
        data = archive.read("shaders.fxc")
    records = unpack(data)
    trial = rebuild(data, records)
    times = []
    for _ in range(3):
        start = time.perf_counter_ns()
        decoded = unpack(trial)
        times.append((time.perf_counter_ns() - start) / 1e6)
        if decoded != records:
            raise ValueError("not identical")
    print("Uncompressed", len(data), len(trial), "validation ms", statistics.median(times))
    print("Deflate estimates", *(len(zlib.compress(x, level=9, wbits=-15)) for x in (data, trial)))


if __name__ == "__main__":
    bench(Path(sys.argv[1]))

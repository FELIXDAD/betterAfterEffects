"""Price per-shader references with a hard maximum of two frame decodes."""
from collections import Counter, defaultdict
from compression import zstd
from pathlib import Path
import statistics
import struct
import sys
import time
import zlib

from blake3 import blake3

from shaders_bench import ENTRY, HEADER, records

ROOT = 0xffffffff
FRAME = struct.Struct("<II")


def neighbours(bodies):
    # Sample common aligned substrings. Keep a few candidates per shader,
    # price them with the actual encoder, then choose roots by net savings.
    rows = []
    owners = defaultdict(list)
    for i, body in enumerate(bodies):
        values = {zlib.crc32(body[pos:pos + 16]) for pos in range(0, len(body) - 15, 4)}
        row = {v for v in values if v & 15 == 0}
        rows.append(row)
        for value in row:
            owners[value].append(i)
    for i, row in enumerate(rows):
        counts = Counter(j for word in row for j in owners[word] if j != i)
        yield sorted(counts, key=lambda j: (-counts[j] / (len(row) + len(rows[j])), j))[:6]


def table_for(data):
    return zstd.ZstdDict(data) if data else None


def choose(bodies, candidates, dictionary):
    table = table_for(dictionary)
    base = [zstd.compress(v, level=19, zstd_dict=table) for v in bodies]
    offers = defaultdict(list)
    for i, values in enumerate(candidates):
        for j in values:
            source = zstd.ZstdDict(dictionary + bodies[j], is_raw=True)
            data = zstd.compress(bodies[i], level=19, zstd_dict=source)
            saved = len(base[i]) - len(data)
            if saved > 0:
                offers[j].append((i, saved, data))
    savings = [0] * len(bodies)
    parents = [ROOT] * len(bodies)
    encoded = list(base)
    roots = set()

    def gain(j):
        return (sum(max(0, saved - savings[i]) for i, saved, _ in offers[j] if i not in roots)
                - savings[j])

    while offers:
        j = max(offers, key=gain)
        if gain(j) <= 0:
            break
        roots.add(j)
        savings[j], parents[j], encoded[j] = 0, ROOT, base[j]
        for i, saved, data in offers.pop(j):
            if i not in roots and saved > savings[i]:
                savings[i], parents[i], encoded[i] = saved, j, data
    return parents, encoded


def pack(entries, bodies, candidates, dictionary):
    parents, frames = choose(bodies, candidates, dictionary)
    ids = {v: i for i, v in enumerate(bodies)}
    data = bytearray(HEADER.pack(len(entries), len(bodies), len(dictionary)))
    for key, value in sorted(entries.items()):
        data += ENTRY.pack(key, value[:32], ids[value[32:]])
    data += dictionary
    for parent, frame in zip(parents, frames):
        data += FRAME.pack(parent, len(frame))
    for frame in frames:
        data += frame
    data += blake3(data).digest()
    return bytes(data), len(bodies) - parents.count(ROOT)


def restore(data):
    if blake3(data[:-32]).digest() != data[-32:]:
        raise ValueError("invalid archive")
    n, count, dlen = HEADER.unpack_from(data)
    start = HEADER.size + n * ENTRY.size
    dictionary = data[start:start + dlen]
    table = table_for(dictionary)
    cursor = start + dlen + count * FRAME.size
    frames = []
    for parent, size in FRAME.iter_unpack(data[start + dlen:cursor]):
        frames.append((parent, memoryview(data)[cursor:cursor + size]))
        cursor += size
    if cursor != len(data) - 32:
        raise ValueError("invalid length")
    out = {}
    read = 0
    for key, tag, i in ENTRY.iter_unpack(data[HEADER.size:start]):
        parent, frame = frames[i]
        source = table
        if parent != ROOT:
            grandparent, raw = frames[parent]
            if grandparent != ROOT:
                raise ValueError("chain too long")
            base = zstd.decompress(raw, zstd_dict=table)
            read += len(base)
            source = zstd.ZstdDict(dictionary + base, is_raw=True)
        body = zstd.decompress(frame, zstd_dict=source)
        read += len(body)
        out[key] = tag + body
    return out, read


def bench(package):
    entries = records(package)
    bodies = sorted({v[32:] for v in entries.values()})
    candidates = list(neighbours(bodies))
    for size in [0, 32768, 112640]:
        dictionary = zstd.train_dict(bodies, size).dict_content if size else b""
        data, linked = pack(entries, bodies, candidates, dictionary)
        times = []
        for _ in range(3):
            start = time.perf_counter_ns()
            expected, amount = restore(data)
            times.append((time.perf_counter_ns() - start) / 1e6)
            if expected != entries:
                raise ValueError("byte differences")
            del expected
        print(f"|{len(dictionary)}|{linked}|{len(data)}|{amount}|{statistics.median(times):.2f}|",
              flush=True)


if __name__ == "__main__":
    bench(Path(sys.argv[1]))

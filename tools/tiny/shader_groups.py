"""Compare dictionary frames with independently readable groups of similar DXBC."""
from collections import Counter, defaultdict
from compression import zstd
from pathlib import Path
import statistics
import struct
import sys
import time
import zlib

from shaders_bench import records


def order(bodies):
    # Short common substrings estimate how useful each previous shader would be.
    # Keep approximately 1/32 of the aligned windows, selected by their contents.
    rows = []
    owners = defaultdict(list)
    for i, data in enumerate(bodies):
        row = set()
        for off in range(0, len(data) - 15, 4):
            word = zlib.crc32(data[off:off + 16])
            if word & 31 == 0:
                row.add(word)
        for word in row:
            owners[word].append(i)
        rows.append(row)
    remaining = set(range(len(bodies)))
    while remaining:
        current = max(remaining, key=lambda i: (len(rows[i]), -i))
        while current in remaining:
            yield bodies[current]
            remaining.remove(current)
            score = Counter()
            for word in rows[current]:
                score.update(i for i in owners[word] if i in remaining)
            if not score:
                break
            current = max(score, key=lambda i: (score[i] / (len(rows[i]) + len(rows[current])), -i))


# One row per key, even if several keys refer to the same body.
# Position and size of the frame, position and size of the record within it.
ROW = struct.Struct("<32s32s4I")
META = struct.Struct("<II")


def build(entries, chain, limit, table):
    locations = {}
    chunks = bytearray()
    groups = []
    for body in chain:
        if not groups or groups[-1][0] + len(body) > limit:
            groups.append([0, []])
        groups[-1][0] += len(body)
        groups[-1][1].append(body)
    for _, group in groups:
        frame = zstd.compress(b"".join(group), level=19, zstd_dict=table)
        pos = 0
        for body in group:
            locations[body] = len(chunks), len(frame), pos, len(body)
            pos += len(body)
        chunks.extend(frame)
    dictionary = table.dict_content if table else b""
    rows = b"".join(ROW.pack(k, v[:32], *locations[v[32:]]) for k, v in sorted(entries.items()))
    return META.pack(len(entries), len(dictionary)) + rows + dictionary + chunks, len(groups)


def restore(data):
    count, n = META.unpack_from(data)
    start = META.size + count * ROW.size
    dictionary = zstd.ZstdDict(data[start:start + n]) if n else None
    frames = memoryview(data)[start + n:]
    decoded = {}
    total = 0
    for k, checksum, start, size, pos, length in ROW.iter_unpack(data[META.size:start]):
        chunk = zstd.decompress(frames[start:start + size], zstd_dict=dictionary)
        total += len(chunk)
        decoded[k] = checksum + chunk[pos:pos + length]
    return decoded, total


def bench(archive):
    entries = records(archive)
    bodies = sorted({v[32:] for v in entries.values()})
    chain = list(order(bodies))
    dictionary = zstd.train_dict(bodies, 112640)
    print("|最大组 KiB|字典 B|组数|归档 B|读完每个键实际解压 B|中位 ms|", flush=True)
    print("|---:|---:|---:|---:|---:|---:|")
    for size in [64, 192, 512, 1024]:
        for table in (None, dictionary):
            data, groups = build(entries, chain, size * 1024, table)
            times = []
            for _ in range(3):
                start = time.perf_counter_ns()
                out, total = restore(data)
                times.append((time.perf_counter_ns() - start) / 1e6)
                if out != entries:
                    raise ValueError("decoded shader data differs")
                del out
            n = len(table.dict_content) if table else 0
            print(f"|{size}|{n}|{groups}|{len(data)}|{total}|{statistics.median(times):.2f}|", flush=True)


if __name__ == "__main__":
    bench(Path(sys.argv[1]))

"""Archive and restore data in memory. No executable loading or modification."""
import argparse
from compression import zstd
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import lzma
import re
import statistics
import struct
import time
import zlib

import brotli
import pyppmd


def measure(data, name, packed, unpack):
    times = []
    for _ in range(3):
        start = time.perf_counter_ns()
        output = unpack(packed)
        times.append((time.perf_counter_ns() - start) / 1e6)
        if output != data:
            raise ValueError(f"{name}: incorrect round trip")
        del output
    print(f"|{name}|{len(packed)}|{len(packed) / len(data):.2%}|"
          f"{statistics.median(times):.2f}|{' / '.join(f'{t:.2f}' for t in times)}|", flush=True)


def blocks(data, label, pack, unpack):
    size = (len(data) + 3) // 4
    parts = [pack(data[i:i + size]) for i in range(0, len(data), size)]
    payload = struct.pack("<4I", *map(len, parts)) + b"".join(parts)

    def restore(payload):
        chunks = []
        pos = 16
        for n in struct.unpack_from("<4I", payload):
            chunks.append(memoryview(payload)[pos:pos + n])
            pos += n
        with ThreadPoolExecutor(max_workers=3) as pool:
            work = [pool.submit(unpack, chunk) for chunk in chunks[1:]]
            first = unpack(chunks[0])
            return b"".join([first, *(job.result() for job in work)])

    measure(data, label + " ×4", payload, restore)


# Split branch-like byte patterns, including false positives. Both directions
# consume the same five bytes. No instruction decoder or PE rewriting.
BRANCH = re.compile(rb"[\xe8\xe9].{4}", re.DOTALL)


def split(data):
    body = bytearray(data)
    streams = {0xe8: bytearray(), 0xe9: bytearray()}
    for m in BRANCH.finditer(data):
        target = (struct.unpack_from("<I", data, m.start() + 1)[0] + m.end()) & 0xffffffff
        streams[data[m.start()]] += struct.pack("<I", target)
        body[m.start() + 1:m.end()] = bytes(4)
    return struct.pack("<II", len(body), len(streams[0xe8])) + body + streams[0xe8] + streams[0xe9]


def unsplit(data):
    size, calls = struct.unpack_from("<II", data)
    body = bytearray(data[8:8 + size])
    streams = {0xe8: 8 + size, 0xe9: 8 + size + calls}
    for m in BRANCH.finditer(body):
        code = body[m.start()]
        target = struct.unpack_from("<I", data, streams[code])[0]
        struct.pack_into("<I", body, m.start() + 1, (target - m.end()) & 0xffffffff)
        streams[code] += 4
    return bytes(body)


def from_dictionary(payload):
    size, = struct.unpack_from("<I", payload)
    dictionary = zstd.ZstdDict(payload[4:4 + size])
    return zstd.decompress(memoryview(payload)[4 + size:], zstd_dict=dictionary)


def bench(data, suite):
    print("|方法|字节|占原文件|还原中位 ms|三次 ms|")
    print("|---|---:|---:|---:|---|")
    x86 = [{"id": lzma.FILTER_X86}, {"id": lzma.FILTER_LZMA2, "preset": 9}]
    if suite in ("all", "standard"):
        measure(data, "Deflate 9", zlib.compress(data, 9), zlib.decompress)
        for level in (3, 19, 22):
            measure(data, f"Zstd {level}", zstd.compress(data, level=level), zstd.decompress)
        for level in (9, 11):
            measure(data, f"Brotli {level}", brotli.compress(data, quality=level), brotli.decompress)
        measure(data, "XZ 9", lzma.compress(data, preset=9), lzma.decompress)
        measure(data, "XZ 9 BCJ", lzma.compress(data, filters=x86), lzma.decompress)
    if suite in ("all", "ppmd"):
        settings = {"max_order": 8, "mem_size": 64 << 20}
        packed = struct.pack("<I", len(data)) + pyppmd.compress(data, variant="H", **settings)

        def ppmd_decode(buf):
            size, = struct.unpack_from("<I", buf)
            return pyppmd.Ppmd7Decoder(**settings).decode(buf[4:], size)

        measure(data, "PPMd H 8", packed, ppmd_decode)
    if suite in ("all", "streams"):
        samples = [data[i:i + 16384] for i in range(0, len(data), max(len(data) // 512, 16384))]
        table = zstd.train_dict(samples, 112640)
        packed = (struct.pack("<I", len(table.dict_content)) + table.dict_content
                  + zstd.compress(data, level=22, zstd_dict=table))
        measure(data, "Zstd 22 + dict", packed, from_dictionary)
        blocks(data, "Zstd 19", lambda buf: zstd.compress(buf, level=19), zstd.decompress)
        blocks(data, "XZ 9 BCJ", lambda buf: lzma.compress(buf, filters=x86), lzma.decompress)
        streams = split(data)
        measure(data, "Zstd 22 E8/E9", zstd.compress(streams, level=22),
                lambda buf: unsplit(zstd.decompress(buf)))
        measure(data, "XZ 9 E8/E9", lzma.compress(streams, preset=9),
                lambda buf: unsplit(lzma.decompress(buf)))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("file", type=Path)
    parser.add_argument("--suite", choices=("all", "standard", "streams", "ppmd"), default="all")
    args = parser.parse_args()
    bench(args.file.read_bytes(), args.suite)

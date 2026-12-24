"""Measure lossless archives of baked FXC records from a Windows release zip."""
import argparse
from compression import zstd
from collections import Counter
import lzma
from pathlib import Path
import statistics
import struct
import time
from zipfile import ZipFile
import zlib

from blake3 import blake3

ENTRY = struct.Struct("<32s32sI")
HEADER = struct.Struct("<III")


def records(archive):
    entries = {}
    with ZipFile(archive) as package:
        if len(set(package.namelist())) != len(package.namelist()):
            raise ValueError("duplicate archive member")
        groups = Counter()
        for f in package.infolist():
            group = f.filename if f.filename.endswith(".exe") else (
                "shaders" if f.filename.endswith(".dxbc") else "documents")
            groups[group] += f.file_size
            if group == "shaders":
                key = bytes.fromhex(Path(f.filename).stem)
                raw = package.read(f)
                if key in entries or not raw[32:].startswith(b"DXBC"):
                    raise ValueError("bad shader record")
                if blake3(raw[32:], key=key).digest() != raw[:32]:
                    raise ValueError("bad record checksum")
                entries[key] = raw
    if not entries:
        raise ValueError("empty shader set")
    print(f"ZIP {archive.stat().st_size} B，安装 {sum(groups.values())} B，{dict(groups)}")
    return entries


def ordinal(data):
    # Compare the same parts of the DXBC container, ignoring its content digest.
    return data[20:64], len(data), data


def pack(entries, chunks, encode, dictionary):
    ids = {value: i for i, value in enumerate(chunks)}
    index = b"".join(ENTRY.pack(key, raw[:32], ids[raw[32:]]) for key, raw in sorted(entries.items()))
    values = [encode(value) for value in chunks]
    sizes = b"".join(struct.pack("<I", len(v)) for v in values)
    return HEADER.pack(len(entries), len(chunks), len(dictionary)) + index + dictionary + sizes + b"".join(values)


def restore(data, decoder):
    n, unique, dlen = HEADER.unpack_from(data)
    start = HEADER.size + ENTRY.size * n
    inflate = decoder(data[start:start + dlen])
    pos = start + dlen + 4 * unique
    bodies = []
    for size in struct.unpack_from(f"<{unique}I", data, start + dlen):
        bodies.append(inflate(data[pos:pos + size]))
        pos += size
    if pos != len(data):
        raise ValueError("archive length mismatch")
    return {key: checksum + bodies[i]
            for key, checksum, i in ENTRY.iter_unpack(data[HEADER.size:start])}


def deflate(data, dictionary):
    codec = zlib.compressobj(9, wbits=-15, zdict=dictionary)
    return codec.compress(data) + codec.flush()


def bench(entries):
    chunks = sorted({v[32:] for v in entries.values()}, key=ordinal)
    total = sum(map(len, entries.values()))
    print(f"{len(entries)} 条，{len(chunks)} 份独立 DXBC，原记录 {total} B，"
          f"仅去重节省 {total - 32 * len(entries) - sum(map(len, chunks))} B（未计索引）。")
    print("|编码|总字节（含索引和字典）|占原记录|整包还原中位 ms|")
    print("|---|---:|---:|---:|")

    def measure(name, payload, unpack):
        durations = []
        for _ in range(3):
            start = time.perf_counter_ns()
            out = unpack(payload)
            durations.append((time.perf_counter_ns() - start) / 1e6)
            if out != entries:
                raise ValueError(name)
            del out
        print(f"|{name}|{len(payload)}|{len(payload) / total:.2%}|{statistics.median(durations):.3f}|",
              flush=True)

    def plain(blob):
        return blob

    raw = pack(entries, chunks, plain, b"")
    for name, encode, decode in [
        ("Deflate 9", lambda x: zlib.compress(x, 9), zlib.decompress),
        ("Zstd 22", lambda x: zstd.compress(x, level=22), zstd.decompress),
        ("XZ 9", lambda x: lzma.compress(x, preset=9), lzma.decompress),
    ]:
        measure(name + " 整包", encode(raw), lambda blob: restore(decode(blob), lambda _: plain))
    for size in (0, 32768, 112640):
        trained = zstd.train_dict(chunks, size) if size else None
        dictionary = trained.dict_content if trained else b""
        if size <= 32768:
            payload = pack(entries, chunks, lambda x: deflate(x, dictionary), dictionary)
            measure(f"Deflate 9 逐条 + {len(dictionary)}", payload,
                    lambda blob: restore(blob, lambda d: lambda x: zlib.decompressobj(-15, zdict=d).decompress(x)))
        payload = pack(entries, chunks, lambda x: zstd.compress(x, level=19, zstd_dict=trained),
                       dictionary)

        def decoder(data):
            table = zstd.ZstdDict(data) if data else None
            return lambda x: zstd.decompress(x, zstd_dict=table)

        measure(f"Zstd 19 逐条 + {len(dictionary)}", payload, lambda blob: restore(blob, decoder))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    bench(records(parser.parse_args().archive))

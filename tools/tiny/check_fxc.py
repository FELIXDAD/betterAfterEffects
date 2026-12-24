"""Audit two Windows zip archives with a decoder independent of the app."""
import argparse
from compression import zstd
from pathlib import Path
import struct
from zipfile import ZipFile

from blake3 import blake3

from shaders_bench import records

ROW = struct.Struct("<32s32sIII")
PROGRAMS = {"bae.exe", "bae-aex-runner.exe"}


def unpack(data):
    magic, count, length = struct.unpack_from("<8sII", data)
    if magic != b"BAEFXC01" or not count or blake3(data[:-32]).digest() != data[-32:]:
        raise ValueError("missing or invalid archive")
    table_end = 16 + ROW.size * count
    frames = memoryview(data)[table_end + length:-32]
    dictionary = zstd.ZstdDict(data[table_end:table_end + length]) if length else None
    result = {}
    spans = set()
    last = None
    for key, tag, pos, length, size in ROW.iter_unpack(data[16:table_end]):
        if last is not None and key <= last:
            raise ValueError("duplicate or unordered key")
        last = key
        if not 4 <= size <= 4 << 20 or pos + length > len(frames) or not length:
            raise ValueError("invalid bounds")
        decoder = zstd.ZstdDecompressor(zstd_dict=dictionary)
        body = decoder.decompress(frames[pos:pos + length], max_length=size + 1)
        if len(body) != size or not decoder.eof or decoder.unused_data:
            raise ValueError("unexpected frame length")
        if blake3(body, key=key).digest() != tag:
            raise ValueError("invalid DXBC checksum")
        result[key] = tag + body
        spans.add((pos, length))
    end = 0
    for pos, length in sorted(spans):
        if pos != end:
            raise ValueError("unused or overlapping payload")
        end += length
    if end != len(frames) or len(spans) != len({v[32:] for v in result.values()}):
        raise ValueError("unused bytes or duplicate payload")
    return result


def compare(original, candidate):
    before = records(original)
    with ZipFile(original) as base, ZipFile(candidate) as trial:
        names = set(trial.namelist())
        removed = {"shaders/", "shaders/fxc/", "shaders/fxc/v1/"}
        removed.update(f"shaders/fxc/v1/{k.hex()}.dxbc" for k in before)
        keep = set(base.namelist()) - removed
        if len(names) != len(trial.namelist()) or names != keep | {"shaders.fxc"}:
            raise ValueError("unexpected set of files")
        for name in keep - PROGRAMS:
            if base.read(name) != trial.read(name):
                raise ValueError("document differs")
        for name in sorted(PROGRAMS):
            print(name, base.getinfo(name).file_size, trial.getinfo(name).file_size)
        data = trial.read("shaders.fxc")
        after = unpack(data)
        if before != after:
            same = sum(before.get(k) == v for k, v in after.items())
            raise ValueError(f"records differ: {same} identical, {len(before)} vs {len(after)}")
        installed = sum(f.file_size for f in trial.infolist())
        print(f"{len(after)} identical records, archive {len(data)} B, "
              f"installed {installed} B, ZIP {candidate.stat().st_size} B")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("base", type=Path)
    parser.add_argument("candidate", type=Path)
    args = parser.parse_args()
    compare(args.base, args.candidate)

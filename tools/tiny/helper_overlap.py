"""Estimate cross-program reuse in the final Windows ZIP, without running either."""
from compression import zstd
from pathlib import Path
import struct
import sys
from zipfile import ZipFile

import iced_x86 as ix
import pefile

from codecs_bench import measure


def ranges(data):
    image = pefile.PE(data=data, fast_load=True)
    code = next(s for s in image.sections if s.Name.startswith(b".text\0"))
    desc = image.OPTIONAL_HEADER.DATA_DIRECTORY[pefile.DIRECTORY_ENTRY["IMAGE_DIRECTORY_ENTRY_EXCEPTION"]]
    table = image.get_offset_from_rva(desc.VirtualAddress)
    delta = code.PointerToRawData - code.VirtualAddress
    last = code.VirtualAddress
    for start, end, _ in struct.iter_unpack("<III", data[table:table + desc.Size]):
        if start < last or not start < end <= code.VirtualAddress + code.SizeOfRawData:
            raise ValueError("expected ordered disjoint .text ranges")
        last = end
        yield data[start + delta:end + delta]


def normalize(raw):
    # A same-shape hit does not prove semantic equivalence. Targets can differ.
    buf = bytearray(raw)
    dec = ix.Decoder(64, raw)
    for ins in dec:
        if ins.is_invalid:
            continue
        if ins.is_ip_rel_memory_operand:
            off = dec.get_constant_offsets(ins)
            if off.displacement_size == 4:
                i = ins.ip + off.displacement_offset
                buf[i:i + 4] = bytes(4)
        if ins.op0_kind == ix.OpKind.NEAR_BRANCH64:
            off = dec.get_constant_offsets(ins)
            if off.immediate_size == 4:
                i = ins.ip + off.immediate_offset
                buf[i:i + 4] = bytes(4)
    return bytes(buf)


def overlap(app, helper):
    values = list(ranges(helper))
    lengths = {len(v) for v in values}
    raw = set(values)
    shapes = {normalize(v) for v in values}
    for value in ranges(app):
        if len(value) in lengths:
            raw.discard(value)
            shapes.discard(normalize(value))
    print("Helper count and bytes", len(values), sum(map(len, values)))
    print("Identical", sum(v not in raw for v in values), sum(len(v) for v in values if v not in raw))
    similar = [v for v in values if normalize(v) not in shapes]
    print("Same shape including identical", len(similar), sum(map(len, similar)), flush=True)


def bench(path):
    with ZipFile(path) as archive:
        app = archive.read("bae.exe")
        helper = archive.read("bae-aex-runner.exe")
    overlap(app, helper)
    settings = {zstd.CompressionParameter.compression_level: 19,
                zstd.CompressionParameter.window_log: 26}
    plain = zstd.compress(helper, options=settings)
    measure(helper, "Zstd standalone helper", plain, zstd.decompress)
    ref = zstd.ZstdDict(app, is_raw=True)
    packed = zstd.compress(helper, options=settings, zstd_dict=ref.as_undigested_dict)

    def restore(block):
        return zstd.decompress(block, zstd_dict=zstd.ZstdDict(app, is_raw=True))

    measure(helper, "Zstd helper with app as dictionary", packed, restore)
    print("Saved if the original app is available in memory", len(plain) - len(packed))


if __name__ == "__main__":
    bench(Path(sys.argv[1]))

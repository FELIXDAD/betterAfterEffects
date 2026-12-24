"""Offline data compression experiment on x64 release metadata only."""
import lzma
from pathlib import Path
import struct
import sys

import pefile

from codecs_bench import measure
from x86_compact import encode, decode
from x86_fields import planes, rows
from xz_pair import compress

RUNTIME = struct.Struct("<III")
WORD = struct.Struct("<I")
PTR = struct.Struct("<Q")


def describe(data):
    pe = pefile.PE(data=data, fast_load=True)
    reloc = pefile.DIRECTORY_ENTRY["IMAGE_DIRECTORY_ENTRY_BASERELOC"]
    pe.parse_data_directories(directories=[reloc])
    positions = []
    for block in pe.DIRECTORY_ENTRY_BASERELOC:
        section = pe.get_section_by_rva(block.struct.VirtualAddress)
        if section is None or section.Name.rstrip(b"\0") not in (b".rdata", b".data"):
            continue
        for e in block.entries:
            if e.type == pefile.RELOCATION_TYPE["IMAGE_REL_BASED_DIR64"]:
                positions.append(e.rva + section.PointerToRawData - section.VirtualAddress)
    if not positions or positions != sorted(set(positions)):
        raise ValueError("expected ordered, unique pointer locations")
    desc = pe.OPTIONAL_HEADER.DATA_DIRECTORY[pefile.DIRECTORY_ENTRY["IMAGE_DIRECTORY_ENTRY_EXCEPTION"]]
    if desc.Size % RUNTIME.size:
        raise ValueError("unexpected x64 exception table length")
    return (pe.OPTIONAL_HEADER.ImageBase, positions,
            pe.get_offset_from_rva(desc.VirtualAddress), desc.Size)


def rearrange(image):
    base, pointers, table, size = describe(image)
    data = bytearray(image)
    extras = bytearray()
    for p in pointers:
        value, = PTR.unpack_from(data, p)
        extras += WORD.pack(value - base)
        PTR.pack_into(data, p, 0)
    previous = 0
    records = bytearray()
    for start, end, unwind in RUNTIME.iter_unpack(image[table:table + size]):
        records += RUNTIME.pack((start - previous) & 0xffffffff, end - start, unwind)
        previous = end
    data[table:table + size] = planes(records, RUNTIME.size)
    print("Table rows", size // RUNTIME.size, "pointers", len(pointers), flush=True)
    return bytes(data + extras)


def restore(data):
    base, pointers, table, size = describe(bytes(data))
    tail = len(data) - WORD.size * len(pointers)
    for p, (offset,) in zip(pointers, WORD.iter_unpack(data[tail:])):
        PTR.pack_into(data, p, base + offset)
    raw = rows(data[table:table + size], RUNTIME.size)
    previous = 0
    for i, (gap, length, unwind) in enumerate(RUNTIME.iter_unpack(raw)):
        start = (previous + gap) & 0xffffffff
        previous = start + length
        RUNTIME.pack_into(data, table + RUNTIME.size * i, start, previous, unwind)
    del data[tail:]
    return data


def unpack(blob):
    return restore(decode(lzma.decompress(blob)))


if __name__ == "__main__":
    image = Path(sys.argv[1]).read_bytes()
    data = rearrange(image)
    if restore(bytearray(data)) != image:
        raise ValueError("table mismatch")
    frame = encode(data)
    measure(image, "XZ 9 + tables", lzma.compress(frame, preset=9), unpack)
    measure(image, "XZ 9e pb0 + tables", compress(frame), unpack)

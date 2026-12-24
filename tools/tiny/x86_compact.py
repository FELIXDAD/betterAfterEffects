"""Measure whether zero operand slots are cheaper to omit from the x64 stream."""
from compression import zstd
import lzma
import struct
import sys
from pathlib import Path

import iced_x86 as ix

from codecs_bench import measure
from x86_fields import unpack
from xz_pair import fields


def tail_size(decoder, instruction):
    if instruction.is_invalid or instruction.len == 1:
        return 0
    c = decoder.get_constant_offsets(instruction)
    end = instruction.len
    for offset, width in ((c.immediate_offset2, c.immediate_size2),
                          (c.immediate_offset, c.immediate_size),
                          (c.displacement_offset, c.displacement_size)):
        if width and offset + width == end:
            end = offset
    return instruction.len - end


def remove_slots(code):
    decoder = ix.Decoder(64, code)
    output = bytearray()
    prev = 0
    for ins in decoder:
        skip = tail_size(decoder, ins)
        if skip:
            end = decoder.position
            if any(code[end - skip:end]):
                raise ValueError("slot contains data")
            output.extend(code[prev:end - skip])
            prev = end
    output.extend(code[prev:])
    return bytes(output)


def add_slots(code):
    # This is a measurement on the fixed image. A truncated instruction or
    # operand-dependent encoding can change instruction boundaries on a
    # different image. Require an exact comparison before accepting a size.
    decoder = ix.Decoder(64, code + bytes(15))
    output = bytearray()
    prev = 0
    while decoder.position < len(code):
        ins = decoder.decode()
        skip = tail_size(decoder, ins)
        if skip:
            end = decoder.position - skip
            decoder.position = end
            output.extend(code[prev:end])
            output.extend(bytes(skip))
            prev = end
    output.extend(code[prev:])
    return bytes(output)


def encode(binary):
    split = fields(binary)
    section, length, n = struct.unpack_from("<IIB", split)
    index_end = 9 + 7 * n
    start = index_end + section + sum(v[3] for v in struct.iter_unpack("<BBBI", split[9:index_end]))
    body = bytes(split[start:start + length])
    packed = remove_slots(body)
    if add_slots(packed) != body:
        raise ValueError("not reversible on this image")
    print("Slots omitted", length - len(packed), flush=True)
    return struct.pack("<II", start, len(packed)) + split[:start] + packed + split[start + length:]


def decode(frame):
    start, length = struct.unpack_from("<II", frame)
    start += 8
    return unpack(frame[8:start] + add_slots(frame[start:start + length]) + frame[start + length:])


if __name__ == "__main__":
    binary = Path(sys.argv[1]).read_bytes()
    compact = encode(binary)
    measure(binary, "XZ 9 no slots", lzma.compress(compact, preset=9),
            lambda buf: decode(lzma.decompress(buf)))
    measure(binary, "Zstd 22 no slots", zstd.compress(compact, level=22),
            lambda buf: decode(zstd.decompress(buf)))

"""In-memory size experiment for the x64 Windows .text section."""
from compression import zstd
import lzma
from pathlib import Path
import struct
import sys

import iced_x86 as ix
import pefile

from codecs_bench import measure


# Keep the instruction lengths stable by zeroing constant fields. Their widths
# are implicit in the opcode and addressing mode, no per-instruction index.
FIELDS = struct.Struct("<7I")
CALL, BRANCH, RIP, DISPLACEMENT, LITERAL, SMALL = range(6)


def positions(code):
    decoder = ix.Decoder(64, code)
    for instruction in decoder:
        if instruction.is_invalid:
            continue
        offsets = decoder.get_constant_offsets(instruction)
        if offsets.has_displacement:
            width = offsets.displacement_size
            relative = instruction.is_ip_rel_memory_operand and width == 4
            yield (RIP if relative else DISPLACEMENT, instruction.ip + offsets.displacement_offset,
                   width, instruction.next_ip if relative else 0)
        if offsets.has_immediate:
            width = offsets.immediate_size
            stream = SMALL if width == 1 else LITERAL
            if instruction.op0_kind == ix.OpKind.NEAR_BRANCH64 and width == 4:
                stream = CALL if instruction.mnemonic == ix.Mnemonic.CALL else BRANCH
            yield (stream, instruction.ip + offsets.immediate_offset,
                   width, instruction.next_ip if stream in (CALL, BRANCH) else 0)
        if offsets.has_immediate2:
            yield SMALL, instruction.ip + offsets.immediate_offset2, offsets.immediate_size2, 0


def scatter(code):
    body = bytearray(code)
    streams = [bytearray() for _ in range(6)]
    for channel, pos, width, address in positions(code):
        value = code[pos:pos + width]
        if address:
            value = ((int.from_bytes(value, "little") + address) & 0xffffffff).to_bytes(4, "little")
        streams[channel].extend(value)
        body[pos:pos + width] = bytes(width)
    return FIELDS.pack(len(body), *map(len, streams)) + body + b"".join(streams)


def gather(data):
    size, *lengths = FIELDS.unpack_from(data)
    body = data[FIELDS.size:FIELDS.size + size]
    result = bytearray(body)
    offsets, pos = [], FIELDS.size + size
    for n in lengths:
        offsets.append(pos)
        pos += n
    ends = offsets[1:] + [pos]
    for channel, pos, width, address in positions(body):
        start = offsets[channel]
        value = data[start:start + width]
        if address:
            value = ((int.from_bytes(value, "little") - address) & 0xffffffff).to_bytes(4, "little")
        result[pos:pos + width] = value
        offsets[channel] += width
    if offsets != ends or ends[-1] != len(data):
        raise ValueError("stream length mismatch")
    return bytes(result)


def bench(exe):
    binary = exe.read_bytes()
    pe = pefile.PE(data=binary, fast_load=True)
    text = next(s for s in pe.sections if s.Name.rstrip(b"\0") == b".text")
    start = text.PointerToRawData
    end = start + text.SizeOfRawData
    parts = scatter(binary[start:end])
    frame = struct.pack("<II", start, len(parts)) + binary[:start] + parts + binary[end:]

    def restore(data):
        start, length = struct.unpack_from("<II", data)
        start += 8
        return data[8:start] + gather(data[start:start + length]) + data[start + length:]

    print("流长度", FIELDS.unpack_from(parts), flush=True)
    measure(binary, "XZ 9 ×6 流", lzma.compress(frame, preset=9),
            lambda data: restore(lzma.decompress(data)))
    measure(binary, "Zstd 22 ×6 流", zstd.compress(frame, level=22),
            lambda data: restore(zstd.decompress(data)))


if __name__ == "__main__":
    bench(Path(sys.argv[1]))

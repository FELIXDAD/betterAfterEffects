"""Size sweep for the six operand streams. Also test a lossless width split."""
from collections import defaultdict
from compression import zstd
import lzma
from pathlib import Path
import struct
import sys

import pefile

from codecs_bench import measure
from x86_streams import CALL, BRANCH, RIP, positions


def planes(data, width):
    return b"".join(data[j::width] for j in range(width))


def rows(data, width):
    out = bytearray(len(data))
    stride, rest = divmod(len(data), width)
    if rest:
        raise ValueError("partial column")
    for j in range(width):
        out[j::width] = data[j * stride:(j + 1) * stride]
    return out


def delta(data, width, inverse):
    buf = bytearray()
    last = 0
    mask = (1 << (width * 8)) - 1
    for i in range(0, len(data), width):
        value = int.from_bytes(data[i:i + width], "little")
        code = (value + last if inverse else value - last) & mask
        buf.extend(code.to_bytes(width, "little"))
        last = code if inverse else value
    return buf


def choose(data, width, channel):
    variants = [data]
    if width > 1:
        diff = delta(data, width, False)
        variants.extend([planes(data, width), diff, planes(diff, width)])
    sizes = [len(zstd.compress(v, level=16)) for v in variants]
    method = sizes.index(min(sizes))
    print("field", channel, width, len(data), *sizes, "method", method, flush=True)
    return method, variants[method]


def pack(data, start, length, transform=choose):
    code = data[start:start + length]
    skeleton = bytearray(code)
    streams = defaultdict(bytearray)
    for channel, i, width, base in positions(code):
        value = code[i:i + width]
        if channel in (CALL, BRANCH, RIP):
            value = ((int.from_bytes(value, "little") + base) & 0xffffffff).to_bytes(4, "little")
        streams[channel, width].extend(value)
        skeleton[i:i + width] = bytes(width)
    header = bytearray(struct.pack("<IIB", start, length, len(streams)))
    payload = bytearray()
    for (channel, width), raw in sorted(streams.items()):
        method, blob = transform(raw, width, channel)
        header.extend(struct.pack("<BBBI", channel, width, method, len(blob)))
        payload.extend(blob)
    return header + payload + data[:start] + skeleton + data[start + length:]


def unpack(data):
    start, length, count = struct.unpack_from("<IIB", data)
    cursor = 9 + 7 * count
    streams = {}
    offsets = defaultdict(int)
    for channel, width, method, n in struct.iter_unpack("<BBBI", data[9:cursor]):
        raw = data[cursor:cursor + n]
        if method & 1:
            raw = rows(raw, width)
        if method & 2:
            raw = delta(raw, width, True)
        streams[channel, width] = raw
        cursor += n
    body = bytearray(data[cursor:])
    for channel, i, width, base in positions(bytes(body[start:start + length])):
        key = channel, width
        pos = offsets[key]
        value = streams[key][pos:pos + width]
        if channel in (CALL, BRANCH, RIP):
            value = ((int.from_bytes(value, "little") - base) & 0xffffffff).to_bytes(4, "little")
        body[start + i:start + i + width] = value
        offsets[key] += width
    if any(offsets[key] != len(blob) for key, blob in streams.items()):
        raise ValueError("stream length mismatch")
    return body


def bench(path):
    data = path.read_bytes()
    image = pefile.PE(data=data, fast_load=True)
    text = next(s for s in image.sections if s.Name.startswith(b".text\0"))
    blob = pack(data, text.PointerToRawData, text.SizeOfRawData)
    measure(data, "XZ 9 分宽度", lzma.compress(blob, preset=9),
            lambda buf: unpack(lzma.decompress(buf)))
    measure(data, "Zstd 22 分宽度", zstd.compress(blob, level=22),
            lambda buf: unpack(zstd.decompress(buf)))


if __name__ == "__main__":
    bench(Path(sys.argv[1]))

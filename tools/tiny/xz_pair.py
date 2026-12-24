"""Offline size and materialization cost for app and helper, separate or joined."""
import lzma
import struct
import sys
from zipfile import ZipFile

import pefile

from codecs_bench import measure
from x86_fields import delta, pack, planes, unpack
from x86_streams import BRANCH, DISPLACEMENT


def transform(raw, width, channel):
    if channel == BRANCH:
        return 3, planes(delta(raw, width, False), width)
    if channel == DISPLACEMENT and width > 1:
        return 1, planes(raw, width)
    return 0, raw


def fields(data):
    image = pefile.PE(data=data, fast_load=True)
    section = next(s for s in image.sections if s.Name.startswith(b".text\0"))
    return pack(data, section.PointerToRawData, section.SizeOfRawData, transform)


def compress(data):
    return lzma.compress(data, filters=[{
        "id": lzma.FILTER_LZMA2, "preset": 9 | lzma.PRESET_EXTREME, "pb": 0
    }])


def separate(blob):
    return unpack(lzma.decompress(blob))


def together(blob):
    data = lzma.decompress(blob)
    n, = struct.unpack_from("<I", data)
    return unpack(data[4:4 + n]) + unpack(data[4 + n:])


def bench(archive):
    with ZipFile(archive) as z:
        a = z.read("bae.exe")
        b = z.read("bae-aex-runner.exe")
    primary, helper = fields(a), fields(b)
    x, y = compress(primary), compress(helper)
    measure(a, "XZ 9e pb0 App", x, separate)
    measure(b, "XZ 9e pb0 Helper", y, separate)
    z = compress(struct.pack("<I", len(primary)) + primary + helper)
    measure(a + b, "XZ 9e pb0 Both", z, together)
    print("Savings by joining", len(x) + len(y) - len(z))


if __name__ == "__main__":
    bench(sys.argv[1])

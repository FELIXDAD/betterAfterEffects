"""Offline size of a frequency-ranked vocabulary of x64 instruction shapes."""
from array import array
from collections import Counter
import lzma
from pathlib import Path
import struct
import sys

import iced_x86 as ix

from codecs_bench import measure
from pe_tables import rearrange, restore
from x86_fields import unpack
from xz_pair import fields

HEADER = struct.Struct("<IIIIB")
WORD = struct.Struct("<I")


def tokens(code):
    # Retain exact instruction bytes including all zeroed slots. Unlike
    # omission of slot bytes, reading the vocabulary requires no lookahead.
    positions = {}
    sequence = array("I")
    for ins in ix.Decoder(64, code):
        raw = code[ins.ip:ins.next_ip]
        sequence.append(positions.setdefault(raw, len(positions)))
    counts = Counter(sequence)
    order = sorted(range(len(positions)), key=lambda i: -counts[i])
    rank = {idx: k for k, idx in enumerate(order)}
    words = list(positions)
    lexicon = b"".join(bytes([len(words[i])]) + words[i] for i in order)
    print("Shapes, occurrences, vocabulary bytes", len(rank), len(sequence), len(lexicon),
          flush=True)
    return lexicon, array("I", (rank[i] for i in sequence))


def encode(ranks, single):
    # One byte for the most frequent ranks, two for the next band,
    # and a four-byte literal after an escape for the long tail.
    out = bytearray()
    limit = single + (255 - single) * 256
    for rank in ranks:
        if rank < single:
            out.append(rank)
        elif rank < limit:
            index = rank - single
            out.append(single + (index >> 8))
            out.append(index & 255)
        else:
            out.append(255)
            out += WORD.pack(rank)
    return out


def decode(frame):
    data = lzma.decompress(frame)
    prefix, length, size, n, single = HEADER.unpack_from(data)
    pos = HEADER.size + prefix
    table = []
    end = pos + size
    while pos < end:
        stop = pos + 1 + data[pos]
        table.append(data[pos + 1:stop])
        pos = stop
    if pos != end:
        raise ValueError("bad vocabulary boundary")
    end += n
    output = bytearray(data[HEADER.size:pos - size])
    while pos < end:
        rank = data[pos]
        pos += 1
        if rank == 255:
            rank, = WORD.unpack_from(data, pos)
            pos += WORD.size
        elif rank >= single:
            rank = single + ((rank - single) << 8) + data[pos]
            pos += 1
        output += table[rank]
    if pos != end or len(output) != prefix + length:
        raise ValueError("bad token sequence")
    output += data[end:]
    return restore(unpack(output))


def bench(image):
    split = fields(rearrange(image))
    section, length, count = struct.unpack_from("<IIB", split)
    offset = 9 + count * 7
    prefix = section + offset + sum(r[3] for r in struct.iter_unpack("<BBBI", split[9:offset]))
    lexicon, ranks = tokens(bytes(split[prefix:prefix + length]))
    for single in (64, 192, 240):
        codes = encode(ranks, single)
        header = HEADER.pack(prefix, length, len(lexicon), len(codes), single)
        raw = b"".join([header, split[:prefix], lexicon, codes, split[prefix + length:]])
        measure(image, f"XZ 9 vocabulary {single}", lzma.compress(raw, preset=9), decode)


if __name__ == "__main__":
    bench(Path(sys.argv[1]).read_bytes())

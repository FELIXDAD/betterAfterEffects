"""Price a fast block decoder on both the main program and independent shaders."""
from compression import zstd
from functools import partial
from pathlib import Path
import sys
from zipfile import ZipFile

import lz4.block

from codecs_bench import blocks, measure
from shaders_bench import ordinal, pack, records, restore


def bench(path):
    high = partial(lz4.block.compress, mode="high_compression", compression=12)
    decode = lz4.block.decompress
    with ZipFile(path) as archive:
        image = archive.read("bae.exe")
    for label, encode in [("LZ4", lz4.block.compress), ("LZ4 HC12", high)]:
        measure(image, label, encode(image), decode)
    blocks(image, "LZ4 HC12", high, decode)
    entries = records(path)
    bodies = sorted({v[32:] for v in entries.values()}, key=ordinal)
    for size in [0, 32768, 65536]:
        table = zstd.train_dict(bodies, size).dict_content if size else b""
        data = pack(entries, bodies, partial(high, dict=table), table)
        print("Shaders, dictionary bytes", size, flush=True)
        # Use the raw records as the denominator; include lengths and index.
        reference = b"".join(entries[key] for key in sorted(entries))

        def read(payload):
            out = restore(payload, lambda d: partial(decode, dict=d))
            if out.keys() != entries.keys():
                raise ValueError("different shader keys")
            return b"".join(out[key] for key in sorted(out))

        measure(reference, "LZ4 HC12 shader", data, read)


if __name__ == "__main__":
    bench(Path(sys.argv[1]))

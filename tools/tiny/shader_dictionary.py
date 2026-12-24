"""Independent shader frames, storing the shared dictionary compressed once."""
from compression import zstd
from pathlib import Path
import statistics
import sys
import time
import zlib

from blake3 import blake3

from shaders_bench import pack, records, restore


def bench(path):
    entries = records(path)
    bodies = sorted({record[32:] for record in entries.values()})
    for size in [16384, 65536, 112640, 262144, 524288, 1048576]:
        trained = zstd.train_dict(bodies, size)
        raw = trained.dict_content
        compressed = zstd.compress(raw, level=22)

        def encode(data):
            return zstd.compress(data, level=19, zstd_dict=trained.as_digested_dict)

        blob = pack(entries, bodies, encode, compressed)
        blob += blake3(blob).digest()
        opened = []
        elapsed = []
        for _ in range(3):
            start = time.perf_counter_ns()
            if blake3(blob[:-32]).digest() != blob[-32:]:
                raise ValueError("bad digest")

            def decoder(data):
                d = zstd.ZstdDict(zstd.decompress(data))
                opened.append((time.perf_counter_ns() - start) / 1e6)
                return lambda frame: zstd.decompress(frame, zstd_dict=d)

            result = restore(blob[:-32], decoder)
            elapsed.append((time.perf_counter_ns() - start) / 1e6)
            if result != entries:
                raise ValueError("shader mismatch")
            del result
        payload = zlib.compress(blob, level=9, wbits=-15)
        print(f"|{size}|{len(raw)}|{len(compressed)}|{len(blob)}|{len(payload)}|"
              f"{statistics.median(opened):.3f}|{statistics.median(elapsed):.3f}|", flush=True)


if __name__ == "__main__":
    bench(Path(sys.argv[1]))

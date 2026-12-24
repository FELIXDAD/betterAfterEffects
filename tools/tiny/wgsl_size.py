"""Locate WGSL sources in the read-only data of the matching Windows build."""
from collections import Counter
from compression import zstd
import lzma
from pathlib import Path
import subprocess
import sys
import zlib

import pefile


def kind(c):
    if c >= 128 or c in b"_." or chr(c).isalnum():
        return 1
    return 2 if c in b"<>!=+-*/%&|^~" else 0


def minimum(source):
    # Match the compile-time minifier's whitespace rule. A string only counts
    # if it is also present in the final image verbatim.
    output = bytearray()
    for line in source.split(b"\n"):
        parts = line.split(b"//")[0].split()
        if not parts:
            continue
        output += parts[0]
        for part in parts[1:]:
            if kind(output[-1]) and kind(output[-1]) == kind(part[0]):
                output.append(32)
            output += part
        output.append(10)
    return bytes(output)


def sources(data):
    found = {}
    sizes = Counter()
    names = subprocess.check_output(["git", "ls-files", "-z", "crates/**/*.wgsl"])
    for path in names.decode().split("\0"):
        if not path:
            continue
        source = Path(path).read_bytes().replace(b"\r\n", b"\n")
        for blob in [minimum(source), source, source.replace(b"\n", b"\r\n")]:
            pos = data.find(blob)
            if pos >= 0 and len(blob) >= 16:
                found.setdefault(pos, (len(blob), path.split("/")[1]))
    last = 0
    chunks = []
    for pos, (length, owner) in sorted(found.items()):
        if pos + length > last:
            chunks.append(data[max(pos, last):pos + length])
            sizes[owner] += len(chunks[-1])
        last = max(last, pos + length)
    print(sizes)
    return chunks


def measure(exe):
    pe = pefile.PE(str(exe), fast_load=True)
    rdata = next(s.get_data() for s in pe.sections if s.Name.startswith(b".rdata"))
    chunks = sources(rdata)
    data = b"".join(chunks)
    print("Ranges", len(chunks), "bytes", len(data))
    for name, encode, decode in [
        ("Zstd 19", lambda v: zstd.compress(v, level=19), zstd.decompress),
        ("XZ 6", lzma.compress, lzma.decompress),
        ("Deflate 9", lambda v: zlib.compress(v, 9), zlib.decompress),
    ]:
        encoded = encode(data)
        if decode(encoded) != data:
            raise ValueError(name)
        print(name, len(encoded))
    print("Independent Zstd 19", sum(len(zstd.compress(v, level=19)) for v in chunks))


if __name__ == "__main__":
    measure(Path(sys.argv[1]))

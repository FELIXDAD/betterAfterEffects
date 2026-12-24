"""How many ZIP bytes could a slower encoder still save outside the programs?"""
from pathlib import Path
import sys
from zipfile import ZipFile, ZIP_DEFLATED
import zlib

from zip_bench import compress


def bench(path):
    saved = 0
    with ZipFile(path) as archive:
        for f in archive.infolist():
            if f.is_dir() or f.filename.endswith(".exe"):
                continue
            if f.compress_type != ZIP_DEFLATED:
                raise ValueError("not Deflate")
            source = archive.read(f)
            frame = compress(source, "zopfli-5")
            if zlib.decompress(frame, wbits=-15) != source:
                raise ValueError("non-identical entry")
            print(f.filename, f.compress_size, len(frame))
            saved += max(0, f.compress_size - len(frame))
    print("Estimated ZIP bytes, best of both", path.stat().st_size - saved, "saved", saved)


if __name__ == "__main__":
    bench(Path(sys.argv[1]))

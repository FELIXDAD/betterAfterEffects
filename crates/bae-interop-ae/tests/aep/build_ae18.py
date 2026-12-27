"""ae18.aep.gz: t1 as AE 18.1 (2021) has a project, for the tests of files of an older After Effects.

    python3 crates/bae-interop-ae/tests/aep/build_ae18.py

What AE has added since is taken out, as in projects AE 18.1 did save (docs/reference/ae/aep-versions.md): the matte
layer (from then on the layer above), the stream of a replaced source, the colors of a source as AE 22 began to write
them, a bit of every marker. AE 26.2.1 opens it as one of an older version: untitled, "(converted)".
"""
import gzip
import os
import struct

HERE = os.path.dirname(os.path.abspath(__file__))
NEW_COLORS = (b"mcsp", b"Mcsp", b"ocsp", b"hdrm", b"pcms", b"PwCs", b"pdvc")


def chunks(data):
    at = 0
    while at + 8 <= len(data):
        size = struct.unpack(">I", data[at + 4 : at + 8])[0]
        yield data[at : at + 4], data[at + 8 : at + 8 + size]
        at += 8 + size + (size & 1)


def chunk(tag, data):
    return tag + struct.pack(">I", len(data)) + data + b"\0" * (len(data) & 1)


def older(data):
    out, before, new = [], None, False
    for tag, inside in chunks(data):
        kind = inside[:4] if tag == b"LIST" else None
        # The JSON after a mark goes with it.
        text, new = new and tag == b"Utf8", tag in NEW_COLORS
        if text or new or (kind == b"tdbs" and before == b"blsi") or tag in (b"fmpl", b"ppSn"):
            before = tag
            continue
        if tag == b"head":
            inside = bytes.fromhex("005d001a0b508416") + inside[8:]
        elif tag == b"svap":
            inside = bytes.fromhex("0b508416")
        elif tag == b"ldta":
            inside = inside[:160]
        elif tag == b"NmHd":
            inside = inside[:3] + bytes([inside[3] & ~4]) + inside[4:]
        elif kind and kind != b"btdk":
            inside = kind + older(inside[4:])
        out.append(chunk(tag, inside))
        before = tag
    return b"".join(out)


def main():
    with gzip.open(os.path.join(HERE, "t1.aep.gz")) as f:
        file = f.read()
    size = struct.unpack(">I", file[4:8])[0]
    body = file[8:12] + older(file[12 : 8 + size])
    with open(os.path.join(HERE, "ae18.aep.gz"), "wb") as f, gzip.GzipFile("", "wb", mtime=0, fileobj=f) as z:
        z.write(b"RIFX" + struct.pack(">I", len(body)) + body)


if __name__ == "__main__":
    main()

#!/usr/bin/env python3
"""Rough pixel difference of two uncompressed 8-bit RGBA TIFFs (AE's and BAE's
output of the same frame), on a grid of every `step`-th pixel.

    tiffdiff.py <a.tif> <b.tif> [step]

Prints the size, the mean absolute difference per channel (0–255), the largest
difference and the share of pixels whose RGB differs by more than 16.
"""
import struct
import sys


def read_tiff(path):
    d = open(path, "rb").read()
    e = "<" if d[:2] == b"II" else ">"
    off = struct.unpack(e + "I", d[4:8])[0]
    tags = {}
    for i in range(struct.unpack(e + "H", d[off:off + 2])[0]):
        tag, typ, cnt, val = struct.unpack(e + "HHI4s", d[off + 2 + 12 * i:off + 14 + 12 * i])
        fmt = {1: "B", 3: "H", 4: "I"}.get(typ)
        if not fmt:
            continue
        size = struct.calcsize(fmt) * cnt
        raw = val if size <= 4 else d[struct.unpack(e + "I", val)[0]:][:size]
        tags[tag] = list(struct.unpack(e + fmt * cnt, raw[:size]))
    if tags.get(259, [1])[0] != 1 or tags.get(258, [8])[0] != 8:
        raise SystemExit("%s: only uncompressed 8-bit TIFFs" % path)
    pixels = b"".join(d[o:o + c] for o, c in zip(tags[273], tags[279]))
    return tags[256][0], tags[257][0], tags.get(277, [1])[0], pixels


def main():
    step = int(sys.argv[3]) if len(sys.argv) > 3 else 3
    wa, ha, sa, pa = read_tiff(sys.argv[1])
    wb, hb, sb, pb = read_tiff(sys.argv[2])
    if (wa, ha) != (wb, hb):
        print("SIZE MISMATCH %dx%d vs %dx%d" % (wa, ha, wb, hb))
        return
    channels = min(sa, sb, 4)
    total, most, big, n = [0] * channels, 0, 0, 0
    for y in range(0, ha, step):
        for x in range(0, wa, step):
            ia, ib = (y * wa + x) * sa, (y * wb + x) * sb
            d = [abs(pa[ia + c] - pb[ib + c]) for c in range(channels)]
            for c in range(channels):
                total[c] += d[c]
            most = max(most, max(d))
            big += max(d[:3]) > 16
            n += 1
    print("size %dx%d mean_abs %s max %d rgb_over_16 %.2f%%"
          % (wa, ha, [round(t / n, 2) for t in total], most, 100.0 * big / n))


if __name__ == "__main__":
    main()

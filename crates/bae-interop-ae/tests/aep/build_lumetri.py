"""Puts into build_lumetri.jsx's project what no script can set: Lumetri Color's curves, wheels and HSL key.
After Effects then saves it again (tools/ae/aep_resave), so that lumetri.aep is as it writes it.

    build_lumetri.py <the script's project> <own .cube file's path> <out.aep>
"""
import struct
import sys

LAYERS = 15


class Chunk:
    def __init__(self, tag, kind, kids, data):
        self.tag, self.kind, self.kids, self.data = tag, kind, kids, data


def parse(data, at, end):
    out = []
    while at + 8 <= end:
        tag, size = data[at : at + 4], struct.unpack(">I", data[at + 4 : at + 8])[0]
        first, last = at + 8, at + 8 + size
        # `btdk` is a text's own data, not chunks.
        if tag == b"LIST" and data[first : first + 4] != b"btdk":
            out.append(Chunk(tag, data[first : first + 4], parse(data, first + 4, last), None))
        else:
            out.append(Chunk(tag, None, None, data[first:last]))
        at = last + (size & 1)
    return out


def written(chunk):
    data = chunk.data if chunk.kids is None else chunk.kind + b"".join(map(written, chunk.kids))
    return chunk.tag + struct.pack(">I", len(data)) + data + b"\0" * (len(data) & 1)


def effects(kids, match_name=b"ADBE Lumetri"):
    """The effects of that kind, in the file's order."""
    name, out = None, []
    for kid in kids:
        if kid.tag == b"tdmn":
            name = kid.data.split(b"\0")[0]
        elif kid.kids is not None:
            if kid.kind == b"sspc" and name == match_name:
                out.append(kid)
            out += effects(kid.kids, match_name)
    return out


def data_of(effect, number, match_name=b"ADBE Lumetri"):
    """The chunk with the data of a custom parameter (its last key's)."""
    on = False
    for kid in next(k for k in effect.kids if k.kind == b"tdgp").kids:
        if kid.tag == b"tdmn":
            on = kid.data.split(b"\0")[0] == b"%s-%04d" % (match_name, number)
        elif on:
            lists = [kid] + [k for k in kid.kids if k.kids is not None]
            found = [d for l in lists if l.kind == b"aRbs" for d in l.kids if d.tag == b"aRbp"]
            if found:
                return found[-1]
    raise SystemExit(f"no data of {number}")


def curve(effect, number, channel, points):
    chunk, at = data_of(effect, number), 520 * channel
    new = struct.pack("<I", len(points)) + b"".join(struct.pack("<2d", *p) for p in points)
    chunk.data = chunk.data[: at + 4] + new + chunk.data[at + 4 + len(new) :]


def numbers(effect, number, at, values):
    chunk, new = data_of(effect, number), struct.pack(f"<{len(values)}d", *values)
    chunk.data = chunk.data[:at] + new + chunk.data[at + len(new) :]


def opened(path):
    data = open(path, "rb").read()
    return data, parse(data, 12, 8 + struct.unpack(">I", data[4:8])[0])


def save(path, data, top):
    size, body = struct.unpack(">I", data[4:8])[0], data[8:12] + b"".join(map(written, top))
    after = data[8 + size + (size & 1) :]
    open(path, "wb").write(data[:4] + struct.pack(">I", len(body)) + body + after)


def main():
    source, cube, out = sys.argv[1:]
    data, top = opened(source)
    fx = effects(top)[-LAYERS:]
    curve(fx[1], 39, 0, [(0, 0.05), (0.4, 0.6), (1, 0.95)])
    curve(fx[1], 39, 1, [(0, 0), (0.5, 0.72), (1, 1)])
    curve(fx[2], 42, 0, [(0.1, 0.5), (0.333, 0.75), (0.667, 0.5)])
    curve(fx[2], 106, 0, [(0.05, 0.5), (0.2, 0.6)])
    curve(fx[2], 108, 0, [(0.1, 0.4)])
    curve(fx[3], 110, 0, [(0.1, 0.5), (0.5, 0.9), (0.9, 0.2)])
    curve(fx[3], 112, 0, [(0.2, 0.6), (0.7, 0.4)])
    numbers(fx[4], 47, 0, [120, 0.7, 0.25, 0, 0.5, 0.5, 300, 0.4, 0.1])
    numbers(fx[5], 32, 0, [200, 0.25, 40, 0.5])
    numbers(fx[7], 85, 5 * 24, [240, 0.5, 0.4])
    numbers(fx[8], 85, 4 * 24, [240, 0.5, 0.4])
    path = (cube + "\0").encode("utf-16-le")
    data_of(fx[11], 4).data = path
    data_of(fx[12], 24).data = path
    save(out, data, top)


if __name__ == "__main__":
    main()

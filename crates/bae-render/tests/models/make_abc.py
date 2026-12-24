"""Writes the small Alembic files of the tests from nothing (CC0), as Ogawa has them.

    python3 make_abc.py <folder>            the files of the tests
    python3 make_abc.py big <file> [faces]  a wave of a million faces whose every point moves, 24 samples

A file is a tree of groups (lists of places) and blocks of data. Only what the tests need is written.
"""
import math
import os
import struct
import sys

DATA = 1 << 63
POD = {"bool": 0, "i8": 2, "i32": 6, "u32": 5, "u8": 1, "f32": 10, "f64": 11}
FORM = {"bool": "B", "i8": "b", "i32": "i", "u32": "I", "u8": "B", "f32": "f", "f64": "d"}


class File:
    def __init__(self, path, samplings):
        """samplings: (seconds from round to round, times) each; the first is always one sample at 0."""
        self.f = open(path, "wb")
        self.f.write(b"Ogawa\xff\x00\x01" + bytes(8))
        self.samplings = [(1.0, [0.0])] + samplings

    def data(self, *parts):
        size = sum(len(p) for p in parts)
        if size == 0:
            return DATA
        at = self.f.tell()
        self.f.write(struct.pack("<Q", size))
        for p in parts:
            self.f.write(p)
        return at | DATA

    def group(self, children):
        if not children:
            return 0
        at = self.f.tell()
        self.f.write(struct.pack(f"<Q{len(children)}Q", len(children), *children))
        return at

    def sample(self, kind, values):
        raw = values if isinstance(values, (bytes, bytearray, memoryview)) else struct.pack(f"<{len(values)}{FORM[kind]}", *values)
        return self.data(bytes(16), raw) if len(raw) else DATA

    def properties(self, props):
        """props: name -> (about, None, dict) for a compound, (about, 'scalar'|'array', pod, wide, sampling, [samples])."""
        places, head = [], b""
        for name, p in props.items():
            about = p[0].encode()
            if p[1] is None:
                places.append(self.properties(p[2]))
                head += struct.pack("<I", 2 << 2 | 0xFF << 20) + struct.pack("<I", len(name)) + name.encode() + struct.pack("<I", len(about)) + about
                continue
            _, kind, pod, wide, sampling, samples = p
            count, still = len(samples), all(s is samples[0] for s in samples)
            kept = samples[:1] if still else samples
            children = []
            for s in kept:
                children.append(self.sample(pod, s))
                if kind == "array":
                    children.append(DATA)
            places.append(self.group(children))
            bits = (1 if kind == "scalar" else 2) | 2 << 2 | POD[pod] << 4 | 0x100 | 0x400 | wide << 12 | 0xFF << 20 | (0x800 if still else 0)
            head += struct.pack("<III", bits, count, sampling) + struct.pack("<I", len(name)) + name.encode() + struct.pack("<I", len(about)) + about
        places.append(self.data(head))
        return self.group(places)

    def object(self, props, children):
        """children: (name, about, place)."""
        head = b"".join(struct.pack("<I", len(n)) + n.encode() + b"\xff" + struct.pack("<I", len(a)) + a.encode() for n, a, _ in children)
        return self.group([self.properties(props)] + [p for *_, p in children] + [self.data(head, bytes(32))])

    def close(self, top):
        times = b"".join(struct.pack("<IdI", 1, cycle, len(t)) + struct.pack(f"<{len(t)}d", *t) for cycle, t in self.samplings)
        root = self.group([self.data(struct.pack("<i", 0)), self.data(struct.pack("<i", 10803)), top, self.data(b"_ai_Application=BAE tests"), self.data(times), DATA])
        self.f.seek(8)
        self.f.write(struct.pack("<Q", root))
        self.f.close()


XFORM, MESH, SUBD, SET = ("schema=AbcGeom_%s;schemaBaseType=AbcGeom_GeomBase_v1" % s for s in ("Xform_v3", "PolyMesh_v1", "SubD_v1", "FaceSet_v1"))
LISTED = sys.float_info.max / 32


def param(scope, what):
    return f"arrayExtent=1;geoScope={scope};interpretation={what};isGeomParam=true"


def xform(file, ops, samples, sampling, children, visible=None):
    props = {".xform": (XFORM, None, {".inherits": ("", "scalar", "bool", 1, 0, [[1]]), ".ops": ("", "scalar", "u8", len(ops), 0, [ops]), ".vals": ("", "scalar", "f64", len(samples[0]), sampling, samples)})}
    if visible:
        props["visible"] = ("", "scalar", "i8", 1, sampling, visible)
    return file.object(props, children)


def mesh(file, points, sampling, faces, more={}, sets=(), subd=False):
    """faces: lists of points, the outside seen counter-clockwise (Alembic has them the other way round)."""
    turned = [i for f in faces for i in reversed(f)]
    geom = {"P": ("geoScope=vtx;interpretation=point", "array", "f32", 3, sampling, points), ".faceIndices": ("", "array", "i32", 1, 0, [turned]), ".faceCounts": ("", "array", "i32", 1, 0, [[len(f) for f in faces]]), **more}
    kids = [(n, SET, file.object({".faceset": (SET, None, {".faces": ("", "array", "i32", 1, 0, [f])})}, [])) for n, f in sets]
    return file.object({".geom": (SUBD if subd else MESH, None, geom)}, kids)


CUBE = [(x, y, z) for z in (-1, 1) for y in (-1, 1) for x in (-1, 1)]
SIDES = [[5, 1, 3, 7], [0, 4, 6, 2], [6, 7, 3, 2], [0, 1, 5, 4], [4, 5, 7, 6], [1, 0, 2, 3]]  # +x -x +y -y +z -z
flat = lambda pts: [float(c) for p in pts for c in p]


def main(folder):
    os.makedirs(folder, exist_ok=True)
    out = lambda n: os.path.join(folder, n + ".abc")
    # A cube that moves 4 to the right in a second; samples at even times, or listed at 0, 0.1 and 1.
    for name, sampling, xs in (("moves", (0.25, [0.0]), [0, 1, 2, 3, 4]), ("moves_listed", (LISTED, [0.0, 0.1, 1.0]), [0, 0.4, 4]), ("moves_rounds", (0.5, [0.0, 0.1]), [0, 0.4, 2, 2.4, 4])):
        f = File(out(name), [sampling])
        box = mesh(f, [flat(CUBE)], 0, SIDES, sets=(("Right", [0]), ("Rest", [1, 2, 3, 4, 5])))
        f.close(f.object({}, [("Box", XFORM, xform(f, [0x10], [[float(x), 0.0, 0.0] for x in xs], 1, [("BoxShape", MESH, box)]))]))
    # Every point moves (it grows from 1 to 3), as a subdivision surface, no normals; hidden in the second half.
    f = File(out("grows_and_hides"), [(0.25, [0.0])])
    ball = mesh(f, [flat([(x * s, y * s, z * s) for x, y, z in CUBE]) for s in (1, 1.5, 2, 2.5, 3)], 1, SIDES, subd=True)
    f.close(f.object({}, [("Box", XFORM, xform(f, [0x10, 0x00, 0x60], [[1.0, 0, 0, 2.0, 1, 1, 0.0]] * 5, 1, [("BoxShape", SUBD, ball)], visible=[[-1], [-1], [-1], [0], [0]]))]))
    # A texture coordinate and a colour per corner and per face, normals per point.
    f = File(out("parameters"), [(1 / 24, [0.0])])
    square = [(0.0, 1.0), (0.0, 0.0), (1.0, 0.0), (1.0, 1.0)]
    more = {
        "uv": (param("fvr", "vector"), "array", "f32", 2, 0, [[c for _ in SIDES for uv in square for c in uv]]),
        "N": (param("vtx", "normal"), "array", "f32", 3, 0, [[c / math.sqrt(3) for p in CUBE for c in p]]),
        ".arbGeomParams": ("", None, {"Cd": (param("uni", "rgb"), "array", "f32", 3, 0, [[1.0, 0, 0, 0, 1.0, 0, 0, 0, 1.0, 1.0, 1.0, 0, 0, 1.0, 1.0, 1.0, 0, 1.0]])}),
    }
    f.close(f.object({}, [("BoxShape", MESH, mesh(f, [flat(CUBE)], 0, SIDES, more))]))


def big(path, faces=1_000_000, samples=24):
    from array import array

    n = round(math.sqrt(faces))
    f = File(path, [(1 / 24, [0.0])])
    line = [i / n for i in range(n + 1)]
    points = []
    for s in range(samples):
        wave = [0.05 * math.sin(20 * x + s * math.pi / 12) for x in line]
        a = array("f")
        for y in line:
            for x, w in zip(line, wave):
                a.append(x); a.append(w + y * 0.1); a.append(y)
        points.append(f.sample("f32", a.tobytes()))
    turned = array("i", (v for j in range(n) for i in range(n) for v in (j * (n + 1) + i, j * (n + 1) + i + 1, (j + 1) * (n + 1) + i + 1, (j + 1) * (n + 1) + i)))
    keep, f.sample = f.sample, lambda kind, values: values if isinstance(values, int) else keep(kind, values)
    geom = {"P": ("geoScope=vtx;interpretation=point", "array", "f32", 3, 1, points), ".faceIndices": ("", "array", "i32", 1, 0, [turned.tobytes()]), ".faceCounts": ("", "array", "i32", 1, 0, [array("i", [4] * (n * n)).tobytes()])}
    f.close(f.object({}, [("Wave", MESH, f.object({".geom": (MESH, None, geom)}, []))]))


if __name__ == "__main__":
    big(sys.argv[2], *map(int, sys.argv[3:])) if sys.argv[1] == "big" else main(sys.argv[1])

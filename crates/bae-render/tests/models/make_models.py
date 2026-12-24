"""Writes the small FBX models of the tests: binary FBX 7.4, made here from nothing (CC0).

    python3 make_models.py folder
"""

import math
import os
import json
import struct
import sys
import zlib

TICK = 46186158000  # FBX time units in a second


class Node:
    def __init__(self, name, *props, kids=()):
        self.name, self.props, self.kids = name, props, list(kids)

    def add(self, *kids):
        self.kids += kids
        return self


class F(float):
    """A double."""


def prop(p):
    if isinstance(p, bool):
        return b"C" + struct.pack("<?", p)
    if isinstance(p, F) or isinstance(p, float):
        return b"D" + struct.pack("<d", p)
    if isinstance(p, int):
        return (b"I" + struct.pack("<i", p)) if -(2**31) <= p < 2**31 else (b"L" + struct.pack("<q", p))
    if isinstance(p, bytes):
        return b"R" + struct.pack("<I", len(p)) + p
    if isinstance(p, str):
        b = p.encode()
        return b"S" + struct.pack("<I", len(b)) + b
    kind, values = p  # An array: ("d", [...])
    raw = struct.pack(f"<{len(values)}{ {'d': 'd', 'f': 'f', 'i': 'i', 'l': 'q'}[kind]}", *values)
    packed = zlib.compress(raw)
    if len(packed) < len(raw):
        return kind.encode() + struct.pack("<III", len(values), 1, len(packed)) + packed
    return kind.encode() + struct.pack("<III", len(values), 0, len(raw)) + raw


class I64(int):
    pass


def props_of(node):
    out = b""
    for p in node.props:
        out += b"L" + struct.pack("<q", p) if isinstance(p, I64) else prop(p)
    return out


def record(node, at):
    """The bytes of `node` that begin at `at` in the file."""
    name, props = node.name.encode(), props_of(node)
    head = 13 + len(name)
    inside, here = b"", at + head + len(props)
    for kid in node.kids:
        b = record(kid, here + len(inside))
        inside += b
    if node.kids:
        inside += b"\0" * 13
    return struct.pack("<IIIB", here + len(inside), len(node.props), len(props), len(name)) + name + props + inside


def write(path, nodes):
    out = b"Kaydara FBX Binary  \0\x1a\0" + struct.pack("<I", 7400)
    for n in nodes:
        out += record(n, len(out))
    out += b"\0" * 13
    out += bytes.fromhex("fabcab09d0c8d466b176fb831cf7267e") + b"\0" * 4
    out += b"\0" * (16 - len(out) % 16)
    out += struct.pack("<I", 7400) + b"\0" * 120 + bytes.fromhex("f85a8c6adef5d97eece90ce3758f290b")
    with open(path, "wb") as f:
        f.write(out)


def P(name, kind, sub, flags, *values):
    return Node("P", name, kind, sub, flags, *values)


def props70(*ps):
    return Node("Properties70", kids=ps)


class Scene:
    def __init__(self, unit=1.0, up=1):
        self.objects, self.links, self.next = [], [], 1000
        # Y up and z to the viewer, or z up and -y to the viewer.
        axes = {1: (1, 1, 2, 1, 0, 1), 2: (2, 1, 1, -1, 0, 1)}[up]
        names = ("UpAxis", "UpAxisSign", "FrontAxis", "FrontAxisSign", "CoordAxis", "CoordAxisSign")
        self.settings = Node("GlobalSettings").add(
            Node("Version", 1000),
            props70(*[P(n, "int", "Integer", "", v) for n, v in zip(names, axes)],
                    P("OriginalUpAxis", "int", "Integer", "", -1), P("OriginalUpAxisSign", "int", "Integer", "", 1),
                    P("UnitScaleFactor", "double", "Number", "", F(unit)),
                    P("OriginalUnitScaleFactor", "double", "Number", "", F(unit)),
                    P("TimeMode", "enum", "", "", 11), P("TimeSpanStart", "KTime", "Time", "", I64(0)),
                    P("TimeSpanStop", "KTime", "Time", "", I64(2 * TICK)), P("CustomFrameRate", "double", "Number", "", F(24.0))))

    def new(self, kind, name, cls, sub, *kids):
        self.next += 1
        self.objects.append(Node(kind, I64(self.next), f"{name}\0\x01{cls}", sub, kids=kids))
        return self.next

    def link(self, child, parent=0, to=None):
        self.links.append(Node("C", "OO" if to is None else "OP", I64(child), I64(parent), *([] if to is None else [to])))
        return child

    def model(self, name, parent=0, kind="Mesh", at=(0, 0, 0), turn=(0, 0, 0), scale=(1, 1, 1), more=()):
        m = self.new("Model", name, "Model", kind, Node("Version", 232), props70(
            P("Lcl Translation", "Lcl Translation", "", "A", *map(F, at)), P("Lcl Rotation", "Lcl Rotation", "", "A", *map(F, turn)),
            P("Lcl Scaling", "Lcl Scaling", "", "A", *map(F, scale)), *more), Node("Shading", True), Node("Culling", "CullingOff"))
        return self.link(m, parent)

    def mesh(self, model, points, faces, normals=None, uvs=None, materials=None, colors=None, uv2=None, smooth=None):
        flat = [c for p in points for c in p]
        index = [v if k < len(f) - 1 else -v - 1 for f in faces for k, v in enumerate(f)]
        kids = [Node("Vertices", ("d", flat)), Node("PolygonVertexIndex", ("i", index)), Node("GeometryVersion", 124)]
        layer, more = Node("Layer", 0).add(Node("Version", 100)), []

        def element(kind, value, mapping, ref, data, at=0):
            e = Node(kind, at).add(Node("Version", 101), Node("Name", kind + str(at)), Node("MappingInformationType", mapping),
                                   Node("ReferenceInformationType", ref), Node(value, data))
            use = Node("LayerElement").add(Node("Type", kind), Node("TypedIndex", at))
            (layer.add(use) if at == 0 else more.append(Node("Layer", at).add(Node("Version", 100), use)))
            kids.append(e)

        if normals:
            element("LayerElementNormal", "Normals", "ByPolygonVertex", "Direct", ("d", [c for n in normals for c in n]))
        if smooth is not None:
            element("LayerElementSmoothing", "Smoothing", "ByPolygon", "Direct", ("i", smooth))
        if uvs:
            element("LayerElementUV", "UV", "ByPolygonVertex", "Direct", ("d", [c for u in uvs for c in u]))
        if uv2:
            element("LayerElementUV", "UV", "ByPolygonVertex", "Direct", ("d", [c for u in uv2 for c in u]), at=1)
        if colors:
            element("LayerElementColor", "Colors", "ByPolygonVertex", "Direct", ("d", [c for u in colors for c in u]))
        element("LayerElementMaterial", "Materials", "ByPolygon" if materials else "AllSame", "IndexToDirect", ("i", materials or [0]))
        g = self.new("Geometry", "", "Geometry", "Mesh", *kids, layer, *more)
        return self.link(g, model)

    def material(self, model, name, color, shading="phong", more=()):
        usual = [P("DiffuseColor", "Color", "", "A", *map(F, color)), P("DiffuseFactor", "Number", "", "A", F(1.0)),
                 P("SpecularColor", "Color", "", "A", F(0.2), F(0.2), F(0.2)), P("Shininess", "Number", "", "A", F(20.0))]
        given = [p.props[0] for p in more]
        m = self.new("Material", name, "Material", "", Node("Version", 102), Node("ShadingModel", shading), Node("MultiLayer", 0),
                     props70(*[p for p in usual if p.props[0] not in given], *more))
        return self.link(m, model)

    def texture(self, material, file, content=None, slot="DiffuseColor"):
        kids = [Node("Type", "Clip"), props70(P("Path", "KString", "XRefUrl", "", file)), Node("UseMipMap", 0), Node("Filename", file), Node("RelativeFilename", file)]
        v = self.new("Video", "pic", "Video", "Clip", *kids, *([Node("Content", content)] if content else []))
        t = self.new("Texture", "pic", "Texture", "", Node("Type", "TextureVideoClip"), Node("Version", 202), Node("FileName", file), Node("RelativeFilename", file))
        self.link(v, t)
        return self.link(t, material, slot)

    def clip(self, name, seconds, moves):
        """`moves`: (object, property, {axis: [(second, value), ...]})."""
        s = self.new("AnimationStack", name, "AnimStack", "", props70(*[P(n, "KTime", "Time", "", I64(int(t * TICK)))
                                                                         for n, t in (("LocalStart", 0), ("LocalStop", seconds), ("ReferenceStart", 0), ("ReferenceStop", seconds))]))
        layer = self.link(self.new("AnimationLayer", "Base", "AnimLayer", ""), s)
        for target, what, axes in moves:
            node = self.link(self.new("AnimationCurveNode", {"Lcl Translation": "T", "Lcl Rotation": "R", "Lcl Scaling": "S"}.get(what, what), "AnimCurveNode", "",
                                      props70(*[P(f"d|{a}", "Number", "", "A", F(k[0][1])) for a, k in axes.items()])), layer)
            self.link(node, target, what)
            for a, keys in axes.items():
                c = self.new("AnimationCurve", "", "AnimCurve", "", Node("Default", F(keys[0][1])), Node("KeyVer", 4008),
                             Node("KeyTime", ("l", [int(t * TICK) for t, _ in keys])), Node("KeyValueFloat", ("f", [v for _, v in keys])),
                             Node("KeyAttrFlags", ("i", [4])), Node("KeyAttrDataFloat", ("f", [0.0] * 4)), Node("KeyAttrRefCount", ("i", [len(keys)])))
                self.link(c, node, f"d|{a}")
        return s

    def save(self, path):
        count = {}
        for o in self.objects:
            count[o.name] = count.get(o.name, 0) + 1
        defs = Node("Definitions").add(Node("Version", 100), Node("Count", sum(count.values()) + 1), Node("ObjectType", "GlobalSettings").add(Node("Count", 1)),
                                       *[Node("ObjectType", k).add(Node("Count", n)) for k, n in count.items()])
        header = Node("FBXHeaderExtension").add(Node("FBXHeaderVersion", 1003), Node("FBXVersion", 7400), Node("EncryptionType", 0), Node("Creator", "BAE tests"))
        docs = Node("Documents").add(Node("Count", 1), Node("Document", I64(99), "", "Scene").add(Node("RootNode", I64(0))))
        write(path, [header, Node("FileId", bytes.fromhex("28b32aebb624ccc2bfc8b02aa92bfcf1")), Node("CreationTime", "1970-01-01 10:00:00:000"),
                     Node("Creator", "BAE tests"), self.settings, docs, Node("References"), defs, Node("Objects", kids=self.objects), Node("Connections", kids=self.links)])


def box(x, y, z, at=(0, 0, 0)):
    """Points, faces (outwards) and per-corner normals of a box with those sides."""
    a, b, c = x / 2, y / 2, z / 2
    pts = [(at[0] + (a if k & 1 else -a), at[1] + (b if k & 2 else -b), at[2] + (c if k & 4 else -c)) for k in range(8)]
    faces = [[1, 3, 7, 5], [0, 4, 6, 2], [2, 6, 7, 3], [0, 1, 5, 4], [4, 5, 7, 6], [0, 2, 3, 1]]  # +x -x +y -y +z -z
    dirs = [(1, 0, 0), (-1, 0, 0), (0, 1, 0), (0, -1, 0), (0, 0, 1), (0, 0, -1)]
    return pts, faces, [d for d in dirs for _ in range(4)]


COLORS = [(1, 0, 0), (0, 1, 1), (0, 1, 0), (1, 0, 1), (0.1, 0.2, 1), (1, 1, 0)]
SQUARE = [(0, 0), (1, 0), (1, 1), (0, 1)]


def ball(around, up):
    """A ball of radius 1: points, faces, a normal per corner."""
    ring = lambda j: [(math.cos(math.pi * (j / up - 0.5)) * math.sin(2 * math.pi * i / around), math.sin(math.pi * (j / up - 0.5)),
                       math.cos(math.pi * (j / up - 0.5)) * math.cos(2 * math.pi * i / around)) for i in range(around)]
    pts = [p for j in range(1, up) for p in ring(j)] + [(0, -1, 0), (0, 1, 0)]
    at = lambda i, j: (j - 1) * around + i % around
    low, high = len(pts) - 2, len(pts) - 1
    faces = [[at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)] for j in range(1, up - 1) for i in range(around)]
    faces += [[low, at(i + 1, 1), at(i, 1)] for i in range(around)] + [[high, at(i, up - 1), at(i + 1, up - 1)] for i in range(around)]
    return pts, faces, [pts[v] for f in faces for v in f]


def painted(s, m, sides=(2, 1, 3), at=(0, 0, 0)):
    """A box with a colour for every side."""
    pts, faces, normals = box(*sides, at)
    s.mesh(m, pts, faces, normals, SQUARE * 6, materials=list(range(6)))
    for k, c in enumerate(COLORS):
        s.material(m, f"side{k}", c, "lambert")


def glb(path, sides, at=(0, 0, 0)):
    """The box of `painted` as glTF."""
    pts, faces, normals = box(*sides, at)
    data, views, accessors, prims = b"", [], [], []

    def put(kind, comp, raw, count, more={}):
        nonlocal data
        views.append({"buffer": 0, "byteOffset": len(data), "byteLength": len(raw)})
        data += raw + b"\0" * (-len(raw) % 4)
        accessors.append({"bufferView": len(views) - 1, "componentType": comp, "count": count, "type": kind, **more})
        return len(accessors) - 1

    for k, f in enumerate(faces):
        corner = [pts[v] for v in f]
        low, high = [min(c[i] for c in corner) for i in range(3)], [max(c[i] for c in corner) for i in range(3)]
        prims.append({"attributes": {
            "POSITION": put("VEC3", 5126, b"".join(struct.pack("<3f", *c) for c in corner), 4, {"min": low, "max": high}),
            "NORMAL": put("VEC3", 5126, b"".join(struct.pack("<3f", *normals[4 * k + i]) for i in range(4)), 4),
            "TEXCOORD_0": put("VEC2", 5126, b"".join(struct.pack("<2f", u, 1 - v) for u, v in SQUARE), 4)},
            "indices": put("SCALAR", 5123, struct.pack("<6H", 0, 1, 2, 0, 2, 3), 6), "material": k})
    doc = {"asset": {"version": "2.0", "generator": "BAE tests"}, "scene": 0, "scenes": [{"nodes": [0]}], "nodes": [{"name": "Box", "mesh": 0}],
           "meshes": [{"primitives": prims}], "bufferViews": views, "accessors": accessors, "buffers": [{"byteLength": len(data)}],
           "materials": [{"name": f"side{k}", "pbrMetallicRoughness": {"baseColorFactor": [*c, 1], "metallicFactor": 0, "roughnessFactor": 0.8}} for k, c in enumerate(COLORS)]}
    text = json.dumps(doc, separators=(",", ":")).encode()
    text += b" " * (-len(text) % 4)
    with open(path, "wb") as f:
        f.write(struct.pack("<III", 0x46546C67, 2, 28 + len(text) + len(data)) + struct.pack("<II", len(text), 0x4E4F534A) + text + struct.pack("<II", len(data), 0x004E4942) + data)


def glb_doc(path, doc, streams):
    """A GLB of `doc` and its streams: (values, kind, component, target)."""
    data, views, accessors = b"", [], []
    for values, kind, comp in streams:
        n = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4, "MAT4": 16}[kind]
        raw = struct.pack(f"<{len(values)}{ {5126: 'f', 5123: 'H', 5121: 'B'}[comp]}", *values)
        views.append({"buffer": 0, "byteOffset": len(data), "byteLength": len(raw)})
        a = {"bufferView": len(views) - 1, "componentType": comp, "type": kind, "count": len(values) // n}
        if comp == 5126 and n in (1, 3):
            a.update({"min": [min(values[k::n]) for k in range(n)], "max": [max(values[k::n]) for k in range(n)]})
        accessors.append(a)
        data += raw + b"\0" * (-len(raw) % 4)
    doc = {"asset": {"version": "2.0"}, "scene": 0, **doc, "buffers": [{"byteLength": len(data)}], "bufferViews": views, "accessors": accessors}
    text = json.dumps(doc).encode()
    text += b" " * (-len(text) % 4)
    with open(path, "wb") as f:
        f.write(struct.pack("<4sII", b"glTF", 2, 28 + len(text) + len(data)) + struct.pack("<I4s", len(text), b"JSON") + text + struct.pack("<I4s", len(data), b"BIN\0") + data)


def turned(degrees):
    return [0.0, 0.0, math.sin(math.radians(degrees) / 2), math.cos(math.radians(degrees) / 2)]


POST = [p for k in range(9) for p in [(-0.5, k * 0.5, -0.5), (0.5, k * 0.5, -0.5), (0.5, k * 0.5, 0.5), (-0.5, k * 0.5, 0.5)]]
POST_FACES = [[4 * k + (i + 1) % 4, 4 * k + i, 4 * k + 4 + i, 4 * k + 4 + (i + 1) % 4] for k in range(8) for i in range(4)] + [[0, 1, 2, 3], [35, 34, 33, 32]]


def upper(k):
    """How much the upper bone pulls point `k` of the post."""
    return min(max((k // 4 * 0.5 - 1.5) / 1.0, 0.0), 1.0)


def glb_post(path, rest):
    """The post of skin.fbx as glTF, a hundredth in size (metres), its upper bone at `rest` degrees."""
    m = lambda y: [1.0, 0, 0, 0, 0, 1.0, 0, 0, 0, 0, 1.0, 0, 0, y, 0, 1.0]
    tri = [i for f in POST_FACES for i in (f[0], f[1], f[2], f[0], f[2], f[3])]
    glb_doc(path, {
        "scenes": [{"nodes": [0, 1]}],
        "nodes": [{"mesh": 0, "skin": 0, "name": "Post"}, {"name": "Low", "children": [2]}, {"name": "High", "translation": [0, 0.02, 0], "rotation": turned(rest)}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0, "JOINTS_0": 1, "WEIGHTS_0": 2}, "indices": 3, "material": 0}]}],
        "materials": [{"pbrMetallicRoughness": {"baseColorFactor": [0.9, 0.5, 0.1, 1], "metallicFactor": 0}, "doubleSided": True}],
        "skins": [{"joints": [1, 2], "inverseBindMatrices": 4}],
        "animations": [{"name": "Bend", "channels": [{"sampler": 0, "target": {"node": 2, "path": "rotation"}}], "samplers": [{"input": 5, "output": 6, "interpolation": "LINEAR"}]}]},
        [([v / 100 for p in POST for v in p], "VEC3", 5126), ([v for _ in POST for v in (0, 1, 0, 0)], "VEC4", 5121),
         ([v for k in range(36) for v in (1 - upper(k), upper(k), 0.0, 0.0)], "VEC4", 5126), (tri, "SCALAR", 5123),
         (m(0.0) + m(-0.02), "MAT4", 5126), ([0.0, 1.0, 2.0], "SCALAR", 5126), (turned(0) + turned(80) + turned(0), "VEC4", 5126)])


def glb_tall(path, weight):
    """A box whose top grows by a shape key, at `weight` at rest."""
    points, faces = box(2, 2, 2)[:2]
    tri = [i for f in faces for i in (f[0], f[1], f[2], f[0], f[2], f[3])]
    more = [v for p in points for v in (0.0, 0.02 if p[1] > 0 else 0.0, 0.0)]
    glb_doc(path, {
        "scenes": [{"nodes": [0]}], "nodes": [{"mesh": 0, "name": "Box"}],
        "meshes": [{"weights": [weight], "primitives": [{"attributes": {"POSITION": 0}, "targets": [{"POSITION": 1}], "indices": 2, "material": 0}]}],
        "materials": [{"pbrMetallicRoughness": {"baseColorFactor": [0.2, 0.4, 0.9, 1], "metallicFactor": 0}, "doubleSided": True}],
        "animations": [{"name": "Grow", "channels": [{"sampler": 0, "target": {"node": 0, "path": "weights"}}], "samplers": [{"input": 3, "output": 4}]}]},
        [([v / 100 for p in points for v in p], "VEC3", 5126), (more, "VEC3", 5126), (tri, "SCALAR", 5123), ([0.0, 1.0, 2.0], "SCALAR", 5126), ([0.0, 1.0, 0.0], "SCALAR", 5126)])


def glb_card(path, picture):
    """The card of the picture_*.fbx as glTF, a hundredth in size, its picture beside it."""
    points = [(-1, -1, 0), (1, -1, 0), (1, 1, 0), (-1, 1, 0)]
    glb_doc(path, {
        "scenes": [{"nodes": [0]}], "nodes": [{"mesh": 0, "name": "Card"}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2}, "indices": 3, "material": 0}]}],
        "images": [{"uri": picture}], "textures": [{"source": 0}],
        "materials": [{"pbrMetallicRoughness": {"baseColorTexture": {"index": 0}, "metallicFactor": 0, "roughnessFactor": 0.5}}]},
        [([v / 100 for p in points for v in p], "VEC3", 5126), ([0.0, 0.0, 1.0] * 4, "VEC3", 5126), ([v for u, w in SQUARE for v in (float(u), 1.0 - w)], "VEC2", 5126), ([0, 1, 2, 0, 2, 3], "SCALAR", 5123)])


def png(w, h, at):
    raw = b"".join(b"\0" + b"".join(bytes(at(x, y)) for x in range(w)) for y in range(h))
    part = lambda k, d: struct.pack(">I", len(d)) + k + d + struct.pack(">I", zlib.crc32(k + d))
    return b"\x89PNG\r\n\x1a\n" + part(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)) + part(b"IDAT", zlib.compress(raw, 9)) + part(b"IEND", b"")


def quarters(x, y):
    return ((255, 0, 0) if x < 16 else (0, 255, 0)) if y < 16 else ((0, 0, 255) if x < 16 else (255, 255, 255))


def main(folder):
    os.makedirs(folder, exist_ok=True)
    out = lambda n: os.path.join(folder, n + ".fbx")
    for name, unit, up in [("box_cm", 1.0, 1), ("box_m", 100.0, 1), ("box_inch", 2.54, 1), ("box_zup", 1.0, 2)]:
        s = Scene(unit, up)
        painted(s, s.model("Box"))
        s.save(out(name))
    glb(os.path.join(folder, "box.glb"), (2, 1, 3))
    # Beside the origin, under a turned and scaled parent.
    s = Scene()
    top = s.model("Top", kind="Null", at=(1, 0, 0), turn=(0, 0, 30), scale=(1, 2, 1))
    painted(s, s.model("Box", top, at=(0, 3, 0)), (1, 1, 1))
    s.save(out("tree"))
    # The same, scaled alike in all directions, one more node in between.
    s = Scene()
    top = s.model("Top", kind="Null", at=(1, 0, 0), turn=(0, 0, 30), scale=(2, 2, 2))
    arm = s.model("Arm", top, kind="Null", at=(0, 1, 0), turn=(0, 40, 0))
    painted(s, s.model("Box", arm, at=(1, 0, 0)), (1, 1, 1))
    s.save(out("tree_even"))
    # Clips: one moves, one turns.
    s = Scene()
    m = s.model("Box")
    painted(s, m)
    s.clip("Move", 2, [(m, "Lcl Translation", {"X": [(0, 0), (1, 4), (2, 0)], "Y": [(0, 0)], "Z": [(0, 0)]})])
    s.clip("Turn", 1, [(m, "Lcl Rotation", {"X": [(0, 0)], "Y": [(0, 0)], "Z": [(0, 0), (1, 90)]})])
    s.save(out("clips"))
    # A post of two bones, the upper one bends.
    for name, rest in (("skin", 0), ("skin_turned", 45)):
        s = Scene()
        m = s.model("Post")
        g = s.mesh(m, POST, POST_FACES)
        s.material(m, "post", (0.9, 0.5, 0.1), "lambert")
        low = s.model("Low", kind="LimbNode")
        high = s.model("High", low, kind="LimbNode", at=(0, 2, 0), turn=(0, 0, rest))
        for b in (low, high):
            s.link(s.new("NodeAttribute", "", "NodeAttribute", "LimbNode", Node("TypeFlags", "Skeleton")), b)
        skin = s.link(s.new("Deformer", "skin", "Deformer", "Skin", Node("Version", 101), Node("Link_DeformAcuracy", F(50.0))), g)
        eye = [1.0, 0, 0, 0, 0, 1.0, 0, 0, 0, 0, 1.0, 0, 0, 0, 0, 1.0]
        for bone, w, y in ((low, lambda k: 1 - upper(k), 0.0), (high, upper, 2.0)):
            use = [k for k in range(36) if w(k) > 0]
            place, back = list(eye), list(eye)
            place[13], back[13] = y, -y
            c = s.new("Deformer", "cluster", "SubDeformer", "Cluster", Node("Version", 100), Node("UserData", "", ""), Node("Indexes", ("i", use)),
                      Node("Weights", ("d", [float(w(k)) for k in use])), Node("Transform", ("d", [float(v) for v in back])), Node("TransformLink", ("d", [float(v) for v in place])))
            s.link(c, skin)
            s.link(bone, c)
        s.clip("Bend", 2, [(high, "Lcl Rotation", {"X": [(0, 0)], "Y": [(0, 0)], "Z": [(0, 0), (1, 80), (2, 0)]})])
        s.save(out(name))
        glb_post(os.path.join(folder, name + ".glb"), rest)
    # A shape key: the top grows.
    for name, rest in (("shape_key", 0), ("shape_key_half", 50)):
        s = Scene()
        m = s.model("Box")
        painted(s, m, (2, 2, 2))
        g = s.next - 6  # the geometry comes before its six materials
        shape = s.new("Geometry", "Tall", "Geometry", "Shape", Node("Version", 100), Node("Indexes", ("i", [2, 3, 6, 7])), Node("Vertices", ("d", [0.0, 2.0, 0.0] * 4)),
                      Node("Normals", ("d", [0.0] * 12)))
        blend = s.link(s.new("Deformer", "keys", "Deformer", "BlendShape", Node("Version", 100)), g)
        channel = s.link(s.new("Deformer", "Tall", "SubDeformer", "BlendShapeChannel", Node("Version", 100), Node("DeformPercent", F(float(rest))), Node("FullWeights", ("d", [100.0]))), blend)
        s.link(shape, channel)
        s.clip("Grow", 2, [(channel, "DeformPercent", {"DeformPercent": [(0, 0), (1, 100), (2, 0)]})])
        s.save(out(name))
        glb_tall(os.path.join(folder, name + ".glb"), rest / 100)
    # A picture inside the file, beside it, and one that is not there.
    picture = png(32, 32, quarters)
    with open(os.path.join(folder, "quarters.png"), "wb") as f:
        f.write(picture)
    glb_card(os.path.join(folder, "picture_beside.glb"), "quarters.png")
    for name, file, inside in [("picture_inside", "inside.png", picture), ("picture_beside", "quarters.png", None), ("picture_missing", "gone.png", None)]:
        s = Scene()
        m = s.model("Card")
        s.mesh(m, [(-1, -1, 0), (1, -1, 0), (1, 1, 0), (-1, 1, 0)], [[0, 1, 2, 3]], [(0, 0, 1)] * 4, SQUARE)
        s.texture(s.material(m, "card", (1, 1, 1), "lambert"), file, inside)
        s.save(out(name))
    # The colour under a picture, a missing picture's colour, half the diffuse, half see-through.
    for name, color, file, more in [("picture_tinted", (0.2, 0.8, 0.2), "quarters.png", ()), ("picture_missing_red", (0.8, 0.1, 0.1), "gone.png", ()),
                                    ("grey", (0.5, 0.5, 0.5), None, ()), ("half_diffuse", (0.5, 0.5, 0.5), None, (P("DiffuseFactor", "Number", "", "A", F(0.5)),)),
                                    ("see_through", (0.8, 0.1, 0.1), None, (P("TransparencyFactor", "Number", "", "A", F(0.25)),)),
                                    ("glowing", (0.0, 0.0, 0.0), None, (P("EmissiveColor", "Color", "", "A", F(0.5), F(0.25), F(0.0)), P("EmissiveFactor", "Number", "", "A", F(1.0))))]:
        s = Scene()
        m = s.model("Card")
        s.mesh(m, [(-1, -1, 0), (1, -1, 0), (1, 1, 0), (-1, 1, 0)], [[0, 1, 2, 3]], [(0, 0, 1)] * 4, SQUARE)
        mat = s.material(m, "card", color, "lambert", more)
        if file:
            s.texture(mat, file)
        s.save(out(name))
    # Dark balls of the two old shadings, and grey vertex colours.
    pts, faces, normals = ball(24, 12)
    for name, shading in (("ball_lambert", "lambert"), ("ball_phong", "phong")):
        s = Scene()
        m = s.model("Ball")
        s.mesh(m, pts, faces, normals)
        s.material(m, "dark", (0.2, 0.2, 0.2), shading)
        s.save(out(name))
    s = Scene()
    m = s.model("Card")
    s.mesh(m, [(-1, -1, 0), (1, -1, 0), (1, 1, 0), (-1, 1, 0)], [[0, 1, 2, 3]], [(0, 0, 1)] * 4, SQUARE, colors=[(0.5, 0.5, 0.5, 1)] * 4)
    s.material(m, "card", (1, 1, 1), "lambert")
    s.save(out("colors_grey"))
    # Vertex colours, and a camera and a light beside the model.
    s = Scene()
    m = s.model("Card")
    s.mesh(m, [(-1, -1, 0), (1, -1, 0), (1, 1, 0), (-1, 1, 0)], [[0, 1, 2, 3]], [(0, 0, 1)] * 4, SQUARE, colors=[(1, 0, 0, 1), (0, 1, 0, 1), (0, 0, 1, 1), (1, 1, 1, 1)])
    s.material(m, "card", (1, 1, 1), "lambert")
    cam = s.model("Eye", kind="Camera", at=(0, 0, 10), turn=(0, 90, 0))
    s.link(s.new("NodeAttribute", "Eye", "NodeAttribute", "Camera", props70(P("FieldOfView", "FieldOfView", "", "A", F(40.0))), Node("TypeFlags", "Camera")), cam)
    lamp = s.model("Lamp", kind="Light", at=(0, 5, 5))
    s.link(s.new("NodeAttribute", "Lamp", "NodeAttribute", "Light", props70(P("LightType", "enum", "", "", 0), P("Intensity", "Number", "", "A", F(100.0))), Node("TypeFlags", "Light")), lamp)
    s.save(out("colors_camera_light"))


if __name__ == "__main__":
    main(sys.argv[1])

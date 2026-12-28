"""Makes the camera layer of a comp of `with_cameras.aep` its default camera (see build_default_camera.jsx): AE keeps
that as a hidden camera layer, `DLay`, of the same make as a camera layer's `Layr`."""
import os
import struct
import subprocess

folder = subprocess.run(["getconf", "DARWIN_USER_TEMP_DIR"], capture_output=True, text=True).stdout.strip()
folder = next(p for p in (os.path.join(folder, "TemporaryItems"), folder)
              if os.path.exists(os.path.join(p, "bae-default-camera")))
folder = os.path.join(folder, "bae-default-camera")


def read(data, at, end):
    out = []
    while at + 8 <= end:
        kind, size = data[at:at + 4], struct.unpack(">I", data[at + 4:at + 8])[0]
        body = data[at + 8:at + 8 + size]
        if kind in (b"LIST", b"RIFX") and body[:4] != b"btdk":
            out.append([kind, body[:4], read(body, 4, len(body))])
        else:
            out.append([kind, None, body])
        at += 8 + size + size % 2
    return out


def write(chunks):
    out = b""
    for kind, of, body in chunks:
        body = body if of is None else of + write(body)
        out += kind + struct.pack(">I", len(body)) + body + b"\0" * (len(body) % 2)
    return out


def swap(chunks):
    for _, of, body in chunks:
        if of is None:
            continue
        if of != b"Item":
            swap(body)
            continue
        find = lambda layer, kind, of=None: next(c for c in layer[2] if c[0] == kind and c[1] == of)
        cameras = [c for c in body if c[1] == b"Layr" and find(c, b"ldta")[2][131] == 2]
        for camera in cameras:
            default = next(c for c in body if c[1] == b"DLay")
            head = bytearray(find(default, b"ldta")[2])
            head[38] = find(camera, b"ldta")[2][38]
            find(default, b"ldta")[2] = bytes(head)
            find(default, b"LIST", b"tdgp")[2] = find(camera, b"LIST", b"tdgp")[2]
            body.remove(camera)


data = open(os.path.join(folder, "with_cameras.aep"), "rb").read()
end = 8 + struct.unpack(">I", data[4:8])[0]
root = read(data, 0, end)
swap(root)
open(os.path.join(folder, "set.aep"), "wb").write(write(root) + data[end:])
print("made", os.path.join(folder, "set.aep"))

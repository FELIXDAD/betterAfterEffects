"""Exercise the actual component over its public pipe and shared memory."""
from array import array
import math
import mmap
import os
from pathlib import Path
import socket
import struct
import subprocess
import sys
import tempfile
import threading
import time
import uuid


def ints(*values):
    return struct.pack("<%dI" % len(values), *values)


def floats(*values):
    return struct.pack("<%df" % len(values), *values)


def translate(x, y, z):
    return floats(1, 0, 0, x, 0, 1, 0, y, 0, 0, 1, z)


def material(r, g, b):
    return ints(1) + floats(r, g, b, 1, 0, 0.6, 0, 1.5, 0, 0, 0)


def scene():
    return b"".join([
        translate(0, 0, -4), floats(0.7),
        floats(0.3, 0.3, 0.3), ints(1, 0),
        material(0.8, 0.02, 0.01),
        ints(1, 0, 3, 1),
        floats(-1, -0.75, 0, 0, 1.2, 0, 1, -0.75, 0),
        floats(0, 0, -1) * 3, ints(0, 1, 2),
        ints(1, 0), translate(0, 0, 0),
        ints(1, 0), translate(0, 1, -2), floats(80, 80, 80, 0.2, 0.2, 0, 0)
    ])


def named_scene():
    # Two instances of one triangle, one initially outside the field of view.
    xml = b"""<scene objects="1"><camera/><integrator/><background transparent="true"/>
    <world><node type="background_shader"><values color="1 1 1" strength="1"/></node>
    <link from="1" out="Background" to="0" in="Surface"/></world>
    <shader name="Rim" base="1"><node type="principled_bsdf">
    <values base_color="0.9 0.01 0.01" roughness="0.8"/></node>
    <link from="1" out="BSDF" to="0" in="Surface"/></shader>
    <instance name="Wheel" mesh="0"><object tfm="1 0 0 0 0 1 0 0 0 0 1 0"/></instance>
    <instance name="Spare" mesh="0"><object tfm="1 0 0 6 0 1 0 0 0 0 1 0"/></instance>
    </scene>"""
    xyz = floats(-1, -0.75, 0, 0, 1.2, 0, 1, -0.75, 0)
    return b"".join([b"RSC1", ints(len(xml)), xml, ints(1, 1, 0, 3, 1), xyz, xyz,
                     ints(0, 1, 2), floats(0, 0, -1) * 3, ints(0, 1, 0, 0)])


def wire_name(value):
    data = str(value).encode("utf-8")
    return ints(len(data)) + data


def run(path, device):
    start = time.monotonic()
    size = 320 * 180 * 16
    name = "-"
    if os.name == "nt":
        name = "Local\\rim-" + uuid.uuid4().hex
        mapped = mmap.mmap(-1, size, tagname=name)
        child = subprocess.PIPE
    else:
        store = tempfile.TemporaryFile()
        store.truncate(size)
        mapped = mmap.mmap(store.fileno(), size)
        host, child = socket.socketpair()

    app = subprocess.Popen([path, "--serve", str(size), name, device],
                           stdin=child, stdout=subprocess.PIPE, cwd=path.parent)
    timeout = threading.Timer(360, app.kill)
    timeout.start()
    try:
        if os.name == "nt":
            pipe = app.stdin
        else:
            child.close()
            host.sendmsg([b"\0"], [(socket.SOL_SOCKET, socket.SCM_RIGHTS,
                                    array("i", [store.fileno()]))])
            pipe = host.makefile("wb")
            host.close()

        def send(data):
            pipe.write(data)
            pipe.flush()

        def event():
            while True:
                line = app.stdout.readline()
                assert line, f"component exited {app.poll()}"
                msg = line.decode(errors="replace").strip()
                print(f"{time.monotonic() - start:.3f}s {msg}", flush=True)
                if msg.startswith("RIM1 "):
                    assert "ERROR" not in msg, msg
                    return msg.split()[1:]

        def request(serial, flags, data, samples, w=320, h=180):
            packet = ints(flags, serial, w, h, samples) + data
            send(ints(len(packet)) + packet)

        def frame(serial, w=320, h=180):
            while True:
                kind, index, spp, final = event()
                assert kind == "FRAME" and int(spp) > 0
                pixels = array("f", mapped[:w*h*16])
                send(ints(0xfffffffe))
                if int(index) != serial or not int(final):
                    continue
                assert all(math.isfinite(x) for x in pixels)
                assert pixels[3] < 0.01, "expected transparent corner"
                mid = ((h//2)*w + w//2) * 4
                return pixels[mid:mid+4]

        ready = event()
        assert ready[0] == "READY" and int(ready[2]) == 4095, ready
        send(ints(0xffffffff))
        assert event() == ["PONG"]
        request(1, 63, scene(), 8)
        red = frame(1)
        assert red[0] > red[1] and red[3] > 0.95, red
        request(2, 1024 | 64, b"", 1)
        assert event() == ["FRAME", "2", "1", "1"]
        mid = ((180 // 2) * 320 + 320 // 2) * 8
        r, g, _, a = struct.unpack_from("<4e", mapped, mid)
        assert r > g and a > .95, (r, g, a)
        send(ints(0xfffffffe))
        request(3, 64 | 4, material(0.01, 0.8, 0.02), 4, 160, 90)
        green = frame(3, 160, 90)
        assert green[1] > green[0] and green[3] > 0.95, green
        request(4, 1, translate(0, 0, -5) + floats(0.8), 1024)
        send(ints(0))
        request(5, 16, ints(1, 0) + translate(3, 0, 0), 2)
        assert frame(5)[3] < 0.01
        with tempfile.TemporaryDirectory() as folder:
            package = Path(folder) / "scene.rim"
            package.write_bytes(named_scene())
            request(6, 128 | 1 | 64, wire_name(package) + translate(0, 0, -4) + floats(0.7), 8)
            original = frame(6)
            assert original[0] > original[1] and original[3] > 0.95, original
            wheel = wire_name("Wheel") + ints(0) + translate(0, 0, 0)
            tinted = wheel + ints(1) + wire_name("Rim") + ints(0, 15) + floats(0, 1, 0, .8, 0, 1)
            request(7, 2048 | 64, ints(1) + tinted, 8)
            changed = frame(7)
            assert changed[1] > changed[0] and changed[3] > 0.95, changed
            hidden = wire_name("Wheel") + ints(1) + translate(0, 0, 0) + ints(0)
            request(8, 2048 | 64, ints(1) + hidden, 4)
            assert frame(8)[3] < 0.01
            spare = wire_name("Spare") + ints(0) + translate(-6, 0, 0) + ints(0)
            moved = wire_name("Wheel") + ints(0) + translate(-6, 0, 0) + tinted[len(wheel):]
            request(9, 2048 | 64, ints(2) + moved + spare, 8)
            other = frame(9)
            assert other[0] > other[1] and other[3] > 0.95, other
            request(10, 2048 | 64, ints(0), 8)
            restored = frame(10)
            assert restored[0] > restored[1] and restored[3] > 0.95, restored
        pipe.close()
        assert app.wait(30) == 0
        print("PASS", device, red, green)
    finally:
        timeout.cancel()
        if app.poll() is None:
            app.kill()
            app.wait()
        mapped.close()
        if os.name != "nt":
            store.close()


if __name__ == "__main__":
    run(Path(sys.argv[1]).resolve(), sys.argv[2] if len(sys.argv) > 2 else "AUTO")

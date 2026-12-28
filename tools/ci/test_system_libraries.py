import struct, tempfile, unittest
from pathlib import Path

import system_libraries


def windows_program(at_start, when_used=()):
    """As little of a Windows program as names these libraries."""
    names, places = bytearray(), {}
    for name in (*at_start, *when_used):
        places[name] = 0x3000 + len(names)
        names += name.encode() + b"\0"
    imports = b"".join(struct.pack("<IIIII", 1, 0, 0, places[n], 1) for n in at_start) + bytes(20)
    delayed = b"".join(struct.pack("<IIIIIIII", 1, places[n], 0, 0, 0, 0, 0, 0) for n in when_used) + bytes(32)
    folders = bytearray(128)
    struct.pack_into("<II", folders, 8, 0x1000, len(imports))
    if when_used: struct.pack_into("<II", folders, 8 * 13, 0x2000, len(delayed))
    head = struct.pack("<H", 0x20b) + bytes(110) + folders
    data = b"MZ" + bytes(0x3a) + struct.pack("<I", 0x40)
    data += b"PE\0\0" + struct.pack("<HHIIIHH", 0x8664, 3, 0, 0, 0, len(head), 0) + head
    parts = {0x1000: imports, 0x2000: delayed, 0x3000: bytes(names)}
    table, place = b"", 0x400
    for address, part in parts.items():
        table += b".x".ljust(8, b"\0") + struct.pack("<IIII", len(part), address, len(part), place) + bytes(16)
        place += len(part)
    return (data + table).ljust(0x400, b"\0") + b"".join(parts.values())


def mac_program(names):
    commands = b""
    for name in names:
        text = name.encode() + b"\0"
        text = text.ljust(-(-len(text) // 8) * 8, b"\0")
        commands += struct.pack("<IIIIII", 0xc, 24 + len(text), 24, 0, 0, 0) + text
    return struct.pack("<IIIIIIII", 0xfeedfacf, 0x0100000c, 0, 2, len(names), len(commands), 0, 0) + commands


class SystemLibraries(unittest.TestCase):
    def missing(self, data):
        with tempfile.TemporaryDirectory() as folder:
            program = Path(folder) / "program"
            program.write_bytes(data)
            return system_libraries.missing(program)

    def test_what_comes_with_windows_is_no_matter(self):
        self.assertEqual(self.missing(windows_program(["KERNEL32.dll", "api-ms-win-crt-math-l1-1-0.dll"], ["d3d12.dll"])), [])

    def test_visual_cs_runtime_is_missing_on_a_new_computer(self):
        self.assertEqual(self.missing(windows_program(["kernel32.dll", "VCRUNTIME140.dll"])), ["VCRUNTIME140.dll"])
        self.assertEqual(self.missing(windows_program(["kernel32.dll"], ["MSVCP140.dll"])), ["MSVCP140.dll"])

    def test_a_mac_program_takes_only_the_systems(self):
        system = ["/usr/lib/libSystem.B.dylib", "/System/Library/Frameworks/Metal.framework/Versions/A/Metal"]
        self.assertEqual(self.missing(mac_program(system)), [])
        self.assertEqual(self.missing(mac_program([*system, "/opt/homebrew/lib/libx.dylib"])), ["/opt/homebrew/lib/libx.dylib"])


if __name__ == "__main__":
    unittest.main()

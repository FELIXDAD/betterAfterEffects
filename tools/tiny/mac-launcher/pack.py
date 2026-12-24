#!/usr/bin/env python3
"""Packs macOS programs into one that unpacks itself on its first start.

    pack.py <out> <program> [<another>...]

The first is the one people start; the others are found by the name the file is started
under (links to <out>). Each program becomes a library the launcher opens in its own process: only its
header changes, so the code and its offsets from the start of the file, and with them the
frames of a crash report, stay as they are.
"""
import array, hashlib, lzma, os, struct, subprocess, sys, tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
PAGE = 1 << 14


def library(path):
    """(name, bytes without the signature, offset of main, code offset, size and address, size of __TEXT)"""
    data = bytearray(open(path, "rb").read())
    magic, cpu, sub, kind, count, size, flags, _ = struct.unpack_from("<8I", data)
    assert magic == 0xFEEDFACF and kind == 2, f"{path}: not a 64-bit program"
    out, at, main, code, text, linkedit = [], 32, None, None, None, None
    end = len(data)
    for _ in range(count):
        cmd, n = struct.unpack_from("<2I", data, at)
        body = bytearray(data[at:at + n])
        at += n
        if cmd == 0xE:  # the dynamic linker's name -> this library's
            name = b"@rpath/bae\0"
            room = len(name) + 7 & ~7
            body = struct.pack("<6I", 0xD, 24 + room, 24, 1, 0, 0) + name.ljust(room, b"\0")
        elif cmd == 0x80000028:
            main = struct.unpack_from("<Q", body, 8)[0]
            continue
        elif cmd == 0x1D:  # the signature: made again when it is unpacked
            end = struct.unpack_from("<I", body, 8)[0]
            continue
        elif cmd == 0x19:
            segment = bytes(body[8:24]).rstrip(b"\0")
            if segment == b"__PAGEZERO":  # 4 GiB in a program
                struct.pack_into("<2Q", body, 24, 0x100000000 - PAGE, PAGE)
            elif segment == b"__TEXT":
                text = struct.unpack_from("<Q", body, 48)[0]
                for i in range(struct.unpack_from("<I", body, 64)[0]):
                    sect, _, address, length, offset = struct.unpack_from("<16s16sQQI", body, 72 + 80 * i)
                    if sect.rstrip(b"\0") == b"__text": code = offset, length & ~3, address
            elif segment == b"__LINKEDIT":
                linkedit = len(out)
        out.append(body)
    data = data[:end] + b"\0" * (-end % 16)
    pages = -(-len(data) // PAGE)
    signature = 20 + 88 + 4 + 32 * pages
    out.append(bytearray(struct.pack("<4I", 0x1D, 16, len(data), signature)))
    start = struct.unpack_from("<Q", out[linkedit], 40)[0]
    file_size = len(data) + signature - start
    struct.pack_into("<Q", out[linkedit], 48, file_size)
    struct.pack_into("<Q", out[linkedit], 32, -(-file_size // PAGE) * PAGE)
    commands = b"".join(bytes(b) for b in out)
    assert len(commands) <= size and main is not None
    # A library, without the flags only programs have.
    struct.pack_into("<8I", data, 0, magic, cpu, sub, 6, len(out), len(commands), flags & ~(0x200000 | 0x1000000), 0)
    data[32:32 + size] = commands.ljust(size, b"\0")
    return os.path.basename(path), data, main, code, text


def filtered(data, code):
    """ARM64 code with calls and page addresses counted from the start, highest byte first."""
    offset, size, address = code
    words = array.array("I", bytes(data[offset:offset + size]))
    for i, w in enumerate(words):
        if w >> 26 == 0x25:
            words[i] = 0x94000000 | ((w + ((address >> 2) + i)) & 0x3FFFFFF)
        elif w & 0x9F000000 == 0x90000000:
            page = ((((w >> 29) & 3) | ((w >> 3) & 0x1FFFFC)) + ((address + 4 * i) >> 12)) & 0x1FFFFF
            words[i] = (w & 0x9000001F) | ((page & 3) << 29) | ((page & 0x1FFFFC) << 3)
    words.byteswap()
    data[offset:offset + size] = words.tobytes()


def main():
    out, programs = sys.argv[1], sys.argv[2:]
    whole, table, bodies = bytearray(), b"", {}
    for path in programs:
        name, data, start, code, text = library(path)
        bodies[name] = bytes(data)
        filtered(data, code)
        table += struct.pack("<24s7Q", name.encode(), len(whole), len(data), start, *code, text)
        whole += data
    packed = lzma.compress(bytes(whole), format=lzma.FORMAT_XZ, check=lzma.CHECK_CRC32, filters=[
        {"id": lzma.FILTER_LZMA2, "preset": 9 | lzma.PRESET_EXTREME, "dict_size": 1 << 26, "lc": 2, "lp": 2, "pb": 2}])
    name = hashlib.sha256(packed).hexdigest()[:16]
    head = struct.pack("<24s3Q", name.encode(), len(packed), len(whole), len(programs)) + table.ljust(4 * 80, b"\0")
    with tempfile.TemporaryDirectory() as tmp:
        with open(f"{tmp}/pack", "wb") as f: f.write(head + packed)
        subprocess.run(["clang", "-Oz", "-arch", "arm64", "-mmacosx-version-min=11.0", "-Wall", "-Wextra", f"{HERE}/launcher.c", "-o", out,
                        "-lcompression", "-framework", "CoreFoundation", "-Wl,-dead_strip", "-Wl,-x", "-sectcreate", "__TEXT", "__bae", f"{tmp}/pack"], check=True)
    subprocess.run(["strip", "-x", out], check=True, capture_output=True)
    subprocess.run(["codesign", "-f", "-s", "-", out], check=True, capture_output=True)
    # What the launcher unpacks has to be those bodies, byte for byte, validly signed.
    with tempfile.TemporaryDirectory() as home:
        subprocess.run([os.path.abspath(out), "--version"], env=dict(os.environ, BAE_HOME=home), check=True, stdout=subprocess.DEVNULL)
        for n, body in bodies.items():
            file = f"{home}/cache/program/{name}/{n}"
            assert open(file, "rb").read(len(body)) == body, n
            subprocess.run(["codesign", "--verify", "--strict", file], check=True)
    print(f"{len(whole):,} bytes in {len(programs)} programs packed to {len(packed):,}; {out}: {os.path.getsize(out):,}")


main()

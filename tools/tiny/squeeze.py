#!/usr/bin/env python3
"""How small a program is once packed: raw, xz -9e, and xz -9e after the branch filter, per section.

    squeeze.py <program>...
"""
import lzma, multiprocessing, struct, sys


def x(b, filt=None):
    f = ([{"id": filt}] if filt else []) + [{"id": lzma.FILTER_LZMA2, "preset": 9 | lzma.PRESET_EXTREME, "dict_size": 1 << 26}]
    return len(lzma.compress(b, format=lzma.FORMAT_RAW, filters=f))


def adrp_bl(b, base):
    """arm64: BL targets and ADRP pages made absolute (what xz's ARM64 filter does)."""
    out = bytearray(b)
    for i in range(0, len(b) - 3, 4):
        w = struct.unpack_from("<I", b, i)[0]
        pc = (base + i) >> 2
        if w >> 26 == 0x25:
            w = 0x94000000 | ((w + pc) & 0x3FFFFFF)
        elif w & 0x9F000000 == 0x90000000:
            page = ((((w >> 29) & 3) | ((w >> 3) & 0x1FFFFC)) + ((base + i) >> 12)) & 0x1FFFFF
            w = (w & 0x9000001F) | ((page & 3) << 29) | ((page & 0x1FFFFC) << 3)
        else:
            continue
        struct.pack_into("<I", out, i, w)
    return bytes(out)


def sections(d):
    if d[:4] == b"\xcf\xfa\xed\xfe":
        n = struct.unpack_from("<I", d, 16)[0]; o = 32
        for _ in range(n):
            cmd, size = struct.unpack_from("<II", d, o)
            if cmd == 0x19:
                seg, addr, _, off, fsz, _, _, ns, _ = struct.unpack_from("<16sQQQQiiII", d, o + 8)
                seg = seg.rstrip(b"\0").decode()
                p = o + 72
                for _ in range(ns):
                    name, _, a, s, fo = struct.unpack_from("<16s16sQQI", d, p)
                    fl = struct.unpack_from("<I", d, p + 64)[0]
                    if fl & 0xFF not in (1, 12, 18): yield name.rstrip(b"\0").decode(), a, d[fo:fo + s]
                    p += 80
                if seg == "__LINKEDIT": yield seg, addr, d[off:off + fsz]
            o += size
    elif d[:2] == b"MZ":
        pe = struct.unpack_from("<I", d, 60)[0]
        n, opt = struct.unpack_from("<H", d, pe + 6)[0], struct.unpack_from("<H", d, pe + 20)[0]
        for i in range(n):
            p = pe + 24 + opt + 40 * i
            name, vs, va, rs, ro = struct.unpack_from("<8sIIII", d, p)
            yield name.rstrip(b"\0").decode(), va, d[ro:ro + min(rs, vs)]


def job(a):
    b, filt = a
    return x(b, filt)


if __name__ == "__main__":
    with multiprocessing.Pool(6) as pool:
        jobs = {}
        for path in sys.argv[1:]:
            d = open(path, "rb").read()
            for k, (name, addr, b) in enumerate(sections(d)):
                if len(b) < 65536: jobs[path, k] = name, len(b), None, None; continue
                f = None
                if name == "__text": f = pool.apply_async(job, ((adrp_bl(b, addr), None),))
                elif name == ".text": f = pool.apply_async(job, ((b, lzma.FILTER_X86),))
                jobs[path, k] = name, len(b), pool.apply_async(job, ((b, None),)) if f is None else None, f
        for path in sys.argv[1:]:
            print(f"\n{path.split('/')[-1]}: {len(open(path, 'rb').read()):,} bytes")
            print("| section | bytes | xz -9e (code: after the branch filter) |\n|---|---:|---:|")
            raw = tot = 0
            for (p, k), (name, n, a, f) in jobs.items():
                if p != path: continue
                c = (f or a).get() if (f or a) else n // 3
                raw += n; tot += c
                if n >= 65536: print(f"| `{name}` | {n:,} | {c:,} |")
            print(f"| all | {raw:,} | {tot:,} |")

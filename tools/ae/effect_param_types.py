#!/usr/bin/env python3
"""The parameters of AE's built-in effects as AE writes them, from the
project tools/ae/effect_param_types.jsx saves (every effect of the Effect
menu applied to a solid of its own):

    tools/ae/effect_param_types.py <temp>/bae-effect-params/effects.aep \\
        > crates/bae-interop-ae/src/aep/write/ae_params.rs
    cargo fmt  # leaves the table alone

AE writes each effect's parameter definitions into the project once
(`EfdG`: per effect an `EfDf` with its matchName and an `sspc` whose `parT`
lists `tdmn` + `pard` per parameter, in Effect Controls order). Prints, per
effect, each parameter's id and kind (`pard` byte 15, the SDK's
`PF_Param_*`) in two bytes: the effect's own layer (`-0000`), AE's end
marker and pseudo effects are left out. Nothing but these numbers and the
effects' match names goes into the table.
"""
import struct
import sys


def chunks(b, off, end):
    while off + 8 <= end:
        cid = b[off:off + 4]
        size = struct.unpack(">I", b[off + 4:off + 8])[0]
        body = off + 8
        if cid == b"LIST":
            yield b"LIST", b[body:body + 4], body + 4, body + size
        else:
            yield cid, None, body, body + size
        off = body + size + (size & 1)


def lists(b, off, end, kind):
    for cid, k, s, e in chunks(b, off, end):
        if cid == b"LIST":
            if k == kind:
                yield s, e
            else:
                yield from lists(b, s, e, kind)


def cstr(data):
    return data.split(b"\0")[0].decode("latin-1")


def definitions(b):
    total = struct.unpack(">I", b[4:8])[0] + 8
    out = {}
    for s, e in lists(b, 12, total, b"EfdG"):
        for cid, kind, s2, e2 in chunks(b, s, e):
            if kind != b"EfDf":
                continue
            effect, params = None, []
            for c3, k3, s3, e3 in chunks(b, s2, e2):
                if c3 == b"tdmn":
                    effect = cstr(b[s3:e3])
                for ps, pe in lists(b, s3, e3, b"parT") if k3 == b"sspc" else ():
                    mn = None
                    for c5, _, s5, e5 in chunks(b, ps, pe):
                        if c5 == b"tdmn":
                            mn = cstr(b[s5:e5])
                        elif c5 == b"pard" and mn is not None:
                            head, _, tail = mn.rpartition("-")
                            if tail.isdigit() and int(tail) > 0 and not head.endswith("-"):
                                params.append((int(tail), b[s5 + 15]))
                            mn = None
            if effect and not effect.startswith("Pseudo/"):
                out[effect] = params
    return out


# `PF_Param_*` kinds AE's built-in effects use, by their 4-bit code.
KINDS = [0, 1, 2, 3, 4, 5, 6, 7, 9, 10, 11, 12, 13, 14, 15, 18]


def byte_string(data):
    return "".join(chr(c) if 32 <= c < 127 and chr(c) not in '\\"' else f"\\x{c:02x}" for c in data)


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    with open(sys.argv[1], "rb") as f:
        defs = definitions(f.read())
    size = 0
    lines = []
    for effect in sorted(defs):
        params = defs[effect]
        assert len(params) < 256, effect
        entry = effect.encode("latin-1") + b"\0" + bytes([len(params)])
        for i, k in params:
            assert i < 4096, (effect, i)
            entry += ((KINDS.index(k) << 12) | i).to_bytes(2, "big")
        size += len(entry)
        lines.append(byte_string(entry))
    print("//! The parameters of After Effects 26.2's built-in effects as AE writes")
    print("//! them: per effect, in Effect Controls order, each parameter's id and")
    print("//! kind (`pard` byte 15, the SDK's `PF_Param_*`). Measured, not names or")
    print("//! text: regenerate with tools/ae/effect_param_types.jsx (applies every")
    print("//! built-in effect in AE and saves the project) and")
    print("//! tools/ae/effect_param_types.py (reads the kinds from it). AE 26.2.1")
    print(f"//! (macOS), {len(defs)} effects, {sum(len(p) for p in defs.values())} parameters, {size} bytes.")
    print()
    print("/// Per effect, in matchName order: the matchName, a NUL, the number of")
    print("/// parameters, then two bytes (big-endian) per parameter: its kind's")
    print("/// index in [`KINDS`] (high 4 bits) and its id (low 12 bits).")
    print('pub(super) const AE_PARAMS: &[u8] = b"\\')
    for line in lines:
        print(line + "\\")
    print('";')
    print()
    print("/// The kinds by their index in [`AE_PARAMS`].")
    print(f"pub(super) const KINDS: [u8; 16] = {KINDS};")


if __name__ == "__main__":
    main()

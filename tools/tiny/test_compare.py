import contextlib
import io
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
import zlib

import compare
import same


def png(color):
    def chunk(kind, payload):
        return (len(payload).to_bytes(4, "big") + kind + payload
                + zlib.crc32(kind + payload).to_bytes(4, "big"))
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", bytes.fromhex("00000001000000010800000000"))
            + chunk(b"IDAT", zlib.compress(bytes([0, color]))) + chunk(b"IEND", b""))


class Compare(unittest.TestCase):
    def test_name_independent_usage(self):
        with patch("compare.subprocess.run") as execute:
            execute.return_value.returncode = 0
            for program in ("long-name", "short"):
                compare.run(Path(program), Path("."), "--help")
                self.assertEqual(execute.call_args.kwargs["executable"], program)
            first, second = execute.call_args_list
            self.assertEqual(first.args[0], second.args[0])

    def test_entries(self):
        self.assertEqual(compare.diff({"tool": {"a": 1, "b": 2}}, {"tool": {"b": 2, "a": 1}}), {})
        self.assertEqual(compare.diff({"x": [0], "y": 1}, {"x": [False], "z": 1}),
                         {"x": "改变", "y": "缺失", "z": "新增"})
        with self.assertRaises(ValueError):
            compare.indexed([{"name": "same"}] * 2, "name")

    def test_bytes(self):
        compare.check_png(png(23))
        with self.assertRaises(ValueError):
            compare.check_png(png(23)[:-1])
        self.assertEqual(compare.frame_diff(b"abc", b"abd"), "首个不同字节 2（从 0 起）")
        self.assertEqual(compare.frame_diff(b"a", b"ab"), "首个不同字节 1（从 0 起）")

    def test_where(self):
        self.assertEqual(same.where("x" * 100 + "24", "x" * 100 + "0"), ["…" + "x" * 80 + "24…", "…" + "x" * 80 + "0…"])
        self.assertEqual(same.where(b"ab", None), ["2 bytes", "None"])

    def test_workflow(self):
        def reply(i, result):
            return json.dumps({"id": i, "result": result}).encode() + b"\n"

        def fake(binary, home, *args, data=b""):
            if "--help" in args:
                return b"Usage"
            if args[0] == "mcp":
                result = {"api": {"app": 1}, "effects": [{"matchName": "demo"}]}
                if "--create" in args:
                    args[-1].write_bytes(b"fixture")
                    result = 2
                text = json.dumps({"ok": True, "output": {"result": result}})
                return (reply(1, {}) + reply(2, {"tools": [{"name": "script_run"}]})
                        + reply(3, {"content": [{"text": text}]}))
            self.assertEqual(args[1].read_bytes(), b"fixture")
            value = 0 if freeze else int(args[5]) + int(change and binary == right)
            args[-1].write_bytes(png(value))

        def did(programs, folder):
            return [{"script": "24", "drawn": png(1)}, {"script": said, "drawn": drawn}]

        with tempfile.TemporaryDirectory() as directory, patch("compare.run", fake), \
                patch("compare.behaviour", did):
            left, right = [Path(directory).resolve() / name for name in ("a", "b")]
            for program in (left, right):
                program.write_bytes(b"test")
            change = freeze = False
            said, drawn = "24", png(1)
            with patch("sys.argv", ["compare.py", str(left), str(right)]), \
                    contextlib.redirect_stdout(io.StringIO()):
                self.assertEqual(compare.main(), 2)
                data = {"sha256": compare.digest(left),
                        "registry": {k: {"entry": 1} for k in compare.REGISTRY}}
                for program in (left, right):
                    compare.sidecar(program).write_text(json.dumps(data))
                self.assertEqual(compare.main(), 0)
                # The lists are the same, an answer or a picture is not.
                said = "0"
                self.assertEqual(compare.main(), 1)
                said, drawn = "24", png(2)
                self.assertEqual(compare.main(), 1)
                drawn = png(1)
                change = True
                self.assertEqual(compare.main(), 1)
                freeze = True
                self.assertEqual(compare.main(), 2)
                change = freeze = False
                right.write_bytes(b"other")
                self.assertEqual(compare.main(), 2)
                compare.sys.argv.append("--launcher")
                body = right.parent / "program" / "bae.exe"
                body.parent.mkdir()
                body.write_bytes(left.read_bytes())
                compare.sidecar(body).write_text(json.dumps(data))
                self.assertEqual(compare.main(), 0)
                body.write_bytes(b"unexpected")
                self.assertEqual(compare.main(), 2)


if __name__ == "__main__":
    unittest.main()

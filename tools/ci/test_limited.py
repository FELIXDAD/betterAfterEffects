"""Tests for limited.py: `python3 -m unittest discover -s tools/ci`."""

import io
import os
import sys
import time
import unittest
from unittest import mock

import limited
from limited import HUNG, call, name


def program(text):
    return [sys.executable, "-u", "-c", text]


class Limited(unittest.TestCase):
    def run_it(self, text, seconds):
        out = io.BytesIO()
        began = time.monotonic()
        code = call(program(text), seconds / 60, out)
        return code, out.getvalue().decode(), time.monotonic() - began

    def test_what_ends_by_itself_is_as_it_was(self):
        for code in (0, 101):
            said = self.run_it(f"print('test a ... ok'); raise SystemExit({code})", 30)
            self.assertEqual(said[:2], (code, "test a ... ok\n"))

    def test_one_that_hangs_is_ended_and_named(self):
        text = (
            "import time\n"
            "print('test quick ... ok')\n"
            "print('test w::slow has been running for over 60 seconds')\n"
            "print('test w::stuck has been running for over 60 seconds')\n"
            "print('test w::slow ... ok')\n"
            "time.sleep(60)"
        )
        code, said, took = self.run_it(text, 1.5)
        self.assertEqual(code, HUNG)
        self.assertLess(took, 20)
        note = [line for line in said.splitlines() if line.startswith("::error")]
        self.assertEqual(len(note), 1)
        self.assertIn("w::stuck", note[0])
        self.assertNotIn("w::slow", note[0])

    def test_one_that_goes_on_is_left_alone(self):
        text = (
            "import time\n"
            "for i in range(8):\n"
            "    time.sleep(0.4)\n"
            "    print(f'test {i} ... ok')"
        )
        code, said, took = self.run_it(text, 1.5)
        self.assertEqual((code, said.count("... ok")), (0, 8))
        self.assertGreater(took, 1.5)

    def test_what_it_started_does_not_keep_it(self):
        text = (
            "import subprocess, sys\n"
            "subprocess.Popen([sys.executable, '-c', 'import time; time.sleep(20)'])\n"
            "print('test a ... ok')"
        )
        code, _, took = self.run_it(text, 30)
        self.assertEqual(code, 0)
        self.assertLess(took, 15)

    def test_only_test_programs_are_ended(self):
        for path, is_test in (
            ("/t/debug/build/bae-ui/0123456789abcdef/out/bae_ui-0123456789abcdef", True),
            (r"D:\a\t\debug\deps\bae_ui-0123456789abcdef.exe", True),
            ("/t/debug/xtask", False),
            (r"D:\a\t\release\xtask.exe", False),
        ):
            with mock.patch.object(limited, "call", return_value=7):
                with mock.patch.object(limited.subprocess, "call", return_value=3):
                    self.assertEqual(limited.start([path]), 7 if is_test else 3, path)

    @mock.patch.dict(os.environ, {"CARGO_PKG_NAME": "bae-platform"})
    def test_a_program_is_named_by_package_and_target(self):
        for path in (
            "/t/debug/deps/bae_platform-7928c8edede1d5d4",
            r"D:\a\t\debug\deps\bae_platform-7928c8edede1d5d4.exe",
        ):
            self.assertEqual(name(path), "bae-platform bae_platform")


if __name__ == "__main__":
    unittest.main()

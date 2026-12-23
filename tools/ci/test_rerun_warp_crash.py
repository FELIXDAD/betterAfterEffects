"""Tests for rerun_warp_crash.py: `python3 -m unittest discover -s tools/ci`."""

import contextlib
import io
import os
import unittest
from unittest import mock

from rerun_warp_crash import MESSAGE, name, run, signed


class Rerun(unittest.TestCase):
    def codes(self, *codes):
        """The exit code, how often the program ran and what was printed."""
        left = list(codes)
        printed = io.StringIO()
        with contextlib.redirect_stdout(printed):
            code = run(["test.exe"], lambda _: left.pop(0))
        return code, len(codes) - len(left), printed.getvalue()

    def test_only_an_access_violation_runs_again_and_only_once(self):
        for crash in (0xC0000005, -1073741819):
            code, runs, printed = self.codes(crash, 0)
            self.assertEqual((code, runs), (0, 2))
            self.assertIn(MESSAGE, printed)
            self.assertEqual(printed.count("\n::warning title=WARP 0xC0000005 重跑::"), 1)
            self.assertEqual(self.codes(crash, crash, 0)[:2], (crash, 2))
            self.assertEqual(self.codes(crash, 101)[:2], (101, 2))
        for other in (0, 1, 101, 0xC0000374, 0xC0000409, -1073740791):
            self.assertEqual(self.codes(other, 0), (other, 1, ""))

    @mock.patch.dict(os.environ, {"CARGO_PKG_NAME": "bae-effects"})
    def test_the_annotation_names_the_package_and_the_target(self):
        for program in (
            r"D:\a\t\debug\deps\keying_matte-7928c8edede1d5d4.exe",
            r"D:\a\t\debug\build\bae-effects/7928c8edede1d5d4\out\keying_matte-7928c8edede1d5d4.exe",
        ):
            self.assertEqual(name(program), "bae-effects keying_matte")

    def test_exit_codes_stay_what_they_were(self):
        self.assertEqual(signed(0xC0000005), -1073741819)
        self.assertEqual(signed(-1073741819), -1073741819)
        self.assertEqual(signed(101), 101)


if __name__ == "__main__":
    unittest.main()

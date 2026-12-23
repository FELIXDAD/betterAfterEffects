"""Tests for rerun_warp_crash.py: `python3 -m unittest discover -s tools/ci`."""

import contextlib
import io
import unittest

from rerun_warp_crash import MESSAGE, run, signed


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
            self.assertEqual(self.codes(crash, crash, 0)[:2], (crash, 2))
            self.assertEqual(self.codes(crash, 101)[:2], (101, 2))
        for other in (0, 1, 101, 0xC0000374, 0xC0000409, -1073740791):
            self.assertEqual(self.codes(other, 0), (other, 1, ""))

    def test_exit_codes_stay_what_they_were(self):
        self.assertEqual(signed(0xC0000005), -1073741819)
        self.assertEqual(signed(-1073741819), -1073741819)
        self.assertEqual(signed(101), 101)


if __name__ == "__main__":
    unittest.main()

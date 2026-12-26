"""How BAI's and BPR's progress is counted (tools/packs/progress.py), and that what the
code says of itself adds up: `python3 -m unittest discover -s tools/ci`."""

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "packs"))
import progress  # noqa: E402

ENTRIES = {"ai:menu/group": "对象 ▸ 编组", "ai:menu/ungroup": "", "ai:tool/Adobe Pen Tool": "", "pr:feature/PR-TL-005": "缩放"}


def read(text):
    return progress.tags([("a.rs", text)])


class Tags(unittest.TestCase):
    def test_ids_and_what_is_missing(self):
        found, errors = read(
            """
            // Covers: `ai:menu/group`, `ai:tool/Adobe Pen Tool`
            /// Covers in part: `pr:PR-TL-005`: no smooth scrolling yet
            let text = "// Covers: `ai:menu/no`"; // Covers `ai:menu/no` is only a sentence.
            """
        )
        self.assertEqual(errors, [])
        self.assertEqual(
            [(i, missing) for i, missing, _ in found],
            [
                ("ai:menu/group", None),
                ("ai:tool/Adobe Pen Tool", None),
                ("pr:feature/PR-TL-005", "no smooth scrolling yet"),
            ],
        )
        self.assertEqual(found[2][2], "a.rs:3")

    def test_a_tag_that_does_not_say_enough_is_an_error(self):
        self.assertEqual(len(read("// Covers: ai:menu/group")[1]), 2)
        self.assertEqual(len(read("// Covers in part: `ai:menu/group`")[1]), 1)
        self.assertEqual(len(read("// Covers: `ai:menu/group`, but not on Windows")[1]), 1)


class Count(unittest.TestCase):
    def test_each_entry_counts_once(self):
        found, _ = read(
            """
            // Covers: `ai:menu/group`
            // Covers: `ai:menu/group`
            // Covers in part: `ai:menu/ungroup`: not with a clipping path
            // Covers: `ai:menu/ungroup`
            """
        )
        table, parts, errors = progress.count(ENTRIES, found, {"pr:feature/PR-TL-005": "why"})
        self.assertEqual(errors, [])
        self.assertEqual(table["ai:menu"], [1, 1, 0, 0])
        self.assertEqual(table["ai:tool"], [0, 0, 1, 0])
        self.assertEqual(table["pr:feature"], [0, 0, 0, 1])
        text = progress.markdown(ENTRIES, table, parts, {"pr:feature/PR-TL-005": "why"})
        self.assertIn("| Illustrator 菜单命令 | 2 | 1 | 1 | 0 | 0 |", text)
        self.assertIn("`ai:menu/ungroup`：not with a clipping path", text)

    def test_unknown_ids_and_contradictions_are_errors(self):
        found, _ = read("// Covers: `ai:menu/grup`, `ai:menu/group`")
        out = {"ai:menu/group": "why", "ai:menu/nothing": "why", "ai:tool/Adobe Pen Tool": ""}
        _, _, errors = progress.count(ENTRIES, found, out)
        self.assertEqual(len(errors), 4, errors)


class Code(unittest.TestCase):
    def test_what_the_code_says_it_covers_is_in_the_lists(self):
        self.assertEqual(progress.everything()[-1], [])


class Lists(unittest.TestCase):
    def test_the_lists_have_what_packs_md_says(self):
        entries = progress.every_entry()
        table, _, _ = progress.count(entries, [], {})
        # 631 commands of the menus, two of them in two menus.
        want = {"ai:menu": 629, "ai:tool": 91, "ai:panel": 52, "ai:effect": 119}
        want |= {"ai:property": 779, "ai:method": 231, "pr:feature": 228}
        self.assertEqual({k: sum(table[k]) for k in want}, want)


if __name__ == "__main__":
    unittest.main()

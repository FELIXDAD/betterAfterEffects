"""How BAI's and BPR's progress is counted (tools/packs/progress.py), and that what the
code says of itself adds up: `python3 -m unittest discover -s tools/ci`."""

import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "packs"))
import progress  # noqa: E402
import size  # noqa: E402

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


class Sizes(unittest.TestCase):
    def test_every_pack_and_program_is_built(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            for app in ("bae", "bai", "bpr"):
                (root / "apps" / app).mkdir(parents=True)
                (root / "apps" / app / "Cargo.toml").write_text('[package]\nname = "x"\n')
            packs = '[features]\nbai = ["dep:a"]\nbpr = ["dep:b"]\n\n[dependencies]\na = "1"\n'
            (root / "apps/bae/Cargo.toml").write_text(packs)
            names = [(name, program) for name, _, program in size.builds(root)]
        self.assertEqual(
            names,
            [("bae", "bae"), ("bae + bai", "bae"), ("bae + bpr", "bae"), ("bae + 全部", "bae")]
            + [("bai", "bai"), ("bpr", "bpr")],
        )
        self.assertIn("bae + bai", [name for name, *_ in size.builds(progress.ROOT)])

    def test_what_grew_and_what_is_too_much_is_said(self):
        mib = 1 << 20
        text = size.add("# head\n", "2026-12-26", [f"bae\t{60 * mib}", f"bae + bai\t{61 * mib}"])
        now = [f"bae\t{60 * mib}", f"bae + bai\t{62 * mib}", f"bae + bpr\t{64 * mib}"]
        now += [f"bae + 全部\t{66 * mib}", f"bai\t{40 * mib}", f"bpr\t{61 * mib}"]
        text = size.add(text, "2026-12-27", now)
        # Measured once more on the same day: the new numbers count.
        text = size.add(text, "2026-12-27", now)
        self.assertEqual(text.count("2026-12-27\tbae\t"), 1)
        said = "\n".join(size.table(size.read(text)))
        self.assertIn("| bae + bai | 62.00 | +1.00 | +2.00 |", said)
        self.assertIn("| bai | 40.00 |  | -20.00 |", said)
        self.assertEqual(said.count("超了"), 2, said)
        self.assertIn("bpr 让 BAE 多了 4.00 MiB", said)
        self.assertIn("单独的 bpr 比 BAE 大 1.00 MiB", said)
        with self.assertRaises(ValueError):
            size.add(text, "2026-12-28", ["error: no such thing"])


if __name__ == "__main__":
    unittest.main()

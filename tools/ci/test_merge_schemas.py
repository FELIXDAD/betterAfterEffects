"""python3 -m unittest discover -s tools/ci -p 'test_*.py'"""
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

import merge_schemas
from merge_schemas import FILE, merged

BASE = '$defs/Path\t{"p":1}\nkey.add\t{"a":1}\nkey.cut\t{"c":1}\n'


class MergeSchemas(unittest.TestCase):
    def test_each_line_goes_to_who_changed_it(self):
        ours = BASE.replace('{"a":1}', '{"a":2}') + 'key.new\t{"n":1}\n'
        theirs = BASE.replace('key.cut\t{"c":1}\n', "") + 'key.more\t{"m":1}\n'
        text, both = merged(BASE, ours, theirs)
        self.assertEqual(both, [])
        self.assertEqual(text, '$defs/Path\t{"p":1}\nkey.add\t{"a":2}\nkey.more\t{"m":1}\nkey.new\t{"n":1}\n')
        self.assertEqual(merged(BASE, theirs, ours), (text, []))

    def test_a_line_both_changed_is_said(self):
        ours, theirs = BASE.replace('{"p":1}', '{"p":2}'), BASE.replace('{"p":1}', '{"p":3}')
        self.assertEqual(merged(BASE, ours, theirs), (ours, ["$defs/Path"]))
        self.assertEqual(merged(BASE, ours, ours), (ours, []))
        # Changed here, gone there.
        gone = BASE.replace('key.add\t{"a":1}\n', "")
        self.assertEqual(merged(BASE, gone, BASE.replace('{"a":1}', '{"a":2}'))[1], ["key.add"])

    def test_the_file_there_is_comes_out_as_it_went_in(self):
        file = Path(__file__).resolve().parents[2] / FILE
        text = file.read_text(encoding="utf-8")
        self.assertEqual(merged(text, text, text), (text, []))

    def test_in_a_merge(self):
        with tempfile.TemporaryDirectory() as folder:
            git = lambda *args: subprocess.run(
                ["git", "-C", folder, "-c", "user.name=t", "-c", "user.email=t@t", *args], capture_output=True, text=True
            )
            file = Path(folder, FILE)
            file.parent.mkdir(parents=True)

            def commit(text):
                file.write_text(text, encoding="utf-8")
                git("add", "."), git("commit", "-qm", "x")

            git("init", "-q", "-b", "one"), commit(BASE)
            git("switch", "-qc", "two"), commit(BASE + 'key.new\t{"n":1}\n')
            git("switch", "-q", "one"), commit(BASE + 'key.more\t{"m":1}\n')
            self.assertEqual(git("merge", "two").returncode, 1)
            run = subprocess.run([sys.executable, merge_schemas.__file__], cwd=folder, capture_output=True, text=True)
            self.assertEqual(run.returncode, 0, run.stdout + run.stderr)
            self.assertEqual(file.read_text(), BASE + 'key.more\t{"m":1}\nkey.new\t{"n":1}\n')
            self.assertEqual(git("diff", "--name-only", "--diff-filter=U").stdout, "")


if __name__ == "__main__":
    unittest.main()

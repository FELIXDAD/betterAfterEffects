"""Tests for prepush-check.sh: `python3 -m unittest discover -s tools/git`."""

import os
import subprocess
import tempfile
import unittest
from pathlib import Path

CHECK = Path(__file__).resolve().parent / "prepush-check.sh"
OURS = "1+owner@users.noreply.github.com"
THEIRS = "somebody.else@gmail" + ".com"


class PrepushCheck(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        self.repo = self.root / "clone"
        (self.root / "bin").mkdir()
        self.environment = {
            **os.environ,
            "PATH": f"{self.root / 'bin'}:{os.environ['PATH']}",
            "GIT_CONFIG_GLOBAL": "/dev/null",
            "GIT_CONFIG_SYSTEM": "/dev/null",
        }
        self.git("init", "-q", str(self.root / "github"), "--bare", at=self.root)
        self.git("clone", "-q", str(self.root / "github"), str(self.repo), at=self.root)
        self.git("config", "user.name", "owner")
        self.git("config", "user.email", OURS)
        self.commit("a.txt", "one\n")
        self.git("push", "-q", "origin", "HEAD:main")
        self.git("fetch", "-q", "origin")

    def git(self, *arguments, at=None):
        subprocess.run(["git", *arguments], cwd=at or self.repo, env=self.environment, check=True,
                       capture_output=True)

    def commit(self, name, text, author=None):
        (self.repo / name).write_text(text)
        self.git("add", name)
        self.git("commit", "-q", "-m", f"change {name}", *(["--author", author] if author else []))

    def github(self, author, has_it=True):
        """A `gh` that knows one pull request, of `author` ("": the owner's); `has_it`: with the
        commit it is asked about. `None`: GitHub does not answer."""
        program = self.root / "bin" / "gh"
        commits = "git rev-parse HEAD" if has_it else "echo 0123456789"
        lines = ["#!/bin/sh", 'case "$*" in']
        if author is None:
            lines += ["*) exit 1 ;;"]
        lines += [
            "*search/issues*) echo 7 ;;",
            f"*pulls/7/commits*) {commits} ;;",
            f"*pulls/7*) printf '%s' '{author}' ;;",
            "esac",
        ]
        program.write_text("\n".join(lines) + "\n")
        program.chmod(0o755)

    def check(self):
        head = subprocess.run(["git", "rev-parse", "HEAD"], cwd=self.repo, env=self.environment,
                              check=True, capture_output=True, text=True).stdout.strip()
        done = subprocess.run(["bash", str(CHECK), "--sha", head, "work"], cwd=self.repo,
                              env=self.environment, capture_output=True, text=True)
        return done.returncode, done.stdout + done.stderr

    def test_ours_passes_and_a_home_folder_does_not(self):
        self.github(None)
        self.commit("b.txt", "nothing of anybody\n")
        self.assertEqual(self.check()[0], 0)
        self.commit("b.txt", "in /Users/" + "realname/project\n")
        code, said = self.check()
        self.assertEqual(code, 1)
        self.assertIn("realname", said)

    def test_an_outside_authors_own_address_passes(self):
        self.commit("b.txt", "their work\n", f"Somebody <{THEIRS}>")
        self.github("somebody")
        code, said = self.check()
        self.assertEqual(code, 0, said)

    def test_it_does_not_without_a_pull_request_or_an_answer(self):
        self.commit("b.txt", "their work\n", f"Somebody <{THEIRS}>")
        # The owner's pull request; one without this very commit; no answer.
        for known in (("",), ("somebody", False), (None,)):
            self.github(*known)
            code, said = self.check()
            self.assertEqual(code, 1, said)
            self.assertIn(THEIRS, said)

    def test_what_the_outside_commit_changes_is_looked_at(self):
        self.github("somebody")
        for text in ("in /Users/" + "realname/project\n", "write to another.one@qq" + ".com\n"):
            self.commit("b.txt", text, f"Somebody <{THEIRS}>")
            code, said = self.check()
            self.assertEqual(code, 1, said)
            self.assertIn(text.split()[-1].split("/")[-2] if "/" in text else "another.one", said)
            self.assertNotIn(THEIRS, said)
            self.git("reset", "-q", "--hard", "HEAD~1")

    def test_ours_is_not_let_through_with_a_private_address(self):
        self.github("somebody")
        self.git("config", "user.email", THEIRS)
        self.commit("b.txt", "our work\n")
        self.assertEqual(self.check()[0], 1)


if __name__ == "__main__":
    unittest.main()

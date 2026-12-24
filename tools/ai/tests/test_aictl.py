"""aictl ends Illustrator only when it is told to, and never where unsaved work is known of (macOS).

    python3 tools/ai/tests/test_aictl.py

Without Illustrator: a program of the same name stands in for it, and this one for the runner in it.
Takes about a minute and a half.
"""

import json
import os
import re
import subprocess
import tempfile
import threading
import time
import unittest

AICTL = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "aictl")
PLIST = """<?xml version="1.0"?><plist version="1.0"><dict>
<key>CFBundleShortVersionString</key><string>30.0.0</string></dict></plist>"""


class Fake:
    """An Illustrator with `documents`, that `answers` or not; aictl started it, as far as aictl knows."""

    def __init__(self, folder, documents=(), answers=True):
        self.documents, self.answers, self.hangs = list(documents), answers, False
        self.state = os.path.join(folder, "state")
        app = os.path.join(folder, "Adobe Illustrator.app")
        program = os.path.join(app, "Contents", "MacOS", "Adobe Illustrator")
        for made in (os.path.dirname(program), os.path.join(self.state, "queue"), os.path.join(folder, "home")):
            os.makedirs(made)
        with open(os.path.join(app, "Contents", "Info.plist"), "w") as plist:
            plist.write(PLIST)
        source = b"#include <unistd.h>\nint main(void) { for (;;) sleep(1000); }"
        subprocess.run(["cc", "-x", "c", "-", "-o", program], input=source, check=True)
        self.process = subprocess.Popen([program])
        self.state = os.path.realpath(self.state)
        self.write("aictl.pid", str(self.process.pid))
        time.sleep(1.1)
        self.write("ready.json", "{}")
        self.environment = {
            **os.environ, "AI_APP": app, "BAE_AI_STATE": self.state, "HOME": os.path.join(folder, "home"),
            "BAE_AI_FROZEN_CHECKS": "2", "BAE_AI_STOP_ASKS": "6",
        }
        threading.Thread(target=self.run, daemon=True).start()

    def write(self, name, text):
        with open(os.path.join(self.state, name), "w") as file:
            file.write(text)

    def run(self):
        while self.process.poll() is None:
            self.write("runner.json", "{}")
            queue = os.path.join(self.state, "queue")
            for name in [n for n in os.listdir(queue) if n.endswith(".req") and self.answers]:
                with open(os.path.join(queue, name)) as job:
                    script = json.load(job)["script"]
                os.rename(os.path.join(queue, name), os.path.join(queue, name[:-3] + "taken"))
                with open(script) as text:
                    self.script(text.read())
            time.sleep(0.2)

    def script(self, text):
        """What a script of aictl's does there."""
        out = re.search(r'new File\("(.*)\.tmp"\)', text)[1]
        job = re.search(r"result-(.*)\.json", out)[1]
        assert f'f.write("{job}\\n")' in text and 'f.write("end\\n")' in text, text
        self.write("documents.txt", "".join(f"{line}\n" for line in [job, *self.documents, "end"]))
        if self.hangs:
            self.answers = False
            return
        if "app.quit()" in text:
            unsaved = any(d.startswith("unsaved") for d in self.documents)
            if not unsaved or "&& 1 != 1" in text:
                self.process.terminate()
                self.process.wait()
                return
        with open(out, "w") as result:
            result.write('{"ok": true, "value": "1", "error": null, "ms": 1}')

    def aictl(self, *args):
        ran = subprocess.run([AICTL, *args], env=self.environment, stdout=subprocess.PIPE,
                             stderr=subprocess.STDOUT, text=True, timeout=120)
        return ran.returncode, ran.stdout

    def lives(self):
        return self.process.poll() is None


SAVED, UNSAVED = "saved\ta.ai\t/a.ai", "unsaved\tb.ai\t/b.ai"


class Aictl(unittest.TestCase):
    def illustrator(self, *documents, answers=True):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        fake = Fake(folder.name, documents, answers)
        self.addCleanup(fake.process.kill)
        return fake

    def test_a_script_runs(self):
        ai = self.illustrator(SAVED)
        code, said = ai.aictl("eval", "1")
        self.assertEqual((code, ai.lives()), (0, True), said)

    def test_no_answer_is_only_reported(self):
        ai = self.illustrator(answers=False)
        code, said = ai.aictl("eval", "1")
        self.assertEqual((code, ai.lives()), (3, True), said)
        self.assertIn('"recovered": false', said)
        self.assertIn("open documents: not known", said)
        # Nor does the script run once Illustrator wakes up.
        self.assertEqual(os.listdir(os.path.join(ai.state, "queue")), [])
        # Told to, but nobody knows what is open.
        code, said = ai.aictl("eval", "1", "--kill")
        self.assertEqual((code, ai.lives()), (3, True), said)
        code, said = ai.aictl("eval", "1", "--timeout", "2")
        self.assertEqual((code, ai.lives()), (4, True), said)

    def test_a_script_that_hangs(self):
        ai = self.illustrator(SAVED, UNSAVED)
        ai.hangs = True
        code, said = ai.aictl("eval", "1", "--kill")
        self.assertEqual((code, ai.lives()), (3, True), said)
        self.assertIn("  unsaved\tb.ai", said)
        ai = self.illustrator(SAVED)
        ai.hangs = True
        code, said = ai.aictl("eval", "1", "--kill")
        self.assertEqual((code, ai.lives()), (3, False), said)
        self.assertIn('"recovered": true', said)
        self.assertLess(said.index("  saved\ta.ai"), said.index('"recovered"'))

    def test_stop_quits(self):
        ai = self.illustrator(SAVED)
        code, said = ai.aictl("stop")
        self.assertEqual((code, ai.lives()), (0, False), said)
        self.assertIn("has quit", said)

    def test_stop_keeps_unsaved_documents(self):
        ai = self.illustrator(SAVED, UNSAVED)
        for more in ([], ["--kill"]):
            code, said = ai.aictl("stop", *more)
            self.assertEqual((code, ai.lives()), (1, True), said)
            self.assertIn("  unsaved\tb.ai", said)
        code, said = ai.aictl("stop", "--discard")
        self.assertEqual((code, ai.lives()), (0, False), said)

    def test_stop_without_an_answer(self):
        ai = self.illustrator(SAVED)
        ai.aictl("eval", "1")
        ai.answers = False
        code, said = ai.aictl("stop")
        self.assertEqual((code, ai.lives()), (1, True), said)
        code, said = ai.aictl("stop", "--kill")
        self.assertEqual((code, ai.lives()), (0, False), said)
        self.assertLess(said.index("  saved\ta.ai"), said.index("ended by force"))


if __name__ == "__main__":
    unittest.main()

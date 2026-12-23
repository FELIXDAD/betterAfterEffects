from http.server import ThreadingHTTPServer
import os
from pathlib import Path
import re
import subprocess
import tempfile
import threading
import unittest
from unittest.mock import patch

import server


def items():
    return {x["id"]: x for x in server.snapshot()["items"]}


class RenameTest(unittest.TestCase):
    def test_report_renames_and_regroups_existing_items(self):
        with tempfile.TemporaryDirectory() as tmp, patch.object(server, "DB", Path(tmp) / "board.db"):
            server.initialize()
            self.assertTrue(server.report(dict(item="new-thing", agent="A", status="done")))
            self.assertEqual((items()["new-thing"]["name"], items()["new-thing"]["module"]),
                             ("new-thing", "新增能力"))
            # A name alone renames at once, keeps the status and adds no activity.
            feed = server.snapshot()["activity"]
            self.assertTrue(server.report(dict(item="new-thing", agent="A", status="done", name="新名字")))
            row = items()["new-thing"]
            self.assertEqual((row["name"], row["module"], row["status"]), ("新名字", "新增能力", "done"))
            self.assertEqual(server.snapshot()["activity"], feed)
            self.assertFalse(server.report(dict(item="new-thing", agent="A", status="done", name="新名字")))
            # A group moves it; reports without name or group leave both alone.
            self.assertTrue(server.report(dict(item="new-thing", agent="A", status="done", module="其他分组")))
            self.assertTrue(server.report(dict(item="new-thing", agent="B", status="doing", note="继续")))
            row = items()["new-thing"]
            self.assertEqual((row["name"], row["module"], row["status"]), ("新名字", "其他分组", "doing"))
            # Name, group and status in one report.
            server.report(dict(item="new-thing", agent="B", status="done", name="改好了", module="新增能力"))
            row = items()["new-thing"]
            self.assertEqual((row["name"], row["module"], row["status"]), ("改好了", "新增能力", "done"))
            # Listed items are renamed too; at restart the release list names them again.
            server.report(dict(item="bug-audio-stop", agent="A", status="todo", name="临时名字"))
            self.assertEqual(items()["bug-audio-stop"]["name"], "临时名字")
            server.initialize()
            self.assertEqual(items()["bug-audio-stop"]["name"], "停止后音频仍在播放")
            # The board's own items can be renamed as well.
            server.report(dict(item="board-thing", agent="A", status="doing"))
            server.report(dict(item="board-thing", agent="A", status="done", name="看板改动"))
            row = items()["board-thing"]
            self.assertEqual((row["kind"], row["name"], row["status"]), ("tool", "看板改动", "done"))

    def test_effects_and_parity_slots_keep_their_names(self):
        with tempfile.TemporaryDirectory() as tmp, patch.object(server, "DB", Path(tmp) / "board.db"):
            server.initialize()
            before = items()
            effect = next(x for x in before.values() if x["kind"] == "effect")
            server.report(dict(item=effect["id"], agent="A", status="done", name="别的名字", module="别的分组"))
            server.report(dict(item="ae-400-3-fix", agent="A", status="done", name="别的名字"))
            after = items()
            self.assertEqual((after[effect["id"]]["name"], after[effect["id"]]["module"]),
                             (effect["name"], effect["module"]))
            self.assertEqual(after["ae-400-3-fix"]["name"], before["ae-400-3-fix"]["name"])

    def test_only_closed_prs_fall_back_to_the_report(self):
        with tempfile.TemporaryDirectory() as tmp, patch.object(server, "DB", Path(tmp) / "board.db"):
            server.initialize()
            closed = dict(number=862, status="closed", updated_at="1", title="", body="", merged_at=None)
            server.apply_github(dict(pulls=[closed], issues=[]))
            server.report(dict(item="pushed-to-dev", agent="A", status="todo", pr=862))
            self.assertEqual(items()["pushed-to-dev"]["status"], "todo")
            server.report(dict(item="pushed-to-dev", agent="leader", status="done", note="直接推到 dev"))
            self.assertEqual(items()["pushed-to-dev"]["status"], "done")
            # A live PR drives the badge again.
            ready = dict(closed, number=900, status="ready")
            server.apply_github(dict(pulls=[ready], issues=[]))
            server.report(dict(item="pushed-to-dev", agent="A", status="done", pr=900))
            self.assertEqual(items()["pushed-to-dev"]["status"], "ready")


class ManifestTest(unittest.TestCase):
    def test_current_release_names_are_readable(self):
        manifest = server.HERE / server.BOARD["releases"][server.BOARD["milestone"]]
        seen = set()
        for line in manifest.read_text(encoding="utf-8").splitlines():
            module, item, name, status, *_ = line.split("\t")
            self.assertNotIn(item, seen, item)
            seen.add(item)
            self.assertTrue(module and name, item)
            self.assertIn(status, ("todo", "doing", "done"), item)
            # A readable name, not an ID.
            self.assertNotEqual(name, item)
            self.assertIsNone(re.search(r"[a-z0-9]+(?:-[a-z0-9]+)+", name), item)

    def test_board_items_in_the_list_are_tools(self):
        with tempfile.TemporaryDirectory() as tmp, patch.object(server, "DB", Path(tmp) / "board.db"):
            server.initialize()
            rows = items()
            self.assertEqual(rows["board-direct-done"]["kind"], "tool")
            self.assertTrue(all(x["kind"] == "milestone" for x in rows.values()
                                if x["release"] == "0.2.0" and not x["id"].startswith("board-")))


class ReportScriptTest(unittest.TestCase):
    def test_report_sh_passes_name_and_group(self):
        script = server.HERE / "report.sh"
        with tempfile.TemporaryDirectory() as tmp, patch.object(server, "DB", Path(tmp) / "board.db"), \
                patch.object(server, "BASIC", "Basic test", create=True), \
                patch.object(server, "BEARER", "Bearer test-token", create=True):
            server.initialize()
            httpd = ThreadingHTTPServer(("127.0.0.1", 0), server.Handler)
            threading.Thread(target=httpd.serve_forever, daemon=True).start()
            self.addCleanup(httpd.server_close)
            self.addCleanup(httpd.shutdown)
            conf = Path(tmp) / ".config/bae-board"
            conf.mkdir(parents=True)
            (conf / "env").write_text(f"BAE_BOARD_URL=http://127.0.0.1:{httpd.server_port}\n"
                                      "BAE_BOARD_TOKEN=test-token\n", encoding="utf-8")
            env = {k: v for k, v in os.environ.items() if k != "MSYSTEM"}
            env.update(HOME=tmp, BAE_BOARD_AGENT="tester")

            def run(*args):
                return subprocess.run(["bash", str(script), *args], env=env, cwd=tmp,
                                      capture_output=True, text=True, timeout=30)

            done = run("--name", "脚本起的名字", "--module", "脚本分组", "script-item", "done", "", "备注")
            self.assertEqual(done.returncode, 0, done.stderr)
            row = items()["script-item"]
            self.assertEqual((row["name"], row["module"], row["status"], row["note"], row["agent"]),
                             ("脚本起的名字", "脚本分组", "done", "备注", "tester"))
            # Without the options nothing about the label changes.
            again = run("script-item", "doing", "12", "--name", "改名")
            self.assertEqual(again.returncode, 0, again.stderr)
            row = items()["script-item"]
            self.assertEqual((row["name"], row["module"], row["status"], row["prs"]),
                             ("改名", "脚本分组", "doing", [12]))
            plain = run("script-item", "done")
            self.assertEqual(plain.returncode, 0, plain.stderr)
            self.assertEqual(items()["script-item"]["name"], "改名")
            for bad in (("--name",), ("only-item",), ("item", "finished")):
                self.assertEqual(run(*bad).returncode, 2, bad)


if __name__ == "__main__":
    unittest.main()

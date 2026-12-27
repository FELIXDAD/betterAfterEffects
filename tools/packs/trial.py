#!/usr/bin/env python3
"""Makes a package of a pack that is not released yet, for people to try, on GitHub.

    python3 tools/packs/trial.py bpr                 what is in dev-0.3 now
    python3 tools/packs/trial.py bpr --from HEAD     what is here, committed
    python3 tools/packs/trial.py bpr --to ~/Desktop  waits and puts the package there

What can be done in it, and what not yet, is in docs/trial/bpr.md: look at that first, it is what
people read. The package gets `BPR-试用-2026-12-27-x86_64-windows.zip` as its name, and is tried
beside a released BAE (tools/windows/trial_beside_bae.py) before it goes anywhere.
"""

import argparse
import datetime
import json
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
WORKFLOW = "trial.yml"
UNWRITTEN = "发包之前"


def run(*command):
    return subprocess.run(command, cwd=ROOT, check=True, capture_output=True, text=True).stdout.strip()


def runs(branch, commit):
    """The runs there are for `commit` on `branch`."""
    listed = run("gh", "run", "list", "--workflow", WORKFLOW, "--branch", branch, "--json", "databaseId,headSha,url")
    return [r for r in json.loads(listed) if r["headSha"] == commit]


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("app", choices=["bai", "bpr", "bps"])
    p.add_argument("--from", dest="source", default="origin/dev-0.3", metavar="COMMIT")
    p.add_argument("--day", default=datetime.date.today().isoformat())
    p.add_argument("--to", type=Path, metavar="FOLDER")
    args = p.parse_args()
    if args.source.startswith("origin/"):
        run("git", "fetch", "--quiet", "origin")
    commit = run("git", "rev-parse", f"{args.source}^{{commit}}")
    note = run("git", "show", f"{commit}:docs/trial/{args.app}.md")
    if UNWRITTEN in note:
        print(f"docs/trial/{args.app}.md does not say yet what can be done in it.", file=sys.stderr)
    branch = f"trial/{args.app}-{args.day}"
    subprocess.run(["git", "push", "--force", "origin", f"{commit}:refs/heads/{branch}"], cwd=ROOT, check=True)
    for _ in range(20):
        time.sleep(3)
        found = runs(branch, commit)
        if found:
            break
    else:
        sys.exit(f"nothing runs for {branch}: is .github/workflows/{WORKFLOW} in it?")
    number = str(found[0]["databaseId"])
    print(f"{args.app.upper()} of {args.day}: run {number}, {found[0]['url']}")
    if args.to:
        while json.loads(run("gh", "run", "view", number, "--json", "status"))["status"] != "completed":
            time.sleep(300)
        name = f"{args.app}-trial-{args.day}"
        run("gh", "run", "download", number, "--name", name, "--dir", str(args.to.expanduser()))
        good = json.loads(run("gh", "run", "view", number, "--json", "conclusion"))["conclusion"]
        print(f"{args.to}: the package. Beside BAE: {good}.")
        sys.exit(good != "success")


if __name__ == "__main__":
    main()

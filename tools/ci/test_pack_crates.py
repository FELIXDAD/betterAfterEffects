"""Each program has the library of its own workspace and of no other: what BAI, BPR and BPS share
with BAE is in crates that know none of the four. Asks nobody and compiles nothing."""
import json, subprocess, unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
WORKSPACES = {"bae": "bae-ui-motion", "bai": "bae-ui-draw", "bpr": "bae-ui-edit", "bps": "bae-ui-photo"}
SHARED = ("bae-host", "bae-shell", "bae-ui", "bae-ui-panels", "bae-ui-artwork", "bae-ui-collab")


def needs():
    """The crates here that each one here is linked with, by name: not what only its tests have,
    nor what it has only when asked."""
    said = subprocess.run(
        ["cargo", "metadata", "--no-deps", "--format-version", "1"], cwd=ROOT, capture_output=True, check=True)
    return {
        package["name"]: {d["name"] for d in package["dependencies"] if d["kind"] != "dev" and not d["optional"]}
        for package in json.loads(said.stdout)["packages"]
    }


class PackCrates(unittest.TestCase):
    def ways(self, needs, start):
        """What `start` is linked with, and by which way each comes in."""
        ways, waiting = {start: start}, [start]
        while waiting:
            crate = waiting.pop()
            for other in needs[crate]:
                if other in needs and other not in ways:
                    ways[other] = f"{ways[crate]} > {other}"
                    waiting.append(other)
        return ways

    def test_a_program_has_no_other_ones_workspace(self):
        needs_ = needs()
        for start in [*WORKSPACES, *SHARED]:
            if start not in needs_:
                continue  # (Not there yet.)
            ways = self.ways(needs_, start)
            self.assertGreater(len(ways), 3, start)
            own = WORKSPACES.get(start)
            self.assertEqual([ways[w] for w in WORKSPACES.values() if w in ways and w != own], [])
            self.assertTrue(own is None or own in ways, start)


if __name__ == "__main__":
    unittest.main()

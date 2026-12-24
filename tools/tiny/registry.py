"""Collect registries in the same clean checkout and job as the release build."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile


def digest(binary):
    hasher = hashlib.sha256()
    with binary.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1 << 20), b""):
            hasher.update(chunk)
    return hasher.hexdigest()


def sidecar(binary):
    return binary.with_name(binary.name + ".tiny.json")


def collect(binary):
    source = Path("apps/bae/src/ui_text.rs")
    subprocess.run(["git", "diff", "--exit-code", "--quiet", "HEAD", "--",
                    "apps", "crates", "vendor", "Cargo.*", ".cargo"], check=True)
    original = source.read_bytes()
    code = Path(__file__).with_suffix(".rs").read_bytes()
    with tempfile.TemporaryDirectory() as tmp:
        output = Path(tmp).resolve() / "registry.json"
        env = dict(os.environ, TINY_REGISTRY=str(output), BAE_HOME=str(output.parent / "home"))
        try:
            source.write_bytes(original + b"\n" + code)
            subprocess.run(["cargo", "test", "--locked", "-p", "bae", "--bin", "bae", "--",
                            "ui_text::tiny_registry", "--exact"], env=env, check=True)
        finally:
            source.write_bytes(original)
        groups = json.loads(output.read_bytes())
    print({name: len(values) for name, values in groups.items()})
    data = {"sha256": digest(binary), "registry": groups}
    sidecar(binary).write_text(json.dumps(data, ensure_ascii=False), encoding="utf-8")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    collect(parser.parse_args().binary.resolve(strict=True))

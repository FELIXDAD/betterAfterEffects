"""Compare two BAE release programs on the same host. See README.md."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import zlib

from registry import digest, sidecar
from same import behaviour, where

HERE = Path(__file__).resolve().parent
REGISTRY = ("commands", "mcp.catalog", "effects", "parameters", "menus", "shortcuts",
            "translations", "labels", "import", "export")
LIVE = ("cli", "mcp", "script", "app.effects")


def canonical(value):
    # Type changes (e.g. false -> 0) matter. Preserve array order.
    return json.dumps(value, ensure_ascii=False, sort_keys=True, allow_nan=False)


def indexed(entries, key):
    result = {}
    for entry in entries:
        name = entry[key]
        if not name or name in result:
            raise ValueError(f"missing or repeated {key}")
        result[name] = entry
    if not result:
        raise ValueError(f"empty {key} list")
    return result


def run(binary, home, *args, data=b""):
    env = dict(os.environ, BAE_HOME=str(home), NO_COLOR="1")
    # Clap derives Usage from argv[0]. Keep it fixed without moving either
    # release from its own helper, notices and shader directory.
    name = "bae.exe" if os.name == "nt" else "bae"
    process = subprocess.run([name, "--safe-mode", *args], executable=str(binary), env=env, input=data,
                             capture_output=True, timeout=180, cwd=home)
    if process.returncode:
        raise ValueError(f"{args[0]} exit {process.returncode}")
    return process.stdout


def mcp(binary, home, script, project=None):
    messages = [
        {"id": 1, "method": "initialize", "params": {
            "protocolVersion": "2025-11-25", "capabilities": {},
            "clientInfo": {"name": "tiny", "version": "1"}}},
        {"method": "notifications/initialized"},
        {"id": 2, "method": "tools/list"},
        {"id": 3, "method": "tools/call", "params": {
            "name": "script_run", "arguments": {"source": script}}},
    ]
    data = b"".join((json.dumps({"jsonrpc": "2.0", **m}) + "\n").encode() for m in messages)
    args = ["--create", project] if project is not None else ["--no-autosave"]
    raw = run(binary, home, "mcp", "--permission", "any-layer", *args, data=data)
    replies = indexed([json.loads(line) for line in raw.splitlines()], "id")
    if set(replies) != {1, 2, 3} or any("result" not in m for m in replies.values()):
        raise ValueError("incomplete MCP response")
    tools = replies[2]["result"]
    if tools.get("nextCursor"):
        raise ValueError("incomplete tools/list")
    result = replies[3]["result"]
    if result.get("isError"):
        raise ValueError("script_run failed")
    answer = json.loads(result["content"][0]["text"])
    if not answer["ok"] or answer["output"].get("error"):
        raise ValueError("script failed")
    return indexed(tools["tools"], "name"), answer["output"]["result"]


def inventory(binary, home, body):
    groups = {}
    if sidecar(body).exists():
        data = json.loads(sidecar(body).read_bytes())
        if data["sha256"] != digest(body):
            raise ValueError("registry does not match executable")
        groups.update({k: data["registry"][k] for k in REGISTRY})
    groups["cli"] = {}
    for command in ("", "mcp", "render", "export-json", "pack", "plugin", "gpu-info"):
        args = [command] if command else []
        help_text = run(binary, home, *args, "--help").decode("utf-8")
        if not help_text.strip():
            raise ValueError("empty CLI output")
        groups["cli"][command or "bae"] = help_text
    groups["mcp"], values = mcp(binary, home, (HERE / "api.js").read_text("utf-8"))
    groups["script"] = values["api"]
    groups["app.effects"] = indexed(values["effects"], "matchName")
    return groups


def check_png(data):
    if not data.startswith(b"\x89PNG\r\n\x1a\n"):
        raise ValueError("not PNG")
    pos = 8
    chunks = []
    while pos + 12 <= len(data):
        size = int.from_bytes(data[pos:pos + 4], "big")
        end = pos + 8 + size
        if end + 4 > len(data) or zlib.crc32(data[pos + 4:end]) != int.from_bytes(data[end:end + 4], "big"):
            raise ValueError("truncated or corrupt PNG")
        chunks.append(data[pos + 4:pos + 8])
        pos = end + 4
    if (pos != len(data) or b"IDAT" not in chunks or
            chunks[0] != b"IHDR" or chunks[-1] != b"IEND"):
        raise ValueError("incomplete PNG")


def render(binary, home, project, comp, frame):
    out = home / f"frame-{frame}.png"
    run(binary, home, "render", project, "--comp", comp, "--frame", str(frame), "-o", out)
    data = out.read_bytes()
    check_png(data)
    return data


def frame_diff(left, right):
    if left == right:
        return "相同"
    offset = next((i for i, pair in enumerate(zip(left, right)) if pair[0] != pair[1]),
                  min(len(left), len(right)))
    return f"首个不同字节 {offset}（从 0 起）"


def diff(left, right):
    keys = sorted(left.keys() | right.keys())
    return {key: ("新增" if key not in left else "缺失" if key not in right else "改变")
            for key in keys if key not in left or key not in right
            or canonical(left[key]) != canonical(right[key])}


def compare(options, root):
    binaries = [options.base.resolve(strict=True), options.candidate.resolve(strict=True)]
    homes = [root / "base", root / "candidate"]
    for path in homes:
        path.mkdir()
    pairs = list(zip(binaries, homes))
    print("|项目|基线|候选|结果|")
    print("|---|---:|---:|---|")
    bodies = binaries.copy()
    if options.launcher:
        bodies[1] = binaries[1].parent / "program" / "bae.exe"
        if digest(bodies[0]) != digest(bodies[1]):
            raise ValueError("different launcher body")
        print("|启动器|无|同一程序主体|注册表共用，仅比较启动路径|")
    sizes = [binary.stat().st_size for binary in binaries]
    if options.launcher:
        sizes[1] += bodies[1].stat().st_size
    print(f"|程序字节|{sizes[0]}|{sizes[1]}|{sizes[1] - sizes[0]:+d}|")
    left, right = [inventory(*pair, body) for pair, body in zip(pairs, bodies)]
    differences = {}
    missing = False
    for group in LIVE if options.live else REGISTRY + LIVE:
        a, b = left.get(group), right.get(group)
        if not a or not b:
            print(f"|{group}|{len(a or {})}|{len(b or {})}|缺测|")
            missing = True
            continue
        delta = diff(a, b)
        if delta:
            differences[group] = delta
        print(f"|{group}|{len(a)}|{len(b)}|{len(delta)} 项差异|")
    a, b = behaviour(binaries, root)
    delta = diff(*({k: v.hex() if isinstance(v, bytes) else v for k, v in side.items()} for side in (a, b)))
    if delta:
        differences["agent"] = {key: [what, *where(a.get(key), b.get(key))] for key, what in delta.items()}
    print(f"|agent 常做的事|{len(a)}|{len(b)}|{len(delta)} 项差异|")
    project = options.project
    if not project:
        project = root / "tiny.bae"
        _, count = mcp(*pairs[0], (HERE / "scene.js").read_text("utf-8"), project)
        if count != 2 or not project.is_file():
            raise ValueError("fixture creation failed")
    project = project.resolve(strict=True)
    expected = digest(project)
    hashes = set()
    for frame in options.frames:
        a, b = [render(*pair, project, options.comp, frame) for pair in pairs]
        if expected != digest(project):
            raise ValueError("input project changed")
        hashes.add(hashlib.sha256(a).digest())
        result = frame_diff(a, b)
        if a != b:
            differences[f"frame {frame}"] = result
        print(f"|PNG {frame} 字节|{len(a)}|{len(b)}|{result}|")
    if not options.project and len(hashes) != len(options.frames):
        raise ValueError("generated scene did not animate")
    if differences:
        print("\n~~~json")
        print(json.dumps(differences, ensure_ascii=False, indent=2))
        print("~~~")
    return 2 if missing else int(bool(differences))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("base", type=Path)
    parser.add_argument("candidate", type=Path)
    parser.add_argument("--project", type=Path)
    parser.add_argument("--launcher", action="store_true",
                        help="test the Windows front process with a byte-identical program/bae.exe")
    parser.add_argument("--live", action="store_true",
                        help="only what the two programs themselves show, without the lists taken at build time")
    parser.add_argument("--comp", default="Tiny")
    parser.add_argument("--frames", nargs="+", type=int, default=[0, 17])
    options = parser.parse_args()
    if len(set(options.frames)) != len(options.frames):
        parser.error("duplicate frame")
    try:
        with tempfile.TemporaryDirectory() as tmp:
            return compare(options, Path(tmp).resolve())
    except (OSError, KeyError, IndexError, TypeError, ValueError, subprocess.TimeoutExpired) as error:
        reason = str(error) if type(error) is ValueError else type(error).__name__
        print(f"|检查中断|—|—|{reason}|")
        return 2


if __name__ == "__main__":
    sys.exit(main())

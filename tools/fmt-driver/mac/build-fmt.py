# Builds FMT's CEP extension on macOS as tools/Build.ps1 does (the CEP part:
# the jsxinc payload and the panel files; no native effects or Windows workers).
# python3 -I build-fmt.py <felix-motion-toolbox checkout> <output folder>
import json, os, re, sys

root, out = sys.argv[1], sys.argv[2]
build = open(os.path.join(root, "tools/Build.ps1"), encoding="utf-8-sig").read()
meta = json.load(open(os.path.join(root, "toolbox.json"), encoding="utf-8-sig"))
order = re.findall(r"'(src/[^']+\.jsxinc)'", build[build.index("$sourceOrder"):build.index("$distFolder")])
block = build[build.index("$cepFiles = [ordered]@{"):]
block = block[:block.index("\n}")]
files = dict((k, v) for k, v in re.findall(r"'([^']+)' = '([^']+)'", block))
bridge = re.search(r"\$vectorBridgeFiles = @\(([^)]*)\)", build).group(1)
for f in re.findall(r"'([^']+)'", bridge):
    files["vector-bridge/" + f] = "standalone/vector-bridge/" + f
shadow = open(os.path.join(root, "src/resources/drop-shadow.ffx"), "rb").read().hex()

def subst(text):
    for k, v in (("__TOOLBOX_VERSION__", meta["version"]), ("__LOADER_VERSION__", meta["loaderVersion"]),
                 ("__DROP_SHADOW_PRESET_HEX__", shadow), ("__UPDATE_SERVER_ID__", meta["update"]["serverId"]),
                 ("__UPDATE_PORT__", str(meta["update"]["port"])), ("__ONLINE_CHANNEL_URL__", meta["update"]["onlineChannelUrl"]),
                 ("__TAILSCALE_DIAGNOSTIC_URL__", meta["update"].get("tailscaleDiagnosticUrl", ""))):
        text = text.replace(k, str(v))
    return text

payload = ""
for rel in order:
    text = subst(open(os.path.join(root, rel), encoding="utf-8-sig").read())
    payload += text if text.endswith("\n") else text + "\r\n"
for target, source in files.items():
    text = open(os.path.join(root, source), encoding="utf-8-sig").read()
    if target == "vector-bridge/panel/index.html":
        text = text.replace('data-module-root=""', 'data-module-root="vector-bridge"').replace("Felix Vector Bridge", "Felix Motion Toolbox")
    path = os.path.join(out, target)
    os.makedirs(os.path.dirname(path), exist_ok=True)
    open(path, "w", encoding="utf-8").write(subst(text))
os.makedirs(os.path.join(out, "jsx"), exist_ok=True)
open(os.path.join(out, "jsx/FelixMotionToolbox.jsxinc"), "w", encoding="utf-8").write(payload)
print("FMT", meta["version"], "->", out, len(order), "sources,", len(files), "files")

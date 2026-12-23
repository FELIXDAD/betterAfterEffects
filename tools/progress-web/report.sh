#!/usr/bin/env bash
set -eu
usage() {
  echo '用法：report.sh [--name 名字] [--module 分组] <item-id> <doing|done|todo> [PR号] [备注]' >&2
  exit 2
}
name='' module='' positional=()
while [[ $# -gt 0 ]]; do
  case "$1" in
    --name) [[ $# -ge 2 ]] || usage; name=$2; shift 2 ;;
    --module) [[ $# -ge 2 ]] || usage; module=$2; shift 2 ;;
    *) positional+=("$1"); shift ;;
  esac
done
set -- ${positional[@]+"${positional[@]}"}
if [[ $# -lt 2 || $# -gt 4 ]]; then
  usage
fi
case "$2" in doing|done|todo) ;; *) exit 2 ;; esac
if [[ -n "${MSYSTEM:-}" ]] && command -v powershell.exe >/dev/null; then
  args=(-Item "$1" -Status "$2")
  if [[ -n "${3:-}" ]]; then args+=(-Pr "$3"); fi
  if [[ -n "${4:-}" ]]; then args+=(-Note "$4"); fi
  if [[ -n "$name" ]]; then args+=(-Name "$name"); fi
  if [[ -n "$module" ]]; then args+=(-Module "$module"); fi
  MSYS2_ARG_CONV_EXCL='*' exec powershell.exe -NoProfile -ExecutionPolicy Bypass -File "$(cygpath -w "$(dirname "$0")/report.ps1")" "${args[@]}"
fi
BAE_REPORT_NAME=$name BAE_REPORT_MODULE=$module exec python3 - "$@" <<'PY'
import json, os, socket, subprocess, sys, urllib.request, urllib.error
from pathlib import Path
cfg = dict(line.split("=", 1) for line in (Path.home()/".config/bae-board/env").read_text().splitlines() if "=" in line)
branch = subprocess.run(["git","branch","--show-current"], capture_output=True, text=True).stdout.strip()
item, status, *extra = sys.argv[1:]
data = dict(agent=os.getenv("BAE_BOARD_AGENT") or cfg.get("BAE_BOARD_AGENT") or (socket.gethostname()+"/"+(branch or "worker")), item=item, status=status)
data.update(zip(("pr","note"),extra))
for key in ("name", "module"):
    if os.environ["BAE_REPORT_" + key.upper()]:
        data[key] = os.environ["BAE_REPORT_" + key.upper()]
req = urllib.request.Request(cfg["BAE_BOARD_URL"].rstrip("/")+"/api/report", json.dumps(data).encode(),
    {"Authorization":"Bearer "+cfg["BAE_BOARD_TOKEN"], "Content-Type":"application/json"})
try:
    with urllib.request.urlopen(req, timeout=15) as response:
        print(response.read().decode())
except urllib.error.HTTPError as error:
    sys.exit("汇报失败 HTTP %s %s" % (error.code,error.read().decode()))
PY

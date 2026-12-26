#!/usr/bin/env python3
"""Packs the folder that goes to the computer with Premiere (README.md).

  pack.py OUT --footage DIR --project FILE.prproj [--named DIR] [--plan FILE.json]

--footage  what footage.sh made
--project  what `cargo run -p bae-interop-edit --example premiere_effects` wrote
--named    the folder it was told the footage is in, if that was another
--plan     what to look at instead of everything: [{"step": "places_0", "look": [{"tag": "Wipe",
           "sequence": "Places", "slot": 3, "name": "Wipe", "where": "", "frames": [0, 12]}]}]
"""
import argparse, gzip, json, os, re, shutil, sys, zipfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
CHECK = HERE.parent / "check"

# The transitions to look at closely, in Premiere's Chinese and English. The first two are the
# dissolve that is asked with blend modes too.
CLOSE = """交叉溶解|Cross Dissolve
交叉溶解（旧版）|Cross Dissolve (Legacy)
渐隐为白色|Dip to White
渐隐为白色（旧版）|Dip to White (Legacy)
渐隐为黑色|Dip to Black
渐隐为黑色（旧版）|Dip to Black (Legacy)
渐隐为颜色|Dip to Color
胶片溶解|Film Dissolve
叠加溶解|Additive Dissolve
无叠加溶解|Non-Additive Dissolve
非叠加溶解|Non-Additive Dissolve
模糊溶解|Blur Dissolve
亮度淡化|Luma Fade
推|Push
滑动|Slide
滚动|Roll
拆分|Split
拆分（旧版）|Split (Legacy)
中心拆分|Center Split
线性擦除|Linear Wipe
径向擦除|Radial Wipe
径向擦除（旧版）|Radial Wipe (Legacy)
时钟式擦除|Clock Wipe
时钟擦除（旧版）|Clock Wipe (Legacy)
柔和擦除|Soft Wipe
双侧平推门|Barn Doors
插入|Inset
擦除|Wipe
带状擦除|Band Wipe
楔形擦除|Wedge Wipe
渐变擦除|Gradient Wipe
百叶窗|Venetian Blinds
盒形划像|Iris Box
交叉划像|Iris Cross
菱形划像|Iris Diamond
圆划像|Iris Round
带状滑动|Band Slide
交叉缩放|Cross Zoom
交叉缩放（旧版）|Cross Zoom (Legacy)
急摇|Whip
急摇（旧版）|Whip (Legacy)"""


def close():
    names = []
    for name in CLOSE.replace("\n", "|").split("|"):
        # (Brackets of either kind.)
        for form in (name, name.replace("（", " (").replace("）", ")"), name.replace("（", "(").replace("）", ")")):
            if form not in names:
                names.append(form)
    return names


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("out", type=Path)
    p.add_argument("--footage", type=Path, required=True)
    p.add_argument("--project", type=Path, required=True)
    p.add_argument("--named")
    p.add_argument("--plan", type=Path)
    a = p.parse_args()
    if a.out.exists():
        sys.exit(f"{a.out} is there already")
    files = a.out / "files"
    shutil.copytree(a.footage, files / "media")
    text = gzip.decompress(a.project.read_bytes()).decode("utf-8")
    text = re.sub(re.escape(a.named or str(a.footage.absolute())) + r"/([^<]*)", lambda m: "@ROOT@\\files\\media\\" + m[1], text)
    if left := re.findall(r"(?:/private/tmp|/tmp|/Users)/[^<\"]*", text):
        sys.exit(f"still names {sorted(set(left))[:3]}")
    (files / "effects.prproj.template").write_bytes(text.encode("utf-8"))
    script = (HERE / "effects.jsx").read_text(encoding="ascii")
    assert '"@CLOSE@"' in script
    script = script.replace('"@CLOSE@"', json.dumps(close()))
    if a.plan:
        script = script.replace('"@PLAN@"', json.dumps(json.loads(a.plan.read_text(encoding="utf-8"))))
    (a.out / "check.jsx").write_text(script, encoding="ascii")
    shutil.copy(HERE.parent / "panel" / "host.jsx", a.out)
    shutil.copy(HERE / "README.md", a.out)
    for f in ("run.ps1", "run.cmd"):
        shutil.copy(CHECK / f, a.out)
    shutil.copytree(CHECK / "extension", a.out / "extension")
    with zipfile.ZipFile(str(a.out) + ".zip", "w", zipfile.ZIP_DEFLATED) as z:
        for f in sorted(a.out.rglob("*")):
            if f.is_file():
                z.write(f, Path(a.out.name) / f.relative_to(a.out))
    print(f"{a.out}.zip: {os.path.getsize(str(a.out) + '.zip') / 1e6:.1f} MB")


main()

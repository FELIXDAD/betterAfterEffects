#!/usr/bin/env python3
"""A score for After Effects and BAE from the numbers measured here, by the formula Puget Systems publishes for its After Effects
benchmark. The scenes are ours, so it is no result of that benchmark, and not to be put beside those.

    score.py 0.2.3                       every number that goes in, and the scores
    score.py 0.2.3 ../../docs/images     also the pictures of the front page: score-zh-light.svg and three more

    2D score = geometric mean of the scenes' frames per second * 17,  3D * 21,  tracking * 10,
    overall = geometric mean of these * 100            (https://www.pugetsystems.com/pugetbench/creators/after-effects/)

Frames per second: of results/<version>.json (run.py), without the start of the program and the first frame, for both; of
tracking.json (tracking.py) 100 frames by the seconds until the result is there."""
import json, pathlib, statistics, sys

HERE = pathlib.Path(__file__).resolve().parent
THREE = {"scene-3d"}
FACTOR = {"2D": 17, "3D": 21, "tracking": 10}
INK = {
    "light": dict(text="#191919", soft="#666666", line="#d9d9d9", ae="#8c8c8c", bae="#257de0"),
    "dark": dict(text="#efefef", soft="#9c9c9c", line="#3a3a3a", ae="#7d7d7d", bae="#338ced"),
}


def scores(version):
    """{test: frames per second} and {score: points}, of After Effects and of BAE."""
    result, tracking = (json.loads((HERE / f).read_text()) for f in (f"results/{version}.json", "tracking.json"))
    said = []
    for export, seconds in (("ae", "After Effects 26.2.1"), (f"bae {version}", f"BAE {version}")):
        fps = {"2D": {}, "3D": {}, "tracking": {n: 100 / s for n, s in tracking["seconds"][seconds].items()}}
        for name, scene in result["scenes"].items():
            e = scene["export"][export]
            fps["3D" if name in THREE else "2D"][name] = (scene["frames"] - 1) / (e["median_total_s"] - e["median_one_frame_s"])
        points = {kind: statistics.geometric_mean(fps[kind].values()) * factor for kind, factor in FACTOR.items()}
        points["overall"] = statistics.geometric_mean(points.values()) * 100
        said.append(({n: f for of in fps.values() for n, f in of.items()}, points))
    return said


def card(ae, bae, version, folder):
    """The two overall scores large, side by side; below, small, what they are made of."""
    names = {"zh": dict(overall="总分", tracking="跟踪"), "en": dict(overall="overall score", tracking="Tracking")}
    alt = {"zh": "总分：BAE {}，After Effects {}", "en": "Overall score: BAE {}, After Effects {}"}
    number, width, height = lambda v: f"{v:,.0f}", 960, 262
    for lang in names:
        for mode, ink in INK.items():
            out = [f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width} {height}" width="{width}" height="{height}" role="img" '
                   f'aria-label="{alt[lang].format(number(bae["overall"]), number(ae["overall"]))}" '
                   'font-family="-apple-system, BlinkMacSystemFont, \'Segoe UI\', \'PingFang SC\', \'Microsoft YaHei\', \'Noto Sans CJK SC\', sans-serif">']
            text = lambda x, y, size, colour, what, more="": out.append(f'<text x="{x}" y="{y}" font-size="{size}" fill="{colour}"{more}>{what}</text>')
            for x, name, colour, points, words in ((0, f"BAE {version}", ink["bae"], bae, ink["text"]), (520, "After Effects 26.2.1", ink["ae"], ae, ink["soft"])):
                out.append(f'<rect x="{x}" y="12" width="14" height="14" rx="3" fill="{colour}"/>')
                text(x + 22, 25, 17, ink["text"], f'{name} <tspan fill="{ink["soft"]}" font-weight="400">{names[lang]["overall"]}</tspan>', ' font-weight="600"')
                text(x - 3, 118, 92, words, number(points["overall"]), ' font-weight="700" letter-spacing="-2"')
            out.append(f'<path d="M0 154.5H{width}" stroke="{ink["line"]}"/>')
            for x, kind in ((0, "2D"), (340, "3D"), (680, "tracking")):
                ratio = bae[kind] / ae[kind]
                text(x, 184, 15, ink["soft"], names[lang].get(kind, kind), ' font-weight="600"')
                for left, colour, points, words in ((x, ink["bae"], bae, ink["text"]), (x + 122, ink["ae"], ae, ink["soft"])):
                    out.append(f'<rect x="{left}" y="200" width="4" height="25" rx="2" fill="{colour}"/>')
                    text(left + 13, 224, 32, words, number(points[kind]), ' font-weight="700"')
                ratio = f"{ratio:.1f}" if ratio < 9.95 else f"{ratio:.0f}"
                text(x + 13, 250, 13, ink["soft"], {"zh": f"AE 的 {ratio} 倍", "en": f"{ratio}× After Effects"}[lang])
            out.append("</svg>\n")
            pathlib.Path(folder, f"score-{lang}-{mode}.svg").write_text("\n".join(out), encoding="utf-8")


if __name__ == "__main__":
    (ae_fps, ae), (bae_fps, bae) = scores(sys.argv[1])
    for n in ae_fps:
        print(f"{n:16}{ae_fps[n]:8.1f}{bae_fps[n]:8.1f} fps{bae_fps[n] / ae_fps[n]:7.1f} x")
    for kind in ("2D", "3D", "tracking", "overall"):
        print(f"{kind:16}{ae[kind]:8.0f}{bae[kind]:8.0f}    {bae[kind] / ae[kind]:7.1f} x")
    if len(sys.argv) > 2:
        card(ae, bae, sys.argv[1], sys.argv[2])

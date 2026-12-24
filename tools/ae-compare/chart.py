#!/usr/bin/env python3
"""The chart of the front page, from the measured numbers: seconds to render every frame, After Effects and BAE.

    chart.py results/0.2.3.json 0.2.3 ../../docs/images

Writes speed-zh-light.svg, speed-zh-dark.svg, speed-en-light.svg and speed-en-dark.svg."""
import json, sys

result, version, folder = json.load(open(sys.argv[1])), sys.argv[2], sys.argv[3]
# Scene: its name and what is in it, in Chinese and in English.
NAMES = {
    "shapes-text": (("形状和文字", "1080p，60 个图层都在动"), ("Shapes and text", "1080p, 60 moving layers")),
    "blur-shadow-4k": (("模糊加投影", "4K 图片，参数在动"), ("Blur and drop shadow", "4K picture, animated")),
    "nested": (("预合成套四层", "1080p"), ("Pre-comps, four deep", "1080p")),
    "video-4k": (("影片调色", "4K ProRes，三个调色效果"), ("Color correction", "4K ProRes, three effects")),
    "scene-3d": (("三维图层加灯光", "1080p，24 层，摄像机在动"), ("3D layers with lights", "1080p, 24 layers, moving camera")),
    "matte-blur": (("模糊过的轨道遮罩", "1080p，4 段影片"), ("Blurred track mattes", "1080p, 4 movies")),
    "blend-100": (("混合模式", "1080p，100 个图层"), ("Blending modes", "1080p, 100 layers")),
    "s-glow": (("蓝宝石 S_Glow", "1080p，两边用同一个插件"), ("Sapphire S_Glow", "1080p, the same plug-in in both")),
}
INK = {
    "light": dict(text="#191919", soft="#666666", line="#d9d9d9", ae="#8c8c8c", bae="#257de0"),
    "dark": dict(text="#efefef", soft="#9c9c9c", line="#3a3a3a", ae="#7d7d7d", bae="#338ced"),
}
WORDS = [
    dict(lang="zh", bae="BAE " + version, times="{} 倍", column="AE 用时是 BAE 的", unit="渲完全部帧要几秒，越短越好",
         alt="同一台电脑上，八个场景里 BAE 渲染都比 After Effects 快"),
    dict(lang="en", bae="BAE " + version, times="{}×", column="AE time ÷ BAE time", unit="Seconds to render every frame",
         alt="On the same computer BAE renders all eight scenes faster than After Effects"),
]
WIDTH, LEFT, RIGHT, TOP, ROW, BAR = 960, 270, 170, 58, 56, 15


def bar(x, y, width, colour):
    """Square at the baseline, round at its end."""
    r = min(4, width)
    return (f'<path d="M{x} {y}h{width - r:.1f}a{r} {r} 0 0 1 {r} {r}v{BAR - 2 * r}a{r} {r} 0 0 1 -{r} {r}h-{width - r:.1f}z" fill="{colour}"/>')


rows = []
for scene, names in NAMES.items():
    export = result["scenes"][scene]["export"]
    ae, bae = export["ae"]["median_total_s"], export["bae " + version]["median_total_s"]
    rows.append((ae / bae, names, ae, bae))
rows.sort(key=lambda row: -row[0])
most = max(row[2] for row in rows)
height = TOP + ROW * len(rows) + 6
scale = (WIDTH - LEFT - RIGHT - 52) / most
for number, words in enumerate(WORDS):
    for mode, ink in INK.items():
        out = [f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {WIDTH} {height}" width="{WIDTH}" height="{height}" role="img" aria-label="{words["alt"]}" '
               'font-family="-apple-system, BlinkMacSystemFont, \'Segoe UI\', \'PingFang SC\', \'Microsoft YaHei\', \'Noto Sans CJK SC\', sans-serif">']
        text = lambda x, y, size, colour, words, more="": out.append(f'<text x="{x:.1f}" y="{y:.1f}" font-size="{size}" fill="{colour}"{more}>{words}</text>')
        text(0, 20, 14, ink["soft"], words["unit"])
        x = LEFT
        for name, colour in (("After Effects 26.2.1", ink["ae"]), (words["bae"], ink["bae"])):
            out.append(f'<rect x="{x}" y="9" width="12" height="12" rx="3" fill="{colour}"/>')
            text(x + 18, 20, 14, ink["text"], name)
            x += 190
        text(WIDTH, 20, 14, ink["soft"], words["column"], ' text-anchor="end"')
        out.append(f'<path d="M{LEFT - .5} {TOP - 12}V{height - 6}" stroke="{ink["line"]}"/>')
        for i, (ratio, names, ae, bae) in enumerate(rows):
            y = TOP + ROW * i
            title, about = names[number]
            text(0, y + 12, 15, ink["text"], title, ' font-weight="600"')
            text(0, y + 30, 12.5, ink["soft"], about)
            for k, (value, colour) in enumerate(((ae, ink["ae"]), (bae, ink["bae"]))):
                top = y + k * (BAR + 2)
                out.append(bar(LEFT, top, value * scale, colour))
                text(LEFT + value * scale + 7, top + 12, 13, ink["text"] if k else ink["soft"], f"{value:.1f}" if value >= 1 else f"{value:.2f}", ' font-variant-numeric="tabular-nums"')
            text(WIDTH, y + 21, 18, ink["text"], words["times"].format(f"{ratio:.1f}" if ratio < 9.95 else f"{ratio:.0f}"), ' font-weight="700" text-anchor="end"')
        out.append("</svg>\n")
        open(f"{folder}/speed-{words['lang']}-{mode}.svg", "w", encoding="utf-8").write("\n".join(out))

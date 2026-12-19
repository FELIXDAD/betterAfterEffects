#!/usr/bin/env python3
"""Summarizes one render's plug-in timing log: BAE's `bae_aex::timing` lines
(`--log warn,bae_aex::timing=debug`) and the runners' (`BAE_AEX_TIMING=1`).

    BAE_AEX_TIMING=1 bae render … --log warn,bae_aex::timing=debug 2> log.txt
    timing_summary.py log.txt
"""
import re
import statistics as st
import sys

OWN = re.compile(r"frame at ([\d.e-]+) s \((\d+)x(\d+) \w+.*?\): starting frames ahead ([\d.]+) ms, looking for it ahead "
                 r"([\d.]+) ms, runner \(start\) ([\d.]+) ms, pixels to the frame memory \(GPU\) ([\d.]+) ms, plug-in in "
                 r"its runner ([\d.]+) ms, reading its output ([\d.]+) ms, all ([\d.]+) ms")
AHEAD = re.compile(r"frame at ([\d.e-]+) s rendered ahead: starting frames ahead ([\d.]+) ms, waiting for it ([\d.]+) ms")
COLS = ["starting frames ahead", "looking ahead", "runner (start)", "pixels in (GPU)", "plug-in", "output read", "all"]


def med(v):
    return round(st.median(v), 2) if v else None


def main():
    own, ahead, starts, ahead_starts, pre, cmds = [], [], [], [], [], {}
    for line in open(sys.argv[1], errors="replace"):
        m = OWN.search(line)
        if m:
            own.append([float(x) for x in m.groups()[3:]])
            continue
        m = AHEAD.search(line)
        if m:
            ahead.append((float(m.group(2)), float(m.group(3))))
            continue
        m = re.search(r"runner started and loaded in ([\d.]+) ms", line)
        if m:
            starts.append(float(m.group(1)))
            continue
        m = re.search(r"runner to render ahead started and loaded in ([\d.]+) ms(?:, warmed up in ([\d.]+) ms)?", line)
        if m:
            ahead_starts.append((float(m.group(1)), float(m.group(2) or 0)))
            continue
        m = re.search(r"pre-render at .* in ([\d.]+) ms", line)
        if m:
            pre.append(float(m.group(1)))
            continue
        # Runners write concurrently: a line may be interleaved with another.
        m = re.search(r"bae-aex-runner timing: ([A-Z_]+|render request) (\d+\.\d+) ms", line)
        if m:
            cmds.setdefault(m.group(1), []).append(float(m.group(2)))
    print("frames the render thread had the plug-in render: %d, taken from frames rendered ahead: %d" % (len(own), len(ahead)))
    if own:
        print("  its frames, median ms:", dict(zip(COLS, [med([r[i] for r in own]) for i in range(7)])))
        print("  its first frame, ms:  ", dict(zip(COLS, own[0])))
    if ahead:
        print("  frames rendered ahead: starting frames ahead %s ms, waiting for one %s ms (median); first waits %s"
              % (med([x[0] for x in ahead]), med([x[1] for x in ahead]), [x[1] for x in ahead[:3]]))
    print("runner started and loaded: %s ms; runners to render ahead (start, warm-up): %s ms" % (starts, ahead_starts))
    print("pre-render calls: %d, median %s ms, all %s ms" % (len(pre), med(pre), round(sum(pre), 1)))
    for k, v in sorted(cmds.items()):
        print("  runner %-24s n=%3d median %8.2f first %8.2f all %9.1f ms" % (k, len(v), st.median(v), v[0], sum(v)))


if __name__ == "__main__":
    main()

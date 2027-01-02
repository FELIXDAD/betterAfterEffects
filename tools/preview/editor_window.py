"""Compare measured editor interactions in a disposable, Chinese preview window.

Run once on a fresh 1728 x 1003 preview-tour window with the bundled demo and
isolated BAE_HOME. No system input, external application or screen capture.
"""
from pathlib import Path
import sys
import traceback

from transfer_window import click, inspect, send

ROOT = Path(__file__).resolve().parents[2]


def label(state, *titles, below=0):
    for text, x, y in state["labels"]:
        if text in titles and y > below:
            return round(x), round(y)
    raise AssertionError(f"Missing {titles} in {state['workspace']}")


def open_face(index, name):
    send(str(index), 1.4)
    state = inspect()
    assert state["workspace"] == name, state["workspace"]
    return state


def grade_nodes():
    return {
        path: value
        for path, value in inspect()["values"].items()
        if "/video/" in path and "param:1003" in value
    }


def color():
    state = open_face(5, "leonardo_color")
    click(label(state, "抓取静帧", "Grab still"))
    initial = grade_nodes()
    send("Alt+S", 0.45)
    x, y = label(state, "暗部", "Lift", below=510)
    y += 68
    before = grade_nodes()
    assert len(before) == len(initial) + 1
    send(f"move {x} {y}")
    send(f"down {x} {y}")
    send(f"move {x + 100} {y}")
    send(f"up {x + 100} {y}", 0.45)
    moved = grade_nodes()
    changed = [p for p in before if before[p] != moved[p]]
    assert len(changed) == 1 and changed[0] not in initial, changed
    point = moved[changed[0]]["param:1003"]["value"]
    assert abs(point[2] - 0.67) < 0.005 and abs(point[1] - 0.48) < 0.005, point
    send("Cmd+D", 0.4)
    assert grade_nodes()[changed[0]]["enabled"]["value"] is False
    send("Cmd+Z", 0.4)
    assert grade_nodes()[changed[0]].get("enabled", {}).get("value", True)
    moved = grade_nodes()
    for action in ("Cmd+W", "Alt+W", "Alt+Shift+R", "Cmd+W"):
        send(action, 0.45)
    for title, key in (("重置节点调色", "Shift+Home"), ("重置调色", "Cmd+Home")):
        send(key, 0.44)
        reset = grade_nodes()
        if title == "重置节点调色":
            assert reset.keys() == before.keys()
            for path, node in reset.items():
                assert node["param:1003"] == before[path]["param:1003"], path
        else:
            assert len(reset) < len(moved)
        send("Cmd+Z", 0.45)
        assert grade_nodes() == moved, title
    # The Linux menu stays visible. Check the grading controls, not the
    # number of labels the window manager happened to leave on screen.
    for key in ("Cmd+F", "Escape"):
        send(key, 0.42)
        state = inspect()
        assert state["workspace"] == "leonardo_color", state["workspace"]
        assert not any(t in ("Grab still", "抓取静帧", "Lift", "暗部") for t, _, _ in state["labels"])
    send("Cmd+F", 0.42)
    assert label(inspect(), "抓取静帧", "Grab still")
    print("Program viewer, wheel calibration and reset history passed", flush=True)


def photo():
    open_face(4, "photo")
    send("right-click 18 89", 0.4)
    assert label(inspect(), "画板工具")
    send("Escape")
    click((10, 66))
    send("right-click 18 89", 0.4)
    assert label(inspect(), "画板工具")
    send("Escape")
    click((10, 66))
    send("B", 0.3)
    send("key-2", 0.08)
    send("key-7", 0.3)
    assert label(inspect(), "27%")[1] < 60
    send("Shift+4", 0.3)
    assert label(inspect(), "40%")[1] < 60
    send("]", 0.3)
    assert label(inspect(), "23")[1] < 60
    send("V", 0.3)
    assert label(inspect(), "显示变换控件")[1] < 60
    print("Photo tool layout and brush input passed", flush=True)


def drawing():
    open_face(2, "draw")
    source = ROOT / "crates/bae-interop-ai/tests/data/illustrator/basic.ai"
    send(f"open {source}", 1.5)
    for key, title in [
        ("A", "直接选择工具"),
        ("P", "钢笔工具"),
        ("M", "矩形工具"),
        ("L", "椭圆工具"),
        ("H", "抓手工具"),
        ("Z", "缩放工具"),
        ("V", "选择工具"),
    ]:
        send(key, 0.35)
        assert label(inspect(), title, below=960)
    send("right-click 20 81", 0.4)
    assert label(inspect(), "直接选择工具")
    send("Escape")
    send("cmd-click 1040 314", 0.5)
    x, y = label(inspect(), "生成式形状填充")
    click((x + 270, y))
    assert label(inspect(), "显示属性面板")
    send("Escape", 0.4)
    state = inspect()
    assert label(state, "编辑路径")
    assert all(t != "隐藏栏" for t, _, _ in state["labels"])
    send("cmd-shift-click 257 185", 0.5)
    assert label(inspect(), "生成式扩展")
    print("Vector selection, tools and flyout passed", flush=True)


if __name__ == "__main__":
    initial = inspect()
    assert (initial["width"], initial["height"]) == (1728, 1003)
    assert initial["workspace"] in ("edit", "motion"), initial["workspace"]
    assert any(item[1] == "/comps/片头" for item in initial["items"])
    checks = {"color": color, "photo": photo, "drawing": drawing}
    errors = []
    for name in sys.argv[1:] or checks:
        try:
            checks[name]()
        except (AssertionError, KeyError):
            traceback.print_exc()
            errors.append(name)
            send("Escape", 0.4)
    if errors:
        raise SystemExit(f"Window checks failed: {errors}")

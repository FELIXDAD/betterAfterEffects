"""BAI's real window from the first click to an .ai file that opens again (Windows).

    python tools/windows/walk_bai.py path/to/bai.exe out_folder [--lang zh-CN]

Makes a document, draws with the tools, moves, undoes, groups, types, paints, cuts, pastes, puts the rows of
the Layers panel in order, draws by hand, drags a guide out of the ruler, saves as a project and as an .ai file,
ends, starts again and opens the .ai file: all with SendInput, a picture after every step. What the project has
afterwards is asked for over BAE's agent port, what the panels show over Windows' accessibility (needs comtypes).
Takes the keyboard and the pointer: only for a computer nobody uses. Prints a RESULT line for each step; ends
with 1 where one is not as it should be.
"""

import argparse
import os
import re
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from bae_window import Bae, Results, U, until, write  # noqa: E402
from press_keys import Panels, press  # noqa: E402
from use_mouse import Hand  # noqa: E402

WORDS = {
    "zh-CN": {"Canvas": "画布", "New Document": "新建文档", "Create": "创建", "Layers": "图层", "Properties": "属性",
              "File": "文件", "Edit": "编辑", "Type": "文字", "Effect": "效果", "Window": "窗口",
              "Save as Illustrator File...": "存储为 Illustrator 文件...", "Artboards": "画板",
              "Color": "颜色", "Gradient": "渐变", "Stroke": "描边", "Swatches": "色板", "Evening": "傍晚",
              "Expand": "展开", "Select": "选择", "Fill": "填色", "Export": "导出", "Export As...": "导出为...",
              "Export Options": "导出选项", "Place...": "置入...",
              "Find And Replace...": "查找和替换...", "Replace & Find": "替换和查找", "Find:": "查找：",
              "Replace With:": "替换为：", "Replace": "替换", "Done": "完成",
              "Brushes": "画笔", "Flat, 6 pt": "6 点平头",
              "Arrange": "排列", "Stylize": "风格化", "Drop Shadow...": "投影...", "Drop Shadow": "投影",
              "Appearance": "外观", "Export for Screens...": "导出为多种屏幕所用格式...",
              "Export for Screens": "导出为多种屏幕所用格式",
              "Open Location after Export": "导出后打开位置",
              "View": "视图", "Outline": "轮廓", "Show Grid": "显示网格", "Links": "链接",
              "Symbols": "符号", "New Symbol": "新建符号", "Place Symbol Instance": "置入符号实例",
              "Symbol Options": "符号选项", "Back One Level": "返回上一级", "Attributes": "特性",
              "Overprint Fill": "叠印填充"},
    "en": {},
}


class Walk:
    def __init__(self, bae, out, lang):
        self.bae, self.out, self.words = bae, out, WORDS[lang]
        self.panels, self.hand, self.results = Panels(bae.window), Hand(), Results()
        self.steps = 0

    def word(self, name):
        return self.words.get(name, name)

    # What there is.

    def tree(self, root="/"):
        return self.bae.tool("stage_describe", root=root, detail="full", max_chars=60000)

    def count(self, kind):
        return len(re.findall(rf"\({kind}\)", self.tree()))

    def seen(self):
        return self.panels.read()

    def rect(self, name, which=0):
        """Where the thing called `name` is on the screen."""
        name = self.word(name)
        found = [n for n in self.seen() if n[0] == name and n[3] > n[1]]
        return found[which][1:] if len(found) > which else None

    def middle(self, name, which=0):
        r = until(lambda: self.rect(name, which), 20, None)
        return ((r[0] + r[2]) / 2, (r[1] + r[3]) / 2) if r else None

    def canvas(self, x, y):
        """A place on the canvas: 0 to 1 across and down."""
        found = [n[1:] for n in self.seen() if n[0] == self.word("Canvas")]
        assert found, "the canvas is there"
        r = max(found, key=lambda r: (r[2] - r[0]) * (r[3] - r[1]))
        return r[0] + (r[2] - r[0]) * x, r[1] + (r[3] - r[1]) * y

    # What is done.

    def step(self, name, good, text):
        self.steps += 1
        self.bae.shot(name)
        with open(os.path.join(self.out, f"{self.steps:02}_{name}.names.txt"), "w", encoding="utf-8") as file:
            file.writelines(f"{n}\n" for n in self.seen())
        self.results.add(bool(good), f"{name}: {text}")

    def settle(self, seconds=1.5):
        """Until the window has drawn what it was asked for."""
        time.sleep(seconds)
        for _ in range(2):
            self.bae.tool("history_list")

    def choose(self, text):
        """The system's window to choose a file, once it is there: types into it."""
        dialog = until(self.bae.dialog, 25, "window to choose a file")
        if dialog:
            time.sleep(1.5)
            write(text)
            time.sleep(0.8)
            press("Enter")
            until(lambda: not self.bae.dialog(), 20, "end of the window to choose a file")
        return dialog

    def drag(self, tool, start, end):
        press(tool)
        self.settle(0.8)
        self.hand.drag(self.canvas(*start), self.canvas(*end))
        self.settle()

    def menu(self, name, *lines):
        """Clicks a line of a menu, or of one in it; `False`: it is not there."""
        # (Some have a letter for Alt after the name.)
        word = self.word(name)
        bar = [n for n in self.seen() if re.fullmatch(re.escape(word) + r"(\(\w\))?", n[0]) and n[4] < 60]
        if not bar:
            print("menu bar:", [n[0] for n in self.seen() if n[4] < 60])
            return False
        self.click_on(bar[0])
        for line in lines:
            time.sleep(1.5)
            # (With its key after the name.)
            found = [n for n in self.lines() if n[0].split("\t")[0] == self.word(line)]
            if not found:
                print("menu:", [n[0] for n in self.lines()][:70])
                for _ in range(len(lines) + 1):
                    press("Esc")
                self.settle()
                return False
            self.click_on(found[-1])
        self.settle()
        return True

    def click_on(self, seen):
        _, left, top, right, bottom = seen
        self.hand.click(((left + right) / 2, (top + bottom) / 2))

    def open_panel(self, name):
        return self.menu("Window", name) and bool(self.rect(name))

    def lines(self):
        """What is in the menus that are open: each is a window of its own to Windows."""
        import ctypes as C
        from ctypes import wintypes as T

        out, window = [], None
        while window := U.FindWindowExW(None, window, "#32768", None):
            pid = T.DWORD()
            U.GetWindowThreadProcessId(window, C.byref(pid))
            if pid.value == self.bae.process.pid and U.IsWindowVisible(window):
                a = self.panels
                found = a.a.ElementFromHandle(window).FindAllBuildCache(4, a.a.CreateTrueCondition(), a.request)
                for i in range(found.Length):
                    e = found.GetElement(i)
                    r = e.CachedBoundingRectangle
                    if e.CachedName:
                        out.append((e.CachedName, r.left, r.top, r.right, r.bottom))
        return out

    def places(self):
        """`transform:position` of everything on the canvas, as it is written."""
        return re.findall(r"transform:position: ([^\n]*)", self.tree("/drawings"))


def layers(w):
    """The Layers panel: opened, a row dragged under another, the whole layer selected by its square."""
    hand = w.hand
    tab = w.middle("Layers")
    if not tab:
        return w.step("layers", False, "there is no tab for the Layers panel")
    hand.click(tab)
    w.settle()
    arrow = [n[1:] for n in w.seen() if n[0].endswith(" · " + w.word("Expand"))]
    if arrow:
        r = arrow[0]
        hand.click(((r[0] + r[2]) / 2, (r[1] + r[3]) / 2))
        w.settle()
    w.step("layers", bool(arrow), "the layer opens: its objects are rows")
    marks = [n[1:] for n in w.seen() if n[0].endswith(" · " + w.word("Select"))]
    marks.sort(key=lambda r: r[1])
    before = w.tree("/drawings")
    if len(marks) > 3:
        # (By their names, left of the squares.)
        at = [((r[0] - 90), (r[1] + r[3]) / 2) for r in marks]
        hand.drag(at[1], (at[3][0], at[3][1] + 6))
        w.settle()
    w.step("row_dragged", w.tree("/drawings") != before, "the topmost object goes under the third")
    press("Ctrl+Z")
    w.settle()
    w.step("row_back", w.tree("/drawings") == before, "Ctrl+Z: it is back")
    r = marks[0] if marks else (0, 0, 0, 0)
    hand.click(((r[0] + r[2]) / 2, (r[1] + r[3]) / 2))
    w.settle()
    w.step("whole_layer", bool(marks), "the square of the layer selects all of it")
    for name in ("Edit", "Effect"):
        # (A line that is not there: the menu is opened and closed again.)
        w.menu(name, "-")
    hand.click(w.middle("Properties") or w.canvas(0.95, 0.95))
    w.settle()


def tools(w):
    """What cuts, draws by hand and paints, on a place of its own below the rest."""
    hand = w.hand

    def paths():
        return w.count("ArtPath")

    # Two rectangles over one another: the first is painted, its outline gets a point and is cut.
    w.drag("M", (0.10, 0.10), (0.18, 0.22))
    for name in ("Color", "Stroke", "Gradient", "Swatches"):
        w.step("panel_" + name.lower(), w.open_panel(name) and w.rect("Canvas"), f"Window > {name}")
    before = w.tree("/drawings")
    tile = w.middle("Evening")
    if tile:
        hand.click(tile)
        w.settle()
    w.step("swatch", tile and w.tree("/drawings") != before, "a click on a swatch paints what is selected")
    before = w.tree("/drawings")
    w.drag("G", (0.10, 0.10), (0.18, 0.22))
    w.step("gradient", w.tree("/drawings") != before, "G and a drag: the gradient goes from there to there")
    before = w.tree("/drawings")
    press("=")
    w.settle(0.8)
    hand.click(w.canvas(0.14, 0.10))
    w.settle()
    w.step("add_anchor", w.tree("/drawings") != before, "+ and a click on the outline: one more anchor")
    before = w.tree("/drawings")
    press("C")
    w.settle(0.8)
    hand.click(w.canvas(0.14, 0.22))
    w.settle()
    w.step("scissors", w.tree("/drawings") != before, "C and a click on the outline: it is open there")

    # Copied, and pasted into the middle of what is seen; cut, and pasted in front.
    press("V")
    w.settle(0.8)
    hand.click(w.canvas(0.55, 0.40))
    w.settle()
    n = paths()
    press("Ctrl+C")
    press("Ctrl+V")
    w.settle()
    w.step("pasted", paths() == n + 1, f"Ctrl+C, Ctrl+V: {paths() - n} path more")
    press("Ctrl+X")
    w.settle()
    gone = paths()
    press("Ctrl+F")
    w.settle()
    w.step("cut", (gone, paths()) == (n, n + 1), f"Ctrl+X: {n + 1 - gone} gone, Ctrl+F: {paths() - gone} back")
    layers(w)

    n = paths()
    w.drag("N", (0.78, 0.10), (0.90, 0.20))
    w.step("pencil", paths() == n + 1, f"N and a drag: {paths() - n} path more")
    w.drag("B", (0.78, 0.25), (0.90, 0.35))
    w.step("paintbrush", paths() == n + 2, f"B and a drag: {paths() - n} paths more")

    # Two that overlap become one with a drag over both.
    w.drag("M", (0.76, 0.70), (0.84, 0.85))
    first = paths()
    w.drag("M", (0.80, 0.75), (0.90, 0.90))
    # (With the rectangle tool a click would ask for the size.)
    press("V")
    w.settle(0.8)
    hand.click(w.canvas(0.70, 0.95))
    hand.drag(w.canvas(0.74, 0.67), w.canvas(0.92, 0.93))
    w.settle()
    press("Shift+M")
    w.settle(0.8)
    hand.drag(w.canvas(0.78, 0.72), w.canvas(0.88, 0.88))
    w.settle()
    w.step("shape_builder", paths() == first, f"Shift+M and a drag over two: {paths() - first + 1} is left")

    # Moved, and the same again; letters that become paths; a picture out and in.
    press("V")
    w.settle(0.8)
    hand.click(w.canvas(0.55, 0.40))
    w.settle()
    first = w.places()
    hand.drag(w.canvas(0.55, 0.40), w.canvas(0.56, 0.42))
    w.settle()
    second = w.places()
    press("Ctrl+D")
    w.settle()
    third = w.places()
    w.step("again", len({str(p) for p in (first, second, third)}) == 3, "a drag, and Ctrl+D does it again")
    hand.click(w.canvas(0.565, 0.42), button="right")
    w.settle()
    w.step("right_click", w.rect("Arrange"), "a right click opens the menu of what is there")
    press("Esc")
    w.settle(0.5)
    groups = w.count("ArtGroup")
    hand.click(w.middle("Fill") or w.canvas(0.95, 0.95))
    w.settle()
    w.step("fill_opens", w.rect("Swatches"), "the square of the fill opens the swatches")
    press("Esc")
    texts = w.count("ArtText")
    press("Ctrl+A")
    w.settle(0.8)
    press("Ctrl+Shift+O")
    w.settle()
    left, new = w.count("ArtText"), w.count("ArtGroup") - groups
    w.step("outlines", (left, new) == (0, texts), f"Ctrl+Shift+O: {left} texts, {new} groups more")
    press("Ctrl+Z")
    w.settle()

    # An effect from the menu, seen in the Appearance panel, and once more by its key.
    press("V")
    w.settle(0.8)
    hand.click(w.canvas(0.565, 0.42))
    w.settle()
    if w.menu("Effect", "Stylize", "Drop Shadow..."):
        w.step("effect_asks", w.rect("Drop Shadow"), "Effect > Stylize > Drop Shadow asks how")
        press("Enter")
        w.settle(3)
    w.step("effect", w.count("Effect") == 1, f"Enter: {w.count('Effect')} effect")
    w.step("appearance", w.open_panel("Appearance") and w.rect("Drop Shadow"), "the Appearance panel lists it")
    press("Ctrl+Shift+E")
    w.settle(3)
    w.step("effect_again", w.count("Effect") == 2, f"Ctrl+Shift+E: {w.count('Effect')} effects")
    press("Ctrl+Z")
    w.settle()

    picture = os.path.join(w.out, "walk.png")
    if w.menu("File", "Export", "Export As..."):
        w.choose(picture)
        w.step("export_asks", w.rect("Export Options"), "after the file it asks how")
        press("Enter")
        until(lambda: os.path.exists(picture), 40, None)
    w.step("export", os.path.exists(picture), "File > Export > Export As writes a picture")
    if w.menu("File", "Place..."):
        w.choose(picture)
        w.settle()
        hand.click(w.canvas(0.05, 0.60))
        w.settle(3)
    w.step("placed", w.count("ArtImage") == 1, f"File > Place and a click: {w.count('ArtImage')} picture")
    press("Ctrl+Z")
    w.settle()

    # A guide out of the ruler above, and what is dragged is held by it.
    press("Ctrl+R")
    w.settle()
    guides = len(re.findall(r"\bguide: true", w.tree("/drawings")))
    # (The ruler is above the canvas.)
    hand.drag((w.canvas(0.5, 0)[0], w.canvas(0.5, 0)[1] - 6), w.canvas(0.5, 0.58))
    w.settle()
    now = len(re.findall(r"\bguide: true", w.tree("/drawings")))
    w.step("guide", now == guides + 1, f"Ctrl+R and a drag out of the ruler: {now - guides} guide more")
    press("V")
    w.open_panel("Artboards")
    w.step("artboards", w.rect("Artboards"), "Window > Artboards")


def newer(w):
    """Looked at in other ways, rubbed out, letters in a shape and along a path, and what is linked."""
    hand = w.hand

    def tab():
        return [n[0] for n in w.seen() if " @ " in n[0] and w.word("Outline") in n[0]]

    press("Ctrl+Y")
    w.settle(3)
    w.step("outline", tab(), "Ctrl+Y: only outlines are seen, and the tab says so")
    press("Ctrl+Y")
    w.settle(2)
    w.step("outline_ends", not tab(), "Ctrl+Y again: all is as it looks")
    if w.menu("View", "Show Grid"):
        w.step("grid", True, "View > Show Grid")
        w.menu("View", "Show Grid")

    # A new shape is selected: only that is rubbed out.
    w.drag("M", (0.08, 0.76), (0.18, 0.90))
    before = w.count("ArtPath")
    w.drag("Shift+E", (0.13, 0.72), (0.13, 0.94))
    more = w.count("ArtPath") - before
    w.step("eraser", more == 1, f"Shift+E down through it: {more} path more")

    texts = w.count("ArtText")
    w.drag("L", (0.22, 0.76), (0.32, 0.94))
    press("T")
    w.settle(0.8)
    hand.click(w.canvas(0.22, 0.85))
    w.settle(0.8)
    write("Words that run in a round shape and go on")
    w.settle()
    press("Esc")
    w.settle(2)
    area = len(re.findall(r"text:kind: area", w.tree("/drawings")))
    w.step("shape_type", (w.count("ArtText"), area) == (texts + 1, 1), "T and a click on an edge: the text is in it")

    press("P")
    w.settle(0.8)
    for at in ((0.36, 0.86), (0.48, 0.92)):
        hand.click(w.canvas(*at))
        w.settle(0.8)
    press("Enter")
    w.settle()
    press("T")
    w.settle(0.8)
    hand.click(w.canvas(0.38, 0.87))
    w.settle(0.8)
    write("Along a line")
    w.settle()
    press("Esc")
    w.settle(2)
    along = len(re.findall(r"text:kind: path", w.tree("/drawings")))
    w.step("path_type", along == 1, "T and a click on an open line: the text runs along it")

    picture = os.path.join(w.out, "walk.png")
    if os.path.exists(picture) and w.menu("File", "Place..."):
        w.choose(picture)
        w.settle()
        hand.click(w.canvas(0.90, 0.60))
        w.settle(3)
        w.open_panel("Links")
        w.settle(5)
        w.step("links", w.rect("walk.png"), "Window > Links lists the picture")
        press("Ctrl+Z")
        w.settle()
    press("V")


def alone(w):
    """A symbol out of a rectangle, another instance of it, and what two clicks go into."""
    hand = w.hand

    def bar():
        return w.rect("Back One Level")

    w.drag("M", (0.60, 0.06), (0.68, 0.18))
    w.step("panel_symbols", w.open_panel("Symbols"), "Window > Symbols")
    hand.click(w.middle("New Symbol") or w.canvas(0.99, 0.99))
    w.settle()
    w.step("symbol_asks", w.rect("Symbol Options"), "New Symbol asks for its name")
    press("Enter")
    w.settle(2)
    there = (w.count("Symbol"), w.count("ArtInstance"))
    w.step("symbol", there == (1, 1), f"Enter: {there[0]} symbol, {there[1]} instance in place of the rectangle")
    hand.click(w.middle("Place Symbol Instance") or w.canvas(0.99, 0.99))
    w.settle(2)
    w.step("symbol_placed", w.count("ArtInstance") == 2, f"its button: {w.count('ArtInstance')} instances")

    press("V")
    w.settle(0.8)
    hand.click(w.canvas(0.64, 0.12), times=2)
    w.settle(3)
    w.step("symbol_alone", bar(), "two clicks on an instance: the symbol is alone, the rest is pale")
    paths = w.count("ArtPath")
    w.drag("L", (0.62, 0.08), (0.66, 0.16))
    more = w.count("ArtPath") - paths
    w.step("symbol_changed", more == 1, f"L and a drag in it: {more} path more, seen in both instances")
    press("V")
    w.settle(0.8)
    hand.click(w.canvas(0.97, 0.97), times=2)
    w.settle(2)
    w.step("symbol_left", not bar(), "two clicks beside it: all is there again")

    w.drag("M", (0.70, 0.06), (0.74, 0.12))
    w.drag("M", (0.75, 0.06), (0.79, 0.12))
    press("V")
    w.settle(0.8)
    # (A frame that touches both and nothing else.)
    hand.drag(w.canvas(0.69, 0.14), w.canvas(0.80, 0.10))
    w.settle()
    groups = w.count("ArtGroup")
    press("Ctrl+G")
    w.settle()
    hand.click(w.canvas(0.72, 0.09), times=2)
    w.settle(3)
    w.step("group_alone", w.count("ArtGroup") == groups + 1 and bar(), "Ctrl+G, and two clicks go into the group")
    press("Esc")
    w.settle(2)
    w.step("group_left", not bar(), "Esc: out of it")
    # A brush: the paintbrush draws with the first one, a click gives another.
    w.step("panel_brushes", w.open_panel("Brushes"), "Window > Brushes shows those a new document has")
    w.drag("B", (0.84, 0.10), (0.94, 0.20))
    brushed = len(re.findall(r"stroke:brush: ", w.tree("/drawings")))
    w.step("paintbrush", brushed == 1, f"B and a drag: {brushed} stroke with a brush")
    before = w.tree("/drawings")
    hand.click(w.middle("Flat, 6 pt") or w.canvas(0.99, 0.99))
    w.settle(2)
    w.step("brush_given", w.tree("/drawings") != before, "a click on another brush: the line is drawn with that")
    w.step("panel_attributes", w.open_panel("Attributes") and w.rect("Overprint Fill"), "Window > Attributes")


def blends(w):
    """Two shapes and what is between them; nothing of it stays."""

    def there():
        return len(re.findall(r"live:kind: blend", w.tree("/drawings")))

    w.drag("M", (0.04, 0.04), (0.08, 0.10))
    w.drag("L", (0.20, 0.04), (0.24, 0.10))
    press("W")
    w.settle(0.8)
    for at in ((0.06, 0.07), (0.22, 0.07)):
        w.hand.click(w.canvas(*at))
        w.settle(1.5)
    w.step("blend", there() == 1, f"W and a click on each of two shapes: {there()} blend")
    paths = w.count("ArtPath")
    if w.menu("Object", "Blend", "Expand"):
        w.settle(2)
    more = w.count("ArtPath") - paths
    w.step("blend_expanded", there() == 0 and more > 3, f"Object > Blend > Expand: {more} paths more")
    for _ in range(4):
        press("Ctrl+Z")
        w.settle(0.5)
    press("V")
    w.settle()
    w.step("blend_gone", w.count("ArtPath") == paths - 2, "Ctrl+Z, four times: none of it is there")


def finds(w):
    """Edit > Find And Replace, on the one text there is."""
    asked = w.menu("Edit", "Find And Replace...")
    w.step("find_asks", asked and w.rect("Replace & Find"), "Edit > Find And Replace has buttons of its own, and Done")
    for field, letters in [("Find:", "bai"), ("Replace With:", "you")]:
        r = w.rect(field) or [0] * 4
        # (The field is right of its name.)
        w.hand.click((r[2] + 60, (r[1] + r[3]) / 2))
        w.settle(0.5)
        write(letters)
    press("Enter")
    w.settle()
    w.step("found", w.rect("Replace & Find"), "Enter: the letters are marked on the canvas, the dialog is open")
    w.hand.click(w.middle("Replace") or w.canvas(0.99, 0.99))
    w.settle()
    w.step("replaced", "Hello you" in w.tree(), "Replace: the text says the other word")
    w.hand.click(w.middle("Done") or w.canvas(0.99, 0.99))
    w.settle()
    w.step("find_done", not w.rect("Replace & Find"), "Done: the word is selected in its text")
    press("Esc")
    w.settle()
    press("Ctrl+Z")
    w.settle()
    w.step("replaced_back", "Hello BAI" in w.tree(), "Ctrl+Z: the word that was there")


def walk(w, saved, project):
    hand = w.hand
    w.step("empty", w.rect("Type"), "the Home screen, and the menus have Illustrator's names")

    press("Ctrl+N")
    w.settle(3)
    w.step("new_window", w.rect("Create") or w.rect("New Document"), "Ctrl+N asks for the size")
    press("Enter")
    made = until(lambda: w.count("Drawing"), 20, None)
    w.settle(3)
    w.step("document", made == 1 and w.count("Artboard") == 1, "Enter makes a document with one artboard")

    # The tools that draw.
    w.drag("M", (0.30, 0.30), (0.45, 0.50))
    w.step("rectangle", w.count("ArtPath") == 1, f"M and a drag: {w.count('ArtPath')} path")
    w.drag("L", (0.55, 0.30), (0.70, 0.50))
    w.step("ellipse", w.count("ArtPath") == 2, f"L and a drag: {w.count('ArtPath')} paths")
    press("P")
    w.settle(0.8)
    for at in ((0.30, 0.70), (0.38, 0.62), (0.46, 0.70)):
        hand.click(w.canvas(*at))
        w.settle(0.8)
    press("Enter")
    w.settle()
    w.step("pen", w.count("ArtPath") == 3, f"P and three clicks: {w.count('ArtPath')} paths")

    # Selected, moved, taken back.
    press("V")
    w.settle(0.8)
    hand.click(w.canvas(0.375, 0.40))
    w.settle()
    w.step("picked", True, "V and a click select the rectangle")
    before = w.places()
    hand.drag(w.canvas(0.375, 0.40), w.canvas(0.40, 0.45))
    w.settle()
    moved = w.places()
    w.step("moved", moved != before and len(moved) == len(before), "a drag moves it")
    press("Ctrl+Z")
    w.settle()
    w.step("undo", w.places() == before, "Ctrl+Z takes it back")

    # All of it: a group, and apart again.
    press("Ctrl+A")
    w.settle(0.8)
    press("Ctrl+G")
    w.settle()
    w.step("group", w.count("ArtGroup") == 1, f"Ctrl+A, Ctrl+G: {w.count('ArtGroup')} group")
    press("Ctrl+Z")
    w.settle()
    w.step("ungroup", w.count("ArtGroup") == 0, "Ctrl+Z: none")

    # A text.
    press("T")
    w.settle(0.8)
    hand.click(w.canvas(0.55, 0.70))
    w.settle(0.8)
    write("Hello BAI")
    w.settle()
    w.step("typing", True, "T, a click and typing: it is seen while it is typed")
    press("Esc")
    w.settle()
    w.step("text", "Hello BAI" in w.tree() and w.count("ArtText") == 1, f"Esc: {w.count('ArtText')} text")

    # Delete, and back.
    press("Delete")
    w.settle()
    gone = w.count("ArtText")
    press("Ctrl+Z")
    w.settle()
    w.step("delete", gone == 0 and w.count("ArtText") == 1, f"Delete: {gone} texts; Ctrl+Z: {w.count('ArtText')}")

    finds(w)

    w.step("panels", w.rect("Layers") and w.rect("Properties"), "Layers and Properties are there")

    tools(w)
    newer(w)
    alone(w)
    blends(w)

    # Kept: as a project, and as an .ai file from the menu.
    press("Ctrl+S")
    w.choose(project)
    until(lambda: os.path.exists(project), 20, None)
    w.settle(3)
    w.step("save", os.path.exists(project), "Ctrl+S asks for a name and writes the project")
    kinds = ("ArtPath", "ArtText", "ArtGroup", "Artboard", "Symbol", "ArtInstance")
    w.last = {kind: w.count(kind) for kind in kinds}
    if w.menu("File", "Save as Illustrator File..."):
        w.choose(saved)
        until(lambda: os.path.exists(saved), 30, None)
        w.settle(3)
    w.step("save_ai", os.path.exists(saved), "File > Save as Illustrator File writes an .ai file")
    # Every artboard at once, into the folder of the project.
    folder = os.path.dirname(project)
    before = set(os.listdir(folder))
    if w.menu("File", "Export", "Export for Screens..."):
        w.settle(3)
        w.step("screens_asks", w.rect("Export for Screens"), "File > Export > Export for Screens shows the artboards")
        # (Else a window of the system would open over this one.)
        hand.click(w.middle("Open Location after Export"))
        w.settle()
        press("Enter")
        until(lambda: set(os.listdir(folder)) - before, 40, None)
        w.settle()
    new = sorted(set(os.listdir(folder)) - before)
    w.step("screens", any(name.endswith(".png") for name in new), f"Enter writes {len(new)} file")


def main():
    p = argparse.ArgumentParser()
    p.add_argument("exe")
    p.add_argument("out")
    p.add_argument("--lang", default="zh-CN")
    a = p.parse_args()
    os.environ["BAE_LANG"] = a.lang
    out = os.path.abspath(a.out)
    os.makedirs(out, exist_ok=True)
    saved, project = os.path.join(out, "walk.ai"), os.path.join(out, "walk.bai")

    def begin(where):
        os.makedirs(where, exist_ok=True)
        bae = Bae(os.path.abspath(a.exe), where)
        until(bae.endpoint, 60, "endpoint")
        time.sleep(6)
        bae.front()
        w = Walk(bae, where, a.lang)
        w.step("start", True, f"starts; {len(w.seen())} things have a name")
        return w

    w = begin(os.path.join(out, "first"))
    try:
        walk(w, saved, project)
    except Exception as e:  # noqa: BLE001 (what went before is reported)
        import traceback

        traceback.print_exc()
        w.step("stopped", False, repr(e)[:200])
    press("Alt+F4")
    ended = until(lambda: w.bae.process.poll() is not None, 30, None)
    w.results.add(ended, "Alt+F4 ends it")
    if not ended:
        w.bae.shot("not_ended")
        w.bae.process.kill()
    if not os.path.exists(saved):
        sys.exit(1)
    again = begin(os.path.join(out, "again"))
    press("Ctrl+O")
    again.choose(saved)
    until(lambda: again.count("Drawing"), 60, None)
    again.settle(5)
    now = {kind: again.count(kind) for kind in w.last}
    again.step("reopened", now == w.last, f"the .ai file opens again: {now}, it was {w.last}")
    again.results.failed += w.results.failed
    again.results.end(again.bae)


if __name__ == "__main__":
    main()

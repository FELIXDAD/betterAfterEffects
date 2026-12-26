// Where After Effects starts and ends text of characters as wide as the em with
// each kind of kerning: `proportional.json`, which `tests/ae_layouts.rs` lays
// out in BAE. Run with
//   tools/ae/aectl run crates/bae-text/tests/ae/proportional.jsx --timeout 60
// then copy the file the script names over `proportional.json`.
(function () {
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    var comp = app.project.items.addComp("Proportional", 1200, 1200, 1, 1, 25);
    var line = comp.layers.addText("x"), column = comp.layers.addVerticalText("x"), box = comp.layers.addBoxText([400, 600], "x"), rows = [];
    var kinds = { none: AutoKernType.NO_AUTO_KERN, metrics: AutoKernType.METRIC_KERN, optical: AutoKernType.OPTICAL_KERN };
    var sides = { center: ParagraphJustification.CENTER_JUSTIFY, right: ParagraphJustification.RIGHT_JUSTIFY, justify_last_right: ParagraphJustification.FULL_JUSTIFY_LASTLINE_RIGHT };
    // What is set of a document: by BAE's names, and in AE. Of a part: [from, to, value].
    var set = {
        auto_kern: function (d, v) { if (v instanceof Array) d.characterRange(v[0], v[1]).autoKernType = kinds[v[2]]; else d.autoKernType = kinds[v]; },
        kerning: function (d, v) { d.characterRange(v[0], v[1]).kerning = v[2]; },
        part_tracking: function (d, v) { d.characterRange(v[0], v[1]).tracking = v[2]; },
        part_size: function (d, v) { d.characterRange(v[0], v[1]).fontSize = v[2]; },
        tsume: function (d, v) { d.tsume = v; },
        justification: function (d, v) { d.justification = sides[v]; }
    };
    function json(v) {
        var out = [], k;
        if (typeof v === "string") {
            for (k = 0; k < v.length; k++) out.push(v.charCodeAt(k) < 32 ? "\\r" : v.charAt(k));
            return '"' + out.join("") + '"';
        }
        if (typeof v === "number") return String(Math.round(v * 1000) / 1000);
        if (v instanceof Array) {
            for (k = 0; k < v.length; k++) out.push(json(v[k]));
            return "[" + out.join(", ") + "]";
        }
        for (k in v) if (v.hasOwnProperty(k)) out.push('"' + k + '": ' + json(v[k]));
        return "{" + out.join(", ") + "}";
    }
    function add(font, text, where, settings) {
        var layer = { line: line, column: column, box: box }[where], d, k, at, lines = [];
        layer.sourceText.setValue(new TextDocument(text));
        d = layer.sourceText.value;
        d.resetCharStyle();
        d.font = font;
        d.fontSize = 100;
        d.tracking = 0;
        d.justification = ParagraphJustification.LEFT_JUSTIFY;
        for (k in settings) if (settings.hasOwnProperty(k)) set[k](d, settings[k]);
        layer.sourceText.setValue(d);
        at = layer.sourceText.value.baselineLocs;
        // Along the text: across, or down a column.
        for (k = where === "column" ? 1 : 0; k < at.length; k += 4) lines.push([at[k], at[k + 2]]);
        rows.push(json({ font: font, text: text, where: where, settings: settings, lines: lines }));
    }
    var fonts = ["HiraginoSans-W4", "HiraMinProN-W3", "HiraMaruProN-W4", "PingFangSC-Regular"], i, k, w, wheres = ["line", "column"];
    var texts = ["かな", "あいうえお", "カタカナ", "アメリカ", "漢字漢", "中文字", "あ、あ。あ「あ」", "かAな漢か", "AVToWa", "スーパー", "きゃっと", "ＡＶ１２", "トの、ア。"];
    for (w = 0; w < 2; w++) for (i = 0; i < fonts.length; i++) for (k = 0; k < texts.length; k++) add(fonts[i], texts[k], wheres[w], { auto_kern: "metrics" });
    add(fonts[0], texts[1], "line", { auto_kern: "none" });
    add(fonts[0], texts[1], "column", { auto_kern: "none" });
    add(fonts[0], texts[1], "column", { auto_kern: "optical" });
    // A gap set by hand, or left alone, among the others.
    for (w = 0; w < 2; w++) for (i = 0; i < 5; i++) {
        add(fonts[0], "ァアァアァ", wheres[w], { auto_kern: "metrics", kerning: [i, i + 1, 50] });
        add(fonts[0], "あいうえお", wheres[w], { auto_kern: "metrics", kerning: [i, i + 1, 0] });
    }
    for (w = 0; w < 2; w++) {
        add(fonts[0], "あいうえお", wheres[w], { auto_kern: "metrics", part_tracking: [2, 3, 100] });
        add(fonts[0], "あいうえお", wheres[w], { auto_kern: "metrics", part_size: [2, 3, 200] });
        add(fonts[0], "あい、中A", wheres[w], { auto_kern: "metrics", tsume: 0.5 });
        add(fonts[0], "あい、中A", wheres[w], { auto_kern: "metrics", tsume: 1 });
        add(fonts[0], "ァアァアァ", wheres[w], { auto_kern: "metrics", tsume: 0.5, kerning: [1, 2, 0] });
    }
    for (i = 0; i < 3; i++) add(fonts[0], "あ\rい", "line", { auto_kern: "metrics", kerning: [i, i + 1, 0] });
    add(fonts[0], "「あ」", "line", { auto_kern: "metrics", justification: "center" });
    add(fonts[0], "「あ」", "line", { auto_kern: "metrics", justification: "right" });
    add(fonts[0], "あいうえおあいうえお", "box", { auto_kern: "metrics" });
    // The last letter of a paragraph kerns with its end.
    var ends = [["HA", "line", "right"], ["HA", "line", "center"], ["HA\rLAVA", "line", "right"], ["HAH", "line", "right"], ["HA", "box", "right"], ["HA", "box", "center"], ["HHHHA HA", "box", "right"], ["HA HA", "box", "justify_last_right"], ["HA", "column", "right"], ["HA", "column", "center"]];
    for (i = 0; i < ends.length; i++) add("ArialMT", ends[i][0], ends[i][1], { auto_kern: "metrics", justification: ends[i][2] });
    add("ArialMT", "HA", "line", { auto_kern: "none", justification: "right" });
    add("ArialMT", "HA", "line", { auto_kern: "metrics", justification: "right", kerning: [1, 2, 0] });
    add("ArialMT", "HA", "line", { auto_kern: "metrics", justification: "right", part_size: [1, 2, 50] });
    add("TimesNewRomanPSMT", "HY", "line", { auto_kern: "metrics", justification: "center" });
    // With much Tsume punctuation takes less than no room: a column is as long as it ever got.
    var marks = ["あ、", "あ。", "中」", "「あ」", "あ。い", "あ、\rい。", "。、", "あ。。。。い"], tight = [0.7, 0.8, 1];
    for (i = 0; i < marks.length; i++) {
        for (k = 0; k < tight.length; k++) add(fonts[0], marks[i], "column", { auto_kern: "metrics", tsume: tight[k] });
        add(fonts[1], marks[i], "column", { auto_kern: "metrics", tsume: 1 });
        add(fonts[0], marks[i], "column", { auto_kern: "none", tsume: 1 });
        add(fonts[0], marks[i], "column", { auto_kern: "metrics", tsume: 1, justification: "right" });
        add(fonts[0], marks[i], "column", { auto_kern: "metrics", tsume: 1, justification: "center" });
        add(fonts[0], marks[i], "line", { auto_kern: "metrics", tsume: 1 });
    }
    // (Pushed apart or together, too: where such a column starts says how long it is.)
    var spaced = ["あ。", "あ。、", "あ。い"];
    for (i = 0; i < spaced.length; i++) for (k = -500; k <= 500; k += 1000) add(fonts[0], spaced[i], "column", { auto_kern: "metrics", tsume: 1, part_tracking: [0, spaced[i].length, k], justification: "right" });
    var file = new File(Folder.temp.fsName + "/bae-text-proportional.json");
    file.encoding = "UTF-8";
    file.lineFeed = "Unix";
    file.open("w");
    file.write("[\n" + rows.join(",\n") + "\n]\n");
    file.close();
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    return rows.length + " cases in " + file.fsName;
})();

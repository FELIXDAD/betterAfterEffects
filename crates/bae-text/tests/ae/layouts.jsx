// Where After Effects puts the lines of text with each setting of the
// Character and Paragraph panels and of a text box: `layouts.json`, which
// `tests/ae_layouts.rs` lays out in BAE. Run with
//   tools/ae/aectl run crates/bae-text/tests/ae/layouts.jsx --timeout 120
// then copy the file the script names over `layouts.json`.
(function () {
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    var comp = app.project.items.addComp("Layouts", 800, 600, 1, 1, 25), cases = [];
    var words = "When light falls on water it bends and scatters across the surface in thousands of small moving shapes";
    var plain = "In the beginning of a new day we find that some of the longer words do not fit so well at the end of a line";
    // What is set of a document: by BAE's names, and in AE.
    var set = {
        every_line: function (d, v) { d.everyLineComposer = v; },
        no_break: function (d, v) { d.characterRange(v[0], v[1]).noBreak = true; },
        hanging_punctuation: function (d, v) { d.hangingRoman = v; },
        top_leading: function (d, v) { d.leadingType = v ? LeadingType.JAPANESE_LEADING_TYPE : LeadingType.ROMAN_LEADING_TYPE; },
        justification: function (d, v) {
            d.justification = {
                right: ParagraphJustification.RIGHT_JUSTIFY, center: ParagraphJustification.CENTER_JUSTIFY,
                justify_last_left: ParagraphJustification.FULL_JUSTIFY_LASTLINE_LEFT
            }[v];
        },
        auto_kern: function (d, v) { d.autoKernType = { none: AutoKernType.NO_AUTO_KERN, metrics: AutoKernType.METRIC_KERN }[v]; },
        leading: function (d, v) { d.leading = v; },
        // [from, to, size]: a part of another size.
        part_size: function (d, v) { d.characterRange(v[0], v[1]).fontSize = v[2]; },
        // [from, to, thousandths of an em]; the whole text without a range.
        kerning: function (d, v) { if (v instanceof Array) d.characterRange(v[0], v[1]).kerning = v[2]; else d.kerning = v; },
        tracking: function (d, v) { d.tracking = v; },
        horizontal_scale: function (d, v) { d.horizontalScale = v / 100; },
        first_line_indent: function (d, v) { d.firstLineIndent = v; },
        space_before: function (d, v) { d.spaceBefore = v; },
        box_inset: function (d, v) { d.boxInsetSpacing = v; },
        box_align: function (d, v) {
            d.boxVerticalAlignment = {
                center: BoxVerticalAlignment.CENTER, bottom: BoxVerticalAlignment.BOTTOM, justify: BoxVerticalAlignment.JUSTIFY
            }[v];
        },
        first_baseline: function (d, v) {
            d.boxFirstBaselineAlignment = {
                minimum: BoxFirstBaselineAlignment.MINIMUM_VALUE_ROMAN, ascent: BoxFirstBaselineAlignment.ASCENT,
                cap_height: BoxFirstBaselineAlignment.CAP_HEIGHT, leading: BoxFirstBaselineAlignment.LEADING,
                x_height: BoxFirstBaselineAlignment.X_HEIGHT, em_box: BoxFirstBaselineAlignment.EM_BOX,
                legacy: BoxFirstBaselineAlignment.LEGACY_METRIC, minimum_asian: BoxFirstBaselineAlignment.MINIMUM_VALUE_ASIAN,
                typo_ascent: BoxFirstBaselineAlignment.TYPO_ASCENT
            }[v];
        },
        first_baseline_min: function (d, v) { d.boxFirstBaselineAlignmentMinimum = v; }
    };
    function round(v) { return Math.round(v * 1000) / 1000; }
    // `box`: null for point text.
    function add(text, size, box, settings) {
        var layer = box ? comp.layers.addBoxText(box, text) : comp.layers.addText(text);
        var p = layer.property("ADBE Text Properties").property("ADBE Text Document"), d = p.value, i, k;
        d.font = "ArialMT";
        d.fontSize = size;
        d.autoLeading = true;
        d.justification = ParagraphJustification.LEFT_JUSTIFY;
        d.autoHyphenate = false;
        p.setValue(d);
        d = p.value;
        for (k in settings) if (settings.hasOwnProperty(k)) set[k](d, settings[k]);
        p.setValue(d);
        d = p.value;
        var lines = [], at = d.baselineLocs;
        for (i = 0; i < at.length; i += 4) {
            // Lines there are and that do not show have no place.
            if (Math.abs(at[i]) < 1e6) lines.push([round(at[i]), round(at[i + 1]), round(at[i + 2])]);
        }
        var r = layer.sourceRectAtTime(0, false);
        cases.push({
            text: text, size: size, box: box ? [d.boxTextPos[0], d.boxTextPos[1], d.boxTextSize[0], d.boxTextSize[1]] : null,
            settings: settings, lines: lines, rect: [round(r.left), round(r.top), round(r.width), round(r.height)]
        });
        layer.remove();
    }
    var w, i, k, all;
    for (w = 180; w <= 480; w += 20) {
        add(words, 30, [w, 900], { every_line: true });
        add(plain, 30, [w, 900], { every_line: true });
    }
    add(words, 30, [300, 900], { every_line: true, justification: "justify_last_left" });
    add(words, 30, [300, 900], { every_line: true, first_line_indent: 40 });
    for (w = 120; w <= 320; w += 40) add("some words here again", 40, [w, 400], { no_break: [5, 15] });
    add("some words here", 40, [150, 200], { no_break: [0, 15] });
    add("some words here", 40, [600, 200], { no_break: [0, 15] });
    add("some words here", 40, null, { no_break: [0, 15] });
    all = [null, "right", "center"];
    for (i = 0; i < 3; i++) for (k = 0; k < 2; k++) {
        var hang = { hanging_punctuation: k === 1 };
        if (all[i]) hang.justification = all[i];
        add("\"Quote, here.\"", 40, [320, 100], hang);
    }
    for (k = 0; k < 2; k++) {
        add("Aa\rBb\rCc", 40, [300, 400], { top_leading: k === 1 });
        add("Aa\rBb\rCc", 40, [300, 400], { top_leading: k === 1, part_size: [3, 5, 80] });
        add("Aa\rBb\rCc", 40, [300, 400], { top_leading: k === 1, part_size: [0, 2, 80] });
        add("Aa\rBb\rCc", 40, [300, 400], { top_leading: k === 1, leading: 30 });
        add("Aa\rBb\rCc", 40, null, { top_leading: k === 1, part_size: [3, 5, 80] });
    }
    add("AVAV", 100, null, {});
    add("AVAV", 100, null, { auto_kern: "none" });
    all = [100, -200, [1, 2, 300], [0, 1, 300], [2, 4, -100]];
    for (i = 0; i < all.length; i++) add("AVAV", 100, null, { kerning: all[i] });
    add("AVAV", 100, null, { kerning: 100, horizontal_scale: 50 });
    add("AVAV", 100, null, { kerning: 100, tracking: 100 });
    add("AVAV", 100, null, { kerning: 100, justification: "right" });
    add("AVAV", 100, null, { kerning: 100, justification: "center" });
    add("AVAV AVAV", 100, [300, 400], { kerning: 100 });
    var texts = ["Two short\rlines Hxg", "A\rB\rC", "A\rB\rC\rD\rE\rF\rG"], aligns = ["center", "bottom", "justify"];
    add(texts[0], 40, [300, 200], { box_inset: 10 });
    add(texts[0], 40, [300, 200], { box_inset: 60 });
    add(words, 30, [300, 900], { box_inset: 25 });
    // AE rounds the corners of a box that is let out: lines there start further
    // in than BAE's, the ones between do not.
    add(texts[0], 40, [300, 200], { box_inset: -30, box_align: "center" });
    add(words, 30, [300, 200], { box_inset: -25, box_align: "center" });
    add(texts[0], 40, [300, 200], { first_baseline_min: -50 });
    for (i = 0; i < 3; i++) for (k = 0; k < 3; k++) {
        add(texts[k], 40, [300, 200], { box_align: aligns[i] });
        add(texts[k], 40, [300, 200], { box_align: aligns[i], box_inset: 10 });
    }
    add("A", 40, [300, 200], { box_align: "center" });
    add("A", 40, [300, 200], { box_align: "justify" });
    add("A\rB\rC", 40, [300, 300], { box_align: "justify", part_size: [2, 3, 80] });
    add("A\rB\rC", 40, [300, 300], { box_align: "justify", space_before: 10 });
    all = ["minimum", "ascent", "cap_height", "leading", "x_height", "em_box", "legacy", "minimum_asian", "typo_ascent"];
    for (i = 0; i < all.length; i++) {
        add(texts[0], 40, [300, 200], { first_baseline: all[i] });
        add(texts[0], 40, [300, 200], { first_baseline: all[i], first_baseline_min: 50 });
        add(texts[0], 40, [300, 200], { first_baseline: all[i], part_size: [4, 6, 60] });
    }
    add(texts[0], 40, [300, 200], { first_baseline: "cap_height", box_align: "center" });
    // JSON, a case on each line.
    function json(v) {
        var out = [], k;
        if (v === null) return "null";
        if (typeof v === "string") return '"' + v.replace(/\\/g, "\\\\").replace(/"/g, '\\"').replace(/\r/g, "\\r") + '"';
        if (typeof v !== "object") return String(v);
        if (v instanceof Array) {
            for (k = 0; k < v.length; k++) out.push(json(v[k]));
            return "[" + out.join(", ") + "]";
        }
        for (k in v) if (v.hasOwnProperty(k)) out.push('"' + k + '": ' + json(v[k]));
        return "{" + out.join(", ") + "}";
    }
    var rows = [];
    for (i = 0; i < cases.length; i++) rows.push(json(cases[i]));
    var file = new File(Folder.temp.fsName + "/bae-text-layouts.json");
    file.encoding = "UTF-8";
    file.open("w");
    file.write("[\n" + rows.join(",\n") + "\n]\n");
    file.close();
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    return cases.length + " cases in " + file.fsName;
})();

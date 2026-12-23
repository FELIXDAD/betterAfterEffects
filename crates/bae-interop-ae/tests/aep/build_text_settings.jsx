// Builds text_settings.aep: a text layer for each value of each setting of
// AE's Character and Paragraph panels and of a text box that scripts can
// change, named after it (AE 26.2.1; Arial).
//   tools/ae/aectl run crates/bae-interop-ae/tests/aep/build_text_settings.jsx
// The script's value is what AE did not take.
(function () {
    var out = new Folder(Folder.temp.fsName + "/bae-aep-fixtures"), refused = [], name, i;
    out.create();
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    var comp = app.project.items.addComp("Text settings", 400, 300, 1, 1, 25);
    function add(name, change) {
        var layer = comp.layers.addBoxText([200, 100], "office fi ffl 12, two\rlines"), p, d;
        layer.name = name;
        p = layer.property("ADBE Text Properties").property("ADBE Text Document");
        d = p.value;
        d.font = "ArialMT";
        d.fontSize = 20;
        p.setValue(d);
        d = p.value;
        try {
            if (change) change(d);
            p.setValue(d);
        } catch (e) {
            refused.push(name + ": " + e.message);
        }
    }
    add("as it is");
    var values = {
        ligature: [true, false], everyLineComposer: [true], noBreak: [true], hangingRoman: [true],
        autoHyphenate: [false], kerning: [50, -20], tracking: [30], tsume: [0.5], fauxBold: [true], fauxItalic: [true],
        horizontalScale: [0.5], verticalScale: [2], baselineShift: [5], leading: [30], boxInsetSpacing: [7],
        boxFirstBaselineAlignmentMinimum: [20], firstLineIndent: [12], startIndent: [6], endIndent: [8], spaceBefore: [4], spaceAfter: [9]
    };
    function one(key, value, name) { add(key + " " + (name || value), function (d) { d[key] = value; }); }
    for (name in values) if (values.hasOwnProperty(name)) {
        for (i = 0; i < values[name].length; i++) one(name, values[name][i]);
    }
    var lists = {
        leadingType: LeadingType, baselineDirection: BaselineDirection, autoKernType: AutoKernType, digitSet: DigitSet,
        fontCapsOption: FontCapsOption, fontBaselineOption: FontBaselineOption, lineJoinType: LineJoinType,
        justification: ParagraphJustification, direction: ParagraphDirection, lineOrientation: LineOrientation,
        boxFirstBaselineAlignment: BoxFirstBaselineAlignment, boxVerticalAlignment: BoxVerticalAlignment,
        boxAutoFitPolicy: BoxAutoFitPolicy
    };
    for (name in lists) if (lists.hasOwnProperty(name)) {
        var all = lists[name].reflect.properties;
        for (i = 0; i < all.length; i++) {
            // MULTIPLE_… is what mixed text has.
            if (!/^(__|MULTIPLE|MIXED)/.test(all[i].name)) one(name, lists[name][all[i].name], all[i].name);
        }
    }
    // Of a part.
    add("parts", function (d) {
        d.characterRange(0, 6).ligature = true;
        d.characterRange(7, 9).noBreak = true;
        d.characterRange(10, 13).kerning = 80;
        d.characterRange(14, 16).digitSet = DigitSet.HINDI_DIGITS;
        d.characterRange(18, 20).autoKernType = AutoKernType.OPTICAL_KERN;
        d.paragraphRange(1, 2).everyLineComposer = true;
        d.paragraphRange(1, 2).hangingRoman = true;
    });
    app.project.save(new File(out.fsName + "/text_settings.aep"));
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    return refused.length + " refused\n" + refused.join("\n") + "\n" + out.fsName;
})();

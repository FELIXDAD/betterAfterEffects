// Run with `tools/ae/aectl run crates/bae-interop-ae/tests/aep/build_t6.jsx`
// (AE 26). It saves the project as .aep and exports it with
// bridges/ae/bae-export.jsx, the ground truth for tests/aep.rs.
// Test project T6 for the .aep reader: text. One layer per character or
// paragraph setting, style runs, paragraphs, box text, keyed source text.
(function () {
    // Output goes to the system temp folder; gzip -9 tN.aep and
    // tN.bae-interchange.json from there into this folder.
    var here = new File($.fileName).parent;
    var out = new Folder(Folder.temp.fsName + "/bae-aep-fixtures");
    out.create();
    var dir = out.fsName + "/";
    var repo = here.parent.parent.parent.parent;
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    var proj = app.project;
    var comp = proj.items.addComp("Text", 1280, 720, 1, 4, 30);
    var make = function (name, change) {
        var l = comp.layers.addText("Sample Text");
        l.name = name;
        var p = l.property("ADBE Text Properties").property("ADBE Text Document");
        var d = p.value;
        d.font = "Helvetica";
        d.fontSize = 36;
        d.fillColor = [0.9, 0.9, 0.9];
        d.applyStroke = false;
        d.tracking = 0;
        d.justification = ParagraphJustification.LEFT_JUSTIFY;
        if (change) change(d);
        p.setValue(d);
        return l;
    };
    make("base");
    make("size", function (d) { d.fontSize = 72; });
    make("fill", function (d) { d.fillColor = [1, 0.25, 0.5]; });
    make("stroke", function (d) { d.applyStroke = true; d.strokeColor = [0, 0.5, 1]; d.strokeWidth = 5; d.strokeOverFill = false; });
    make("nofill", function (d) { d.applyFill = false; d.applyStroke = true; d.strokeColor = [1, 1, 0]; d.strokeWidth = 2; });
    make("tracking", function (d) { d.tracking = 50; });
    make("leading", function (d) { d.autoLeading = false; d.leading = 80; });
    make("shift", function (d) { d.baselineShift = 10; });
    make("bold", function (d) { d.fauxBold = true; });
    make("italic", function (d) { d.fauxItalic = true; });
    make("caps", function (d) { d.fontCapsOption = FontCapsOption.FONT_ALL_CAPS; });
    make("smallcaps", function (d) { d.fontCapsOption = FontCapsOption.FONT_SMALL_CAPS; });
    make("scale", function (d) { d.horizontalScale = 1.5; d.verticalScale = 0.75; });
    make("super", function (d) { d.fontBaselineOption = FontBaselineOption.FONT_FAUXED_SUPERSCRIPT; });
    make("sub", function (d) { d.fontBaselineOption = FontBaselineOption.FONT_FAUXED_SUBSCRIPT; });
    make("tsume", function (d) { d.tsume = 0.5; });
    make("font", function (d) { d.font = "Courier"; });
    make("center", function (d) { d.justification = ParagraphJustification.CENTER_JUSTIFY; });
    make("right", function (d) { d.justification = ParagraphJustification.RIGHT_JUSTIFY; });
    make("justify", function (d) { d.justification = ParagraphJustification.FULL_JUSTIFY_LASTLINE_LEFT; });
    make("justify_right", function (d) { d.justification = ParagraphJustification.FULL_JUSTIFY_LASTLINE_RIGHT; });
    make("justify_center", function (d) { d.justification = ParagraphJustification.FULL_JUSTIFY_LASTLINE_CENTER; });
    make("justify_all", function (d) { d.justification = ParagraphJustification.FULL_JUSTIFY_LASTLINE_FULL; });
    make("allsmallcaps", function (d) { d.fontCapsOption = FontCapsOption.FONT_ALL_SMALL_CAPS; });
    make("vertical", function (d) { d.lineOrientation = LineOrientation.VERTICAL_RIGHT_TO_LEFT; });
    make("indents", function (d) {
        d.firstLineIndent = 10; d.startIndent = 20; d.endIndent = 30; d.spaceBefore = 5; d.spaceAfter = 7;
    });
    // Box text.
    var box = comp.layers.addBoxText([300, 200], "Box text that wraps");
    box.name = "box";
    // Style runs (scripts cannot set one paragraph's justification).
    var runs = make("runs", function (d) { d.text = "Red big\rBlue small"; });
    var rp = runs.property("ADBE Text Properties").property("ADBE Text Document");
    var rd = rp.value;
    var a = rd.characterRange(0, 7);
    a.fillColor = [1, 0, 0];
    a.fontSize = 60;
    var b = rd.characterRange(8, 18);
    b.fillColor = [0, 0, 1];
    b.fontSize = 20;
    rp.setValue(rd);
    // Keyed source text.
    var keyed = make("keyed");
    var kp = keyed.property("ADBE Text Properties").property("ADBE Text Document");
    var k0 = kp.value;
    k0.text = "First";
    kp.setValueAtTime(0, k0);
    var k1 = kp.value;
    k1.text = "Second";
    k1.fontSize = 50;
    kp.setValueAtTime(2, k1);
    proj.save(new File(dir + "t6.aep"));
    BAE_EXPORT_OPTIONS = {outputPath: dir + "t6.bae-interchange.json", pretty: true};
    $.evalFile(repo.fsName + "/bridges/ae/bae-export.jsx");
    return dir + " done";
})();

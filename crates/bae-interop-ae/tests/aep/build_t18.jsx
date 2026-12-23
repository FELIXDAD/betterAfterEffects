// Run with `tools/ae/aectl run crates/bae-interop-ae/tests/aep/build_t18.jsx`
// (AE 26). It saves the project as .aep (no export).
// Test project T18 for the .aep reader: text fill and stroke. A layer
// without fill, strokes with round and bevel joins, and one per More
// Options > Fill & Stroke setting.
(function () {
    // Output goes to the system temp folder; gzip -9 -n t18.aep from there
    // into this folder.
    var out = new Folder(Folder.temp.fsName + "/bae-aep-fixtures");
    out.create();
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    var comp = app.project.items.addComp("Paint", 640, 360, 1, 2, 30);
    var make = function (name, change, order) {
        var l = comp.layers.addText("Hi");
        l.name = name;
        var p = l.property("ADBE Text Properties").property("ADBE Text Document");
        var d = p.value;
        d.fontSize = 60;
        d.fillColor = [1, 0, 0];
        d.applyStroke = true;
        d.strokeColor = [0, 0, 1];
        d.strokeWidth = 8;
        change(d);
        p.setValue(d);
        if (order) {
            l.property("ADBE Text Properties").property("ADBE Text More Options")
                .property("ADBE Text Render Order").setValue(order);
        }
        return l;
    };
    make("nofill", function (d) { d.applyFill = false; });
    make("round", function (d) { d.lineJoinType = LineJoinType.LINE_JOIN_ROUND; });
    make("bevel", function (d) { d.lineJoinType = LineJoinType.LINE_JOIN_BEVEL; });
    make("fills_over", function (d) { d.strokeOverFill = true; }, 2);
    make("strokes_over", function (d) { d.strokeOverFill = false; }, 3);
    app.project.save(new File(out.fsName + "/t18.aep"));
    return "saved " + out.fsName + "/t18.aep";
})();

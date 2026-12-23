// Run with `tools/ae/aectl run crates/bae-interop-ae/tests/aep/build_t37.jsx`
// (AE 26), then gzip -9 -n <Folder.temp>/bae-aep-fixtures/t37.aep into
// this folder.
// Test project T37 for the .aep reader: a stroke's dashes. Comp "Dashes"
// (300x200, 25 fps), one shape layer per case, each a line stroked 12 px
// wide (item "Stroke"):
//   "pair": Dash 40, Gap 20, Offset -25;
//   "dash": Dash alone, at the 10 px AE adds it with;
//   "six": three dashes and gaps, Offset 7;
//   "keys": Dash 10 to 50 and Offset 0 to 100 (eased) over a second, Gap by
//     an expression (20 + 10 * time);
//   "gradient": a gradient stroke, Dash 30, Gap 12, Offset 0 to -60;
//   "solid": no dashes; its layer turns by an expression reading the offset
//     of "keys".
// The return value lists each dash as AE reads it at 0 s and 0.48 s, and
// the turned layer.
(function () {
    var out = new Folder(Folder.temp.fsName + "/bae-aep-fixtures");
    out.create();
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    var proj = app.project;
    var comp = proj.items.addComp("Dashes", 300, 200, 1, 2, 25);
    function mn(name) {
        return "ADBE Vector " + name;
    }
    // A layer with a line and a stroke; returns the stroke's Dashes.
    function layer(name, kind) {
        var l = comp.layers.addShape();
        l.name = name;
        var root = l.property("ADBE Root Vectors Group");
        var line = new Shape();
        line.vertices = [[-130, 0], [130, 0]];
        line.closed = false;
        root.addProperty("ADBE Vector Shape - Group").property("ADBE Vector Shape").setValue(line);
        var s = root.addProperty("ADBE Vector Graphic - " + kind);
        s.name = "Stroke";
        s.property(mn("Stroke Width")).setValue(12);
        return s.property(mn("Stroke Dashes"));
    }
    function add(dashes, name, value) {
        var p = dashes.addProperty(mn("Stroke " + name));
        if (value !== undefined) p.setValue(value);
        return p;
    }
    var d = layer("pair", "Stroke");
    add(d, "Dash 1", 40);
    add(d, "Gap 1", 20);
    add(d, "Offset", -25);
    add(layer("dash", "Stroke"), "Dash 1");
    d = layer("six", "Stroke");
    var six = [["Dash 1", 40], ["Gap 1", 10], ["Dash 2", 20], ["Gap 2", 15], ["Dash 3", 5], ["Gap 3", 8], ["Offset", 7]];
    for (var i = 0; i < six.length; i++) add(d, six[i][0], six[i][1]);
    d = layer("keys", "Stroke");
    add(d, "Dash 1");
    add(d, "Gap 1");
    add(d, "Offset");
    var dash = d.property(mn("Stroke Dash 1"));
    dash.setValueAtTime(0, 10);
    dash.setValueAtTime(1, 50);
    d.property(mn("Stroke Gap 1")).expression = "20 + 10 * time";
    var offset = d.property(mn("Stroke Offset"));
    offset.setValueAtTime(0, 0);
    offset.setValueAtTime(1, 100);
    var ease = [new KeyframeEase(0, 75)];
    offset.setTemporalEaseAtKey(1, ease, ease);
    offset.setTemporalEaseAtKey(2, ease, ease);
    d = layer("gradient", "G-Stroke");
    add(d, "Dash 1", 30);
    add(d, "Gap 1", 12);
    add(d, "Offset");
    d.property(mn("Stroke Offset")).setValueAtTime(0, 0);
    d.property(mn("Stroke Offset")).setValueAtTime(1, -60);
    layer("solid", "Stroke");
    var turned = comp.layer("solid").property("ADBE Transform Group").property("ADBE Rotate Z");
    turned.expression = 'thisComp.layer("keys").content("Stroke").dash.offset + content("Stroke").strokeWidth';

    var notes = [];
    for (i = 1; i <= comp.numLayers; i++) {
        var l = comp.layer(i);
        d = l.property("ADBE Root Vectors Group").property("Stroke").property(mn("Stroke Dashes"));
        var values = [];
        for (var j = 1; j <= d.numProperties; j++) {
            var p = d.property(j);
            if (p.canSetExpression) {
                values.push(p.matchName.replace("ADBE Vector Stroke ", "") + " " + p.valueAtTime(0, false) + " " + p.valueAtTime(0.48, false));
            }
        }
        notes.push(l.name + ": " + values.join(", "));
    }
    notes.push("turned " + turned.valueAtTime(0, false) + " " + turned.valueAtTime(0.48, false) + " " + turned.expressionError);
    proj.save(new File(out.fsName + "/t37.aep"));
    return notes.join("; ");
})();

// Run with `tools/ae/aectl run crates/bae-interop-ae/tests/aep/build_wiggle_transform.jsx`
// (AE 26), then gzip -9 -n <Folder.temp>/bae-aep-fixtures/wiggle_transform.aep
// into this folder. The script's value is each layer's name and its bounds
// (left, top, right, bottom) at 0 s, 0.52 s and 1.4 s as AE draws it from the
// saved project (the expected values of the tests here and in bae-vector).
// Test project: a Wiggle Transform for each property, on two paths, under a
// Repeater, on a group, with keyframes on Wiggles/Second; a Wiggle Paths; and
// the points of a Twist and a Wiggle Transform, one with keyframes.
(function () {
    var out = new Folder(Folder.temp.fsName + "/bae-aep-fixtures");
    out.create();
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    var comp = app.project.items.addComp("Wiggle", 1000, 500, 1, 4, 25);
    function add(group, name, values) {
        var p = group.addProperty("ADBE Vector " + name), i = p.propertyIndex, k;
        p = group.property(i);
        for (k in values || {}) p.property("ADBE Vector " + k).setValue(values[k]);
        return p;
    }
    function rect(group, x, w, h) {
        add(group, "Shape - Rect", { "Rect Size": [w, h], "Rect Position": [x, 0] });
    }
    function wiggle(group, values, transform) {
        var p = add(group, "Filter - Wiggler", values), t = p.property("ADBE Vector Wiggler Transform"), k;
        for (k in transform) t.property("ADBE Vector Wiggler " + k).setValue(transform[k]);
        return p;
    }
    function shape(name) {
        var layer = comp.layers.addShape();
        layer.name = name;
        return layer.property("ADBE Root Vectors Group");
    }
    var g = shape("points"), point;
    rect(g, 0, 100, 60);
    add(g, "Filter - Twist", { "Twist Angle": 40, "Twist Center": [30, 20] });
    wiggle(g, {}, { Anchor: [15, 25] });
    point = g.property("ADBE Vector Filter - Wiggler").property("ADBE Vector Wiggler Transform").property("ADBE Vector Wiggler Position");
    point.setValueAtTime(0, [10, 20]);
    point.setValueAtTime(1, [200, 100]);
    add(g, "Graphic - Fill");
    g = shape("position");
    rect(g, 0, 100, 60);
    wiggle(g, {}, { Position: [200, 100] });
    add(g, "Graphic - Fill");
    g = shape("turned");
    rect(g, 0, 100, 60);
    wiggle(g, { "Random Seed": 2, "Correlation": 80, "Temporal Phase": 40, "Spatial Phase": 70 }, { Rotation: 90, Anchor: [150, -40] });
    add(g, "Graphic - Fill");
    g = shape("scaled");
    rect(g, 30, 100, 60);
    wiggle(g, { "Xform Temporal Freq": 5, "Random Seed": 7 }, { Scale: [80, 40], Anchor: [-60, 20], Position: [50, 0] });
    add(g, "Graphic - Fill");
    g = shape("two paths");
    rect(g, -1000, 100, 60);
    rect(g, 1000, 100, 600);
    wiggle(g, {}, { Position: [200, 100] });
    add(g, "Graphic - Fill");
    g = shape("copies");
    rect(g, -1000, 100, 60);
    rect(g, 1000, 100, 600);
    add(g, "Filter - Repeater", { "Repeater Copies": 3 }).property("ADBE Vector Repeater Transform").property("ADBE Vector Repeater Position").setValue([4000, 0]);
    wiggle(g, {}, { Position: [200, 100] });
    add(g, "Graphic - Fill");
    g = shape("group");
    var inner = add(g, "Group");
    rect(inner.property("ADBE Vectors Group"), 0, 100, 60);
    inner = g.property(1);
    inner.property("ADBE Vector Transform Group").property("ADBE Vector Scale").setValue([200, 50]);
    inner.property("ADBE Vector Transform Group").property("ADBE Vector Position").setValue([300, 0]);
    wiggle(g, { "Random Seed": 1 }, { Position: [200, 100], Rotation: 45 });
    add(g, "Graphic - Fill");
    g = shape("in group");
    inner = add(g, "Group").property("ADBE Vectors Group");
    rect(inner, 0, 100, 60);
    wiggle(inner, {}, { Position: [200, 100] });
    add(inner, "Graphic - Fill");
    g = shape("keys");
    rect(g, 0, 100, 60);
    var f = wiggle(g, {}, { Position: [200, 100] }).property("ADBE Vector Xform Temporal Freq");
    f.setValueAtTime(0, 1);
    f.setValueAtTime(1, 6);
    add(g, "Graphic - Fill");
    g = shape("paths");
    rect(g, 0, 100, 60);
    add(g, "Filter - Roughen", { "Roughen Size": 40, "Roughen Detail": 0 });
    add(g, "Graphic - Fill");
    var file = new File(out.fsName + "/wiggle_transform.aep"), rows = [], T = [0, 0.52, 1.4], i, t, r, layer, row;
    app.project.save(file);
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.open(file);
    for (i = 1; i <= app.project.numItems; i += 1) if (app.project.item(i).name === "Wiggle") comp = app.project.item(i);
    for (i = comp.numLayers; i >= 1; i -= 1) {
        layer = comp.layer(i);
        row = [];
        for (t = 0; t < T.length; t += 1) {
            r = layer.sourceRectAtTime(T[t], false);
            row.push([r.left.toFixed(3), r.top.toFixed(3), (r.left + r.width).toFixed(3), (r.top + r.height).toFixed(3)].join(", "));
        }
        rows.push(layer.name + ": " + row.join(" | "));
    }
    return rows.join("\n");
}());

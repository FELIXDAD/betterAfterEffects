// Run with `tools/ae/aectl run crates/bae-interop-ae/tests/aep/build_paths.jsx`
// (AE 26), then gzip -9 -n <Folder.temp>/bae-aep-fixtures/paths.aep into this
// folder. The script's value is each mask's feather as AE has it.
// Test project: paths nobody has drawn yet (a shape group's, a mask's), and
// masks with variable-width feather of every kind of point, one on the last of
// 300 segments.
(function () {
    var out = new Folder(Folder.temp.fsName + "/bae-aep-fixtures"), log = [];
    out.create();
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    app.project.bitsPerChannel = 8;
    var comp = app.project.items.addComp("Paths", 400, 300, 1, 2, 25);
    // Counterclockwise, as AE's tool draws it.
    var square = [[300, 80], [100, 80], [100, 220], [300, 220]];
    // points: [segment, place on it, radius, hold, tension, inner, corner angle]
    function path(vertices, points, open) {
        var s = new Shape(), of = [[], [], [], [], [], [], []], i, k;
        s.vertices = vertices;
        s.closed = !open;
        for (i = 0; i < points.length; i += 1) for (k = 0; k < 7; k += 1) of[k].push(points[i][k]);
        s.featherSegLocs = of[0];
        s.featherRelSegLocs = of[1];
        s.featherRadii = of[2];
        s.featherInterps = of[3];
        s.featherTensions = of[4];
        s.featherTypes = of[5];
        s.featherRelCornerAngles = of[6];
        return s;
    }
    function mask(name) {
        var l = comp.layers.addSolid([1, 1, 1], name, 400, 300, 1);
        return l.property("ADBE Mask Parade").addProperty("ADBE Mask Atom").property("ADBE Mask Shape");
    }
    var shape = comp.layers.addShape();
    shape.name = "empty shape";
    shape.property("ADBE Root Vectors Group").addProperty("ADBE Vector Shape - Group");
    mask("empty mask");
    mask("one point").setValue(path(square, [[1, 0.25, 40, 0, 0, 0, 0]]));
    mask("points").setValue(path(square, [[0, 0.1, 40, 0, 0, 0, 0], [1, 0.25, 20, 1, 0.25, 0, 0], [2, 0.5, -30, 0, 0.5, 1, 0], [3, 0.75, 10, 1, 0.125, 0, 0]]));
    mask("corners").setValue(path(square, [[0, 1, 40, 0, 0, 0, 0.5], [2, 1, 25, 0, 0, 0, -0.25]]));
    mask("open").setValue(path(square, [[0, 0.5, 40, 0, 0, 0, 0], [1, 0.5, 30, 0, 0, 0, 0]], true));
    var keyed = mask("keyed");
    keyed.setValueAtTime(0, path(square, [[0, 0.5, 40, 0, 0, 0, 0], [2, 0.5, 10, 0, 0, 0, 0]]));
    keyed.setValueAtTime(1, path([[320, 90], [120, 80], [100, 200], [300, 220]], [[0, 0.25, 10, 0, 0, 0, 0], [2, 0.75, 50, 0, 0, 0, 0]]));
    // Clockwise.
    var many = [], i;
    for (i = 0; i < 300; i += 1) many.push([200 + 100 * Math.cos(i / 150 * Math.PI), 150 + 100 * Math.sin(i / 150 * Math.PI)]);
    mask("many vertices").setValue(path(many, [[10, 0.5, 40, 0, 0, 0, 0], [299, 0.5, 20, 0, 0, 0, 0]]));
    app.project.save(new File(out.fsName + "/paths.aep"));
    for (i = 1; i <= comp.numLayers; i += 1) {
        var m = comp.layer(i).property("ADBE Mask Parade");
        if (!m || !m.numProperties) continue;
        var s = m.property(1).property("ADBE Mask Shape").value;
        log.push(comp.layer(i).name + ": " + [String(s.featherSegLocs), String(s.featherRelSegLocs), String(s.featherRadii), String(s.featherInterps), String(s.featherTensions), String(s.featherTypes), String(s.featherRelCornerAngles)].join(" | "));
    }
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    return log.join("\n");
})();

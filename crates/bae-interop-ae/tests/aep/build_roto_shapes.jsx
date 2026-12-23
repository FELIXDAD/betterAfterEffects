// Run with `tools/ae/aectl run crates/bae-interop-ae/tests/aep/build_roto_shapes.jsx`
// (AE 26), then gzip -9 -n <Folder.temp>/bae-aep-fixtures/roto_shapes.aep into
// this folder.
// Test project: shape paths with RotoBezier on (Layer › Mask and Shape Path ›
// RotoBezier; scripts cannot set it, so through the menu command with the
// path selected), one without keys and one with, beside the same path
// without RotoBezier.
(function () {
    var out = new Folder(Folder.temp.fsName + "/bae-aep-fixtures");
    out.create();
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    app.project.bitsPerChannel = 8;
    var comp = app.project.items.addComp("Roto", 400, 300, 1, 2, 25);
    comp.openInViewer();
    function shape(vertices) {
        var s = new Shape();
        s.vertices = vertices;
        s.closed = true;
        return s;
    }
    var first = shape([[100, 80], [300, 100], [280, 220], [120, 200]]);
    var second = shape([[120, 60], [320, 120], [260, 240], [90, 180]]);
    function path(l) {
        return l.property("ADBE Root Vectors Group").property(1).property("ADBE Vectors Group").property(1);
    }
    function layer(name) {
        var l = comp.layers.addShape();
        l.name = name;
        var g = l.property("ADBE Root Vectors Group").addProperty("ADBE Vector Group");
        g.name = "Shape";
        g.property("ADBE Vectors Group").addProperty("ADBE Vector Shape - Group");
        path(l).name = "Outline";
        path(l).property("ADBE Vector Shape").setValue(first);
        l.property("ADBE Root Vectors Group").property(1).property("ADBE Vectors Group")
            .addProperty("ADBE Vector Graphic - Fill");
        return l;
    }
    function roto(l) {
        for (var i = 1; i <= comp.numLayers; i += 1) comp.layer(i).selected = false;
        l.selected = true;
        // The path group (its Path stream alone does not take the command).
        path(l).selected = true;
        app.executeCommand(app.findMenuCommandId("RotoBezier"));
        l.selected = false;
    }
    layer("plain");
    roto(layer("roto"));
    var keyed = layer("roto keyed");
    roto(keyed);
    var p = path(keyed).property("ADBE Vector Shape");
    p.setValueAtTime(0, first);
    p.setValueAtTime(1, second);
    app.project.save(new File(out.fsName + "/roto_shapes.aep"));
    return "ok";
})();

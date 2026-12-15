// Run with `tools/ae/aectl run crates/bae-interop-ae/tests/aep/build_t19.jsx`
// (AE 26), then by hand in the Timeline (scripting cannot reach the chain):
// click the Constrain Proportions chain beside S1's Scale and beside the
// shape group's Scale (Contents > Group 1 > Transform: Group 1) to turn both
// off, and File > Save. gzip -9 -n t19.aep into this folder.
// Test project T19 for the .aep reader: Constrain Proportions off (`tdsb`
// bit 13) on a 3D layer's Scale and a shape group's Scale; on (the default)
// on the rectangle's and ellipse's Size, the repeater's and a text
// animator's Scale.
(function () {
    var out = new Folder(Folder.temp.fsName + "/bae-aep-fixtures");
    out.create();
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    var c = app.project.items.addComp("gui", 640, 360, 1, 10, 30);
    c.layers.addSolid([0.3, 0.3, 0.3], "S4", 640, 360, 1);
    c.layers.addSolid([0.4, 0.4, 0.4], "S3", 640, 360, 1);
    var s2 = c.layers.addSolid([0.5, 0.5, 0.5], "S2", 640, 360, 1);
    var s1 = c.layers.addSolid([0.6, 0.6, 0.6], "S1", 640, 360, 1);
    s2.shy = true;
    c.hideShyLayers = true;
    s1.threeDLayer = true;
    s1.transform.scale.setValue([50, 50, 50]);
    var sh = c.layers.addShape();
    sh.name = "Sh";
    var root = sh.property("ADBE Root Vectors Group");
    var vg = root.addProperty("ADBE Vector Group").property("ADBE Vectors Group");
    vg.addProperty("ADBE Vector Shape - Rect");
    vg.addProperty("ADBE Vector Shape - Ellipse");
    vg.addProperty("ADBE Vector Graphic - Fill");
    root.addProperty("ADBE Vector Filter - Repeater");
    var tx = c.layers.addText("T");
    tx.name = "Tx";
    tx.property("ADBE Text Properties").property("ADBE Text Animators")
        .addProperty("ADBE Text Animator").property("ADBE Text Animator Properties")
        .addProperty("ADBE Text Scale 3D");
    c.openInViewer();
    app.project.save(new File(out.fsName + "/t19.aep"));
    return "saved; now turn the two chains off by hand and save again";
})();

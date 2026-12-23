// Run with `tools/ae/aectl run crates/bae-interop-ae/tests/aep/build_t21.jsx`
// (AE 26), then gzip -9 -n t21.aep into this folder.
// Test project T21 for the .aep writer (#1087): how AE stores the point
// properties of shapes and text animators (spatial or not: the layout of
// their values and keyframes), each set away from its default so AE writes
// it, and keyed paths and points. (A camera's or light's point of interest
// is its "ADBE Anchor Point"; BAE does not write those layers to .aep.)
(function () {
    var out = new Folder(Folder.temp.fsName + "/bae-aep-fixtures");
    out.create();
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    var c = app.project.items.addComp("points", 640, 360, 1, 2, 30);

    // Shapes: a group's transform, a rectangle, an ellipse, a star, a
    // repeater and a gradient fill, every point moved.
    var sh = c.layers.addShape();
    sh.name = "Sh";
    var root = sh.property("ADBE Root Vectors Group");
    var g = root.addProperty("ADBE Vector Group");
    g.name = "G";
    var items = g.property("ADBE Vectors Group");
    var rect = items.addProperty("ADBE Vector Shape - Rect");
    rect.property("ADBE Vector Rect Position").setValue([10, 20]);
    var ell = items.addProperty("ADBE Vector Shape - Ellipse");
    ell.property("ADBE Vector Ellipse Position").setValue([30, 40]);
    var star = items.addProperty("ADBE Vector Shape - Star");
    star.property("ADBE Vector Star Position").setValue([50, 60]);
    var path = items.addProperty("ADBE Vector Shape - Group");
    var s = new Shape();
    s.vertices = [[0, 0], [100, 0], [100, 80]];
    s.closed = true;
    var s2 = new Shape();
    s2.vertices = [[0, 0], [120, 10], [90, 90]];
    s2.closed = true;
    path.property("ADBE Vector Shape").setValueAtTime(0, s);
    path.property("ADBE Vector Shape").setValueAtTime(1, s2);
    var grad = items.addProperty("ADBE Vector Graphic - G-Fill");
    grad.property("ADBE Vector Grad Start Pt").setValue([-20, 5]);
    grad.property("ADBE Vector Grad End Pt").setValue([70, 15]);
    var rep = items.addProperty("ADBE Vector Filter - Repeater");
    var rt = rep.property("ADBE Vector Repeater Transform");
    rt.property("ADBE Vector Repeater Anchor").setValue([3, 4]);
    rt.property("ADBE Vector Repeater Position").setValue([90, 5]);
    var gt = g.property("ADBE Vector Transform Group");
    gt.property("ADBE Vector Anchor").setValue([7, 8]);
    gt.property("ADBE Vector Position").setValueAtTime(0, [0, 0]);
    gt.property("ADBE Vector Position").setValueAtTime(1, [40, 30]);

    // Text: an animator's anchor point and position.
    var tx = c.layers.addText("Points");
    tx.name = "Tx";
    var an = tx.property("ADBE Text Properties").property("ADBE Text Animators")
        .addProperty("ADBE Text Animator");
    var ap = an.property("ADBE Text Animator Properties");
    ap.addProperty("ADBE Text Anchor Point 3D").setValue([5, 6, 0]);
    ap.addProperty("ADBE Text Position 3D").setValue([0, -50, 0]);

    app.project.save(new File(out.fsName + "/t21.aep"));
    return out.fsName + "/t21.aep";
})();

// Run with `tools/ae/aectl run crates/bae-interop-ae/tests/aep/build_t8.jsx`
// (AE 26). It saves the project as .aep and exports it with
// bridges/ae/bae-export.jsx, the ground truth for tests/aep.rs.
// Test project T8 for the .aep reader: shape layer contents (groups,
// primitives, paths, fills, strokes, gradients, operators, keys).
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
    var comp = proj.items.addComp("Shapes", 1280, 720, 1, 4, 30);
    var l = comp.layers.addShape();
    l.name = "shapes";
    var root = l.property("ADBE Root Vectors Group");
    // Group 1: rectangle, fill, stroke with dashes; group transform.
    var g1 = root.addProperty("ADBE Vector Group");
    g1.name = "Box";
    var c1 = g1.property("ADBE Vectors Group");
    var rect = c1.addProperty("ADBE Vector Shape - Rect");
    rect.property("ADBE Vector Rect Size").setValue([200, 120]);
    rect.property("ADBE Vector Rect Position").setValue([10, 20]);
    rect.property("ADBE Vector Rect Roundness").setValue(12);
    var fill = c1.addProperty("ADBE Vector Graphic - Fill");
    fill.property("ADBE Vector Fill Color").setValue([0.2, 0.6, 1, 1]);
    fill.property("ADBE Vector Fill Opacity").setValue(80);
    fill.property("ADBE Vector Fill Rule").setValue(2);
    fill.property("ADBE Vector Blend Mode").setValue(3);
    var st = c1.addProperty("ADBE Vector Graphic - Stroke");
    st.property("ADBE Vector Stroke Color").setValue([1, 1, 0, 1]);
    st.property("ADBE Vector Stroke Width").setValue(6);
    st.property("ADBE Vector Stroke Line Cap").setValue(2);
    st.property("ADBE Vector Stroke Line Join").setValue(2);
    var dashes = st.property("ADBE Vector Stroke Dashes");
    dashes.addProperty("ADBE Vector Stroke Dash 1").setValue(10);
    dashes.addProperty("ADBE Vector Stroke Gap 1").setValue(5);
    dashes.addProperty("ADBE Vector Stroke Offset").setValue(3);
    var tr = g1.property("ADBE Vector Transform Group");
    tr.property("ADBE Vector Position").setValue([100, 50]);
    tr.property("ADBE Vector Scale").setValue([90, 110]);
    tr.property("ADBE Vector Rotation").setValue(15);
    tr.property("ADBE Vector Group Opacity").setValue(70);
    // Group 2 (nested): ellipse and star, gradient fill, trim paths.
    var g2 = root.addProperty("ADBE Vector Group");
    g2.name = "Outer";
    var inner = g2.property("ADBE Vectors Group").addProperty("ADBE Vector Group");
    inner.name = "Inner";
    var ci = inner.property("ADBE Vectors Group");
    var el = ci.addProperty("ADBE Vector Shape - Ellipse");
    el.property("ADBE Vector Ellipse Size").setValue([80, 60]);
    var star = ci.addProperty("ADBE Vector Shape - Star");
    star.property("ADBE Vector Star Type").setValue(2);
    star.property("ADBE Vector Star Points").setValue(6);
    star.property("ADBE Vector Star Outer Radius").setValue(70);
    star.property("ADBE Vector Star Rotation").setValueAtTime(0, 0);
    star.property("ADBE Vector Star Rotation").setValueAtTime(2, 90);
    var gf = ci.addProperty("ADBE Vector Graphic - G-Fill");
    gf.property("ADBE Vector Grad Type").setValue(2);
    gf.property("ADBE Vector Grad Start Pt").setValue([-30, 0]);
    gf.property("ADBE Vector Grad End Pt").setValue([30, 10]);
    var trim = ci.addProperty("ADBE Vector Filter - Trim");
    trim.property("ADBE Vector Trim Start").setValue(10);
    trim.property("ADBE Vector Trim End").setValueAtTime(0, 0);
    trim.property("ADBE Vector Trim End").setValueAtTime(1, 100);
    trim.property("ADBE Vector Trim Offset").setValue(45);
    // A free path with keys, a repeater, round corners, merge paths.
    var g3 = root.addProperty("ADBE Vector Group");
    var c3 = g3.property("ADBE Vectors Group");
    var path = c3.addProperty("ADBE Vector Shape - Group");
    var s0 = new Shape();
    s0.vertices = [[0, 0], [100, 0], [50, 80]];
    s0.inTangents = [[0, 0], [-20, 0], [0, 0]];
    s0.outTangents = [[0, 0], [20, 0], [0, 0]];
    s0.closed = true;
    var s1 = new Shape();
    s1.vertices = [[0, 0], [120, 20], [60, 100]];
    s1.closed = true;
    path.property("ADBE Vector Shape").setValueAtTime(0, s0);
    path.property("ADBE Vector Shape").setValueAtTime(2, s1);
    c3.addProperty("ADBE Vector Graphic - Fill");
    var rep = c3.addProperty("ADBE Vector Filter - Repeater");
    rep.property("ADBE Vector Repeater Copies").setValue(5);
    rep.property("ADBE Vector Repeater Offset").setValue(1);
    rep.property("ADBE Vector Repeater Transform").property("ADBE Vector Repeater Position").setValue([60, 0]);
    rep.property("ADBE Vector Repeater Transform").property("ADBE Vector Repeater Rotation").setValue(10);
    rep.property("ADBE Vector Repeater Transform").property("ADBE Vector Repeater Opacity 2").setValue(30);
    var rc = c3.addProperty("ADBE Vector Filter - RC");
    rc.property("ADBE Vector RoundCorner Radius").setValue(8);
    var mg = c3.addProperty("ADBE Vector Filter - Merge");
    mg.property("ADBE Vector Merge Type").setValue(3);
    g3.enabled = false;
    proj.save(new File(dir + "t8.aep"));
    BAE_EXPORT_OPTIONS = {outputPath: dir + "t8.bae-interchange.json", pretty: true};
    $.evalFile(repo.fsName + "/bridges/ae/bae-export.jsx");
    return dir + " done";
})();

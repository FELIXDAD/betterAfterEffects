// Run with `tools/ae/aectl run crates/bae-interop-ae/tests/aep/build_t4.jsx`
// (AE 26). It saves the project as .aep and exports it with
// bridges/ae/bae-export.jsx, the ground truth for tests/aep.rs.
// Test project T4 for the .aep reader: effects (every parameter kind, keys,
// expressions, renamed and disabled instances, layer parameters).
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
    var comp = proj.items.addComp("Effects", 640, 360, 1, 4, 30);
    var matte = comp.layers.addSolid([1, 1, 1], "matte", 640, 360, 1, 4);
    var a = comp.layers.addSolid([0.2, 0.4, 0.8], "blurred", 640, 360, 1, 4);
    var fx = a.property("ADBE Effect Parade");
    // Slider, popup, checkbox; keys on the slider.
    var blur = fx.addProperty("ADBE Gaussian Blur 2");
    blur.property("ADBE Gaussian Blur 2-0001").setValueAtTime(0, 0);
    blur.property("ADBE Gaussian Blur 2-0001").setValueAtTime(2, 40);
    blur.property("ADBE Gaussian Blur 2-0002").setValue(2);
    blur.property("ADBE Gaussian Blur 2-0003").setValue(1);
    // Color, a renamed instance.
    var fill = fx.addProperty("ADBE Fill");
    fill.name = "Red Fill";
    fill.property("ADBE Fill-0002").setValue([1, 0, 0, 1]);
    fill.property("ADBE Fill-0005").setValue(0.5);
    // Point and angle, keyed point, expression on the angle.
    var tr = fx.addProperty("ADBE Geometry2");
    tr.property("ADBE Geometry2-0002").setValueAtTime(0, [100, 100]);
    tr.property("ADBE Geometry2-0002").setValueAtTime(1, [300, 200]);
    tr.property("ADBE Geometry2-0007").setValue(30);
    tr.property("ADBE Geometry2-0007").expression = "time * 45";
    // A disabled effect.
    var glow = fx.addProperty("ADBE Glo2");
    glow.enabled = false;
    // A layer parameter.
    var b = comp.layers.addSolid([0.9, 0.6, 0.1], "matted", 640, 360, 1, 4);
    var sm = b.property("ADBE Effect Parade").addProperty("ADBE Set Matte3");
    sm.property("ADBE Set Matte3-0001").setValue(matte.index);
    // Expression controls, a 3D point, custom data (Curves).
    var c = comp.layers.addNull(4);
    c.name = "controls";
    var cfx = c.property("ADBE Effect Parade");
    cfx.addProperty("ADBE Slider Control").property(1).setValue(12.5);
    cfx.addProperty("ADBE Checkbox Control").property(1).setValue(1);
    cfx.addProperty("ADBE Color Control").property(1).setValue([0.25, 0.5, 0.75, 1]);
    cfx.addProperty("ADBE Angle Control").property(1).setValue(-90);
    cfx.addProperty("ADBE Point3D Control").property(1).setValue([10, 20, 30]);
    var dd = cfx.addProperty("ADBE Dropdown Control");
    cfx.addProperty("ADBE Layer Control").property(1).setValue(matte.index);
    a.property("ADBE Effect Parade").addProperty("ADBE CurvesCustom");
    // Points on layers without a source and on a pre-comp.
    var sh = comp.layers.addShape();
    sh.name = "shape";
    var sp = sh.property("ADBE Effect Parade").addProperty("ADBE Geometry2");
    sp.property("ADBE Geometry2-0001").setValue([40, 50]);
    var tx = comp.layers.addText("fx text");
    tx.name = "text";
    var tp = tx.property("ADBE Effect Parade").addProperty("ADBE Point3D Control");
    tp.property(1).setValue([60, 70, 80]);
    var pre = proj.items.addComp("Inner", 200, 100, 1, 4, 30);
    var pl = comp.layers.add(pre);
    var pp = pl.property("ADBE Effect Parade").addProperty("ADBE Point Control");
    pp.property(1).setValue([20, 30]);
    // Compositing options changed.
    var co = pl.property("ADBE Effect Parade").addProperty("ADBE Invert");
    co.property("ADBE Effect Built In Params").property("ADBE Effect Mask Opacity").setValue(40);
    proj.save(new File(dir + "t4.aep"));
    BAE_EXPORT_OPTIONS = {outputPath: dir + "t4.bae-interchange.json", pretty: true};
    $.evalFile(repo.fsName + "/bridges/ae/bae-export.jsx");
    return dir + " done";
})();

// Run with `tools/ae/aectl run crates/bae-interop-ae/tests/aep/build_t5.jsx`
// (AE 26). It saves the project as .aep and exports it with
// bridges/ae/bae-export.jsx, the ground truth for tests/aep.rs.
// Test project T5 for the .aep reader: masks (paths with tangents, open and
// closed, every mode, inverted, feather, opacity, expansion, keys, colors).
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
    var comp = proj.items.addComp("Masks", 640, 360, 1, 4, 30);
    var layer = comp.layers.addSolid([0.3, 0.6, 0.9], "masked", 400, 300, 1, 4);
    var masks = layer.property("ADBE Mask Parade");
    var shape = function (verts, ins, outs, closed) {
        var s = new Shape();
        s.vertices = verts;
        s.inTangents = ins;
        s.outTangents = outs;
        s.closed = closed;
        return s;
    };
    var modes = ["ADD", "SUBTRACT", "INTERSECT", "LIGHTEN", "DARKEN", "DIFFERENCE", "NONE"];
    for (var i = 0; i < modes.length; i++) {
        var m = masks.addProperty("ADBE Mask Atom");
        m.name = "m_" + modes[i];
        m.maskMode = MaskMode[modes[i]];
        var x = 10 + i * 50;
        m.property("ADBE Mask Shape").setValue(shape(
            [[x, 10], [x + 40, 10], [x + 40, 60], [x, 60]],
            [[0, 0], [0, 0], [0, 0], [0, 0]],
            [[0, 0], [0, 0], [0, 0], [0, 0]], true));
    }
    // A curved closed path, inverted, with feather, opacity, expansion.
    var c = masks.addProperty("ADBE Mask Atom");
    c.name = "curved";
    c.inverted = true;
    c.property("ADBE Mask Shape").setValue(shape(
        [[200, 100], [300, 150], [200, 250]],
        [[-30, 0], [0, -40], [25, 10]],
        [[30, 0], [0, 40], [-25, -10]], true));
    c.property("ADBE Mask Feather").setValue([12, 6]);
    c.property("ADBE Mask Opacity").setValue(70);
    c.property("ADBE Mask Offset").setValue(-5);
    c.color = [1, 0.5, 0];
    c.locked = true;
    // An open path.
    var o = masks.addProperty("ADBE Mask Atom");
    o.name = "open";
    o.maskMode = MaskMode.NONE;
    o.property("ADBE Mask Shape").setValue(shape(
        [[20, 200], [120, 280]], [[0, 0], [-20, 0]], [[20, 0], [0, 0]], false));
    // Keyed path and feather.
    var k = masks.addProperty("ADBE Mask Atom");
    k.name = "keyed";
    var kp = k.property("ADBE Mask Shape");
    kp.setValueAtTime(0, shape([[0, 0], [100, 0], [100, 100], [0, 100]],
        [[0, 0], [0, 0], [0, 0], [0, 0]], [[0, 0], [0, 0], [0, 0], [0, 0]], true));
    kp.setValueAtTime(2, shape([[50, 50], [150, 50], [150, 150], [50, 150]],
        [[0, 0], [0, 0], [0, 0], [0, 0]], [[0, 0], [0, 0], [0, 0], [0, 0]], true));
    kp.setValueAtTime(3, shape([[60, 40], [160, 40], [160, 140], [60, 140]],
        [[0, 0], [0, 0], [0, 0], [0, 0]], [[0, 0], [0, 0], [0, 0], [0, 0]], true));
    kp.setTemporalEaseAtKey(2, [new KeyframeEase(0, 60)], [new KeyframeEase(0, 30)]);
    kp.setTemporalEaseAtKey(3, [new KeyframeEase(0, 80)], [new KeyframeEase(0, 10)]);
    kp.setInterpolationTypeAtKey(1, KeyframeInterpolationType.HOLD, KeyframeInterpolationType.HOLD);
    k.property("ADBE Mask Feather").setValueAtTime(0, [0, 0]);
    k.property("ADBE Mask Feather").setValueAtTime(1, [20, 20]);
    k.property("ADBE Mask Opacity").expression = "50 + 50 * Math.sin(time)";
    // Mask settings: RotoBezier, motion blur, feather falloff.
    var settings = [["roto", true, "SAME_AS_LAYER", "FFO_SMOOTH"],
        ["blur_on", false, "ON", "FFO_SMOOTH"],
        ["blur_off", false, "OFF", "FFO_LINEAR"]];
    for (var j = 0; j < settings.length; j++) {
        var sm = masks.addProperty("ADBE Mask Atom");
        sm.name = settings[j][0];
        sm.property("ADBE Mask Shape").setValue(shape([[10, 100], [60, 100], [35, 150]],
            [[0, 0], [0, 0], [0, 0]], [[0, 0], [0, 0], [0, 0]], true));
        sm.rotoBezier = settings[j][1];
        sm.maskMotionBlur = MaskMotionBlur[settings[j][2]];
        sm.maskFeatherFalloff = MaskFeatherFalloff[settings[j][3]];
    }
    // A mask on a shape layer (no source: the comp's size).
    var sh = comp.layers.addShape();
    sh.name = "shape";
    var sm2 = sh.property("ADBE Mask Parade").addProperty("ADBE Mask Atom");
    sm2.property("ADBE Mask Shape").setValue(shape([[100, 50], [500, 50], [300, 300]],
        [[0, 0], [0, 0], [0, 0]], [[0, 0], [0, 0], [0, 0]], true));
    proj.save(new File(dir + "t5.aep"));
    BAE_EXPORT_OPTIONS = {outputPath: dir + "t5.bae-interchange.json", pretty: true};
    $.evalFile(repo.fsName + "/bridges/ae/bae-export.jsx");
    return dir + " done";
})();

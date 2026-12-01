// Run with `tools/ae/aectl run crates/bae-interop-ae/tests/aep/build_t2.jsx`
// (AE 26). It saves the project as .aep and exports it with
// bridges/ae/bae-export.jsx, the ground truth for tests/aep.rs.
// Test project T2 for the .aep reader: every blend mode and matte, keyed
// layers with start offsets and stretch, 3D orientation keys, switches,
// several frame rates.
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
    var modes = [];
    for (var k in BlendingMode) {
        if (BlendingMode.hasOwnProperty(k) && typeof BlendingMode[k] === "number") modes.push(k);
    }
    var blend = proj.items.addComp("Blend", 320, 240, 1, 2, 30);
    for (var i = 0; i < modes.length; i++) {
        var l = blend.layers.addSolid([0.5, 0.5, 0.5], "m_" + modes[i], 32, 32, 1, 2);
        try { l.blendingMode = BlendingMode[modes[i]]; } catch (e) { l.name = "fail_" + modes[i]; }
    }
    var mattes = proj.items.addComp("Mattes", 320, 240, 1, 2, 24);
    var types = ["ALPHA", "ALPHA_INVERTED", "LUMA", "LUMA_INVERTED", "NO_TRACK_MATTE"];
    for (var j = 0; j < types.length; j++) {
        mattes.layers.addSolid([1, 1, 1], "src_" + j, 32, 32, 1, 2);
        var m = mattes.layers.addSolid([1, 0, 0], "t_" + types[j], 32, 32, 1, 2);
        m.trackMatteType = TrackMatteType[types[j]];
    }
    // Key times with start offsets, stretch, reverse.
    var keys = proj.items.addComp("Keys", 640, 360, 1, 10, 23.976);
    var a = keys.layers.addSolid([0, 0, 1], "offset", 50, 50, 1, 10);
    a.startTime = 2;
    a.rotation.setValueAtTime(3, 45);
    a.rotation.setValueAtTime(5, 90);
    var bb = keys.layers.addSolid([0, 1, 1], "stretched", 50, 50, 1, 10);
    bb.startTime = 1;
    bb.stretch = 50;
    bb.opacity.setValueAtTime(2, 10);
    bb.opacity.setValueAtTime(3, 90);
    var c = keys.layers.addSolid([1, 0, 1], "reversed", 50, 50, 1, 10);
    c.stretch = -100;
    c.startTime = 6;
    c.scale.setValueAtTime(1, [50, 50]);
    c.scale.setValueAtTime(4, [200, 100]);
    var d3 = keys.layers.addSolid([1, 1, 0], "threeD", 50, 50, 1, 10);
    d3.threeDLayer = true;
    d3.orientation.setValueAtTime(0, [0, 0, 0]);
    d3.orientation.setValueAtTime(2, [90, 45, 10]);
    d3.property("ADBE Transform Group").property("ADBE Rotate X").setValueAtTime(1, 30);
    d3.anchorPoint.setValue([10, 20, 30]);
    // Switches.
    var sw = proj.items.addComp("Switches", 640, 360, 1, 5, 59.94);
    var g = sw.layers.addSolid([0.2, 0.2, 0.2], "guide", 64, 64, 1, 5); g.guideLayer = true;
    var lk = sw.layers.addSolid([0.2, 0.2, 0.2], "locked", 64, 64, 1, 5); lk.locked = true;
    var so = sw.layers.addSolid([0.2, 0.2, 0.2], "solo", 64, 64, 1, 5); so.solo = true;
    var ad = sw.layers.addSolid([0.2, 0.2, 0.2], "adjust", 64, 64, 1, 5); ad.adjustmentLayer = true;
    var dr = sw.layers.addSolid([0.2, 0.2, 0.2], "draft", 64, 64, 1, 5); dr.quality = LayerQuality.DRAFT;
    var wf = sw.layers.addSolid([0.2, 0.2, 0.2], "wire", 64, 64, 1, 5); wf.quality = LayerQuality.WIREFRAME;
    var off = sw.layers.addSolid([0.2, 0.2, 0.2], "hidden", 64, 64, 1, 5); off.enabled = false;
    var mb = sw.layers.addSolid([0.2, 0.2, 0.2], "mblur", 64, 64, 1, 5); mb.motionBlur = true;
    var lb = sw.layers.addSolid([0.2, 0.2, 0.2], "label7", 64, 64, 1, 5); lb.label = 7;
    var r24 = proj.items.addComp("Rate24", 100, 100, 1, 3, 24);
    r24.layers.addNull(3);
    var r30 = proj.items.addComp("Rate30", 100, 100, 1, 3, 30);
    r30.layers.addNull(3);
    proj.save(new File(dir + "t2.aep"));
    BAE_EXPORT_OPTIONS = {outputPath: dir + "t2.bae-interchange.json", pretty: true};
    $.evalFile(repo.fsName + "/bridges/ae/bae-export.jsx");
    return dir + " done " + modes.length;
})();

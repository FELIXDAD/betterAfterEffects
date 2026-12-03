// Run with `tools/ae/aectl run crates/bae-interop-ae/tests/aep/build_t3.jsx`
// (AE 26). It saves the project as .aep and exports it with
// bridges/ae/bae-export.jsx, the ground truth for tests/aep.rs.
// Test project T3: anchor points of sourced layers, light types, a video
// footage item, an expression.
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
    var comp = proj.items.addComp("Anchors", 800, 600, 1, 4, 30);
    var wide = comp.layers.addSolid([1, 0, 0], "wide", 200, 50, 1, 4);
    wide.threeDLayer = true;
    wide.anchorPoint.setValue([40, 10, 30]);
    var keyed = comp.layers.addSolid([0, 1, 0], "keyed", 100, 300, 1, 4);
    keyed.anchorPoint.setValueAtTime(0, [10, 20]);
    keyed.anchorPoint.setValueAtTime(2, [90, 280]);
    var flat = comp.layers.addSolid([0, 0, 1], "flat", 120, 80, 1, 4);
    flat.anchorPoint.setValue([30, 70]);
    flat.position.expression = "wiggle(2, 30)";
    flat.rotation.expression = "time * 90";
    var lights = proj.items.addComp("Lights", 800, 600, 1, 4, 30);
    var kinds = ["PARALLEL", "SPOT", "POINT", "AMBIENT"];
    for (var i = 0; i < kinds.length; i++) {
        var l = lights.layers.addLight("L_" + kinds[i], [400, 300]);
        l.lightType = LightType[kinds[i]];
    }
    var clip = proj.importFile(new ImportOptions(new File(repo.fsName + "/crates/bae-media/tests/fixtures/h264-192x128.mp4")));
    var vid = proj.items.addComp("Video", 192, 128, 1, 4, 30);
    vid.layers.add(clip);
    proj.save(new File(dir + "t3.aep"));
    BAE_EXPORT_OPTIONS = {outputPath: dir + "t3.bae-interchange.json", pretty: true};
    $.evalFile(repo.fsName + "/bridges/ae/bae-export.jsx");
    return dir + " done";
})();

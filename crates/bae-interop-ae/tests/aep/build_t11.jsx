// Run with `tools/ae/aectl run crates/bae-interop-ae/tests/aep/build_t11.jsx`
// (AE 26). It saves the project as .aep and exports it with
// bridges/ae/bae-export.jsx, the ground truth for tests/aep.rs.
// Test project T11 for the .aep reader: Curves and Levels. Scripts cannot
// set curves, so they come from AE's own presets.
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
    var presets = Folder.appPackage.parent.fsName + "/Presets/Image - Creative/";
    var comp = proj.items.addComp("Curves", 256, 16, 1, 1, 30);
    var names = ["Contrast - luminance", "Grayscale 4"];
    for (var i = 0; i < names.length; i++) {
        var l = comp.layers.addSolid([0.5, 0.5, 0.5], names[i], 256, 16, 1, 1);
        l.applyPreset(new File(presets + names[i] + ".ffx"));
    }
    // Levels: every channel's controls.
    var lv = comp.layers.addSolid([0.5, 0.5, 0.5], "levels", 256, 16, 1, 1);
    var levels = lv.property("ADBE Effect Parade").addProperty("ADBE Easy Levels2");
    var set = [];
    for (var j = 1; j <= levels.numProperties; j++) {
        var p = levels.property(j);
        try {
            if (p.propertyValueType === PropertyValueType.OneD && !p.isSeparationLeader) {
                p.setValue(p.value + (j % 5) * 0.03);
                set.push(p.matchName);
            }
        } catch (e) {}
    }
    var pro = lv.property("ADBE Effect Parade").addProperty("ADBE Pro Levels2");
    pro.property(4).setValue(0.1);
    proj.save(new File(dir + "t11.aep"));
    BAE_EXPORT_OPTIONS = {outputPath: dir + "t11.bae-interchange.json", pretty: true};
    $.evalFile(repo.fsName + "/bridges/ae/bae-export.jsx");
    return dir + " done; set " + set.length;
})();

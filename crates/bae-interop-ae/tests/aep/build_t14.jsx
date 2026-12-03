// Run with `tools/ae/aectl run crates/bae-interop-ae/tests/aep/build_t14.jsx`
// (AE 26). It saves the project as .aep (no export: the comps' renderers are
// the ground truth).
// Test project T14 for the .aep reader: one comp per 3D renderer. Their match
// names are counter-intuitive: Classic 3D is "ADBE Advanced 3d", Advanced 3D
// is "ADBE Calder", Cinema 4D is "ADBE Ernst".
(function () {
    // Output goes to the system temp folder; gzip -9 t14.aep from there into
    // this folder.
    var out = new Folder(Folder.temp.fsName + "/bae-aep-fixtures");
    out.create();
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    var renderers = [["Classic", "ADBE Advanced 3d"], ["Advanced", "ADBE Calder"], ["Cinema", "ADBE Ernst"]];
    for (var i = 0; i < renderers.length; i++) {
        var comp = app.project.items.addComp(renderers[i][0], 320, 180, 1, 1, 30);
        comp.renderer = renderers[i][1];
    }
    app.project.save(new File(out.fsName + "/t14.aep"));
    return "saved";
})();

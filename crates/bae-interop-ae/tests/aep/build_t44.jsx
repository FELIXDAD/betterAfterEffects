// Run with `tools/ae/aectl run crates/bae-interop-ae/tests/aep/build_t44.jsx`
// (AE 26), then gzip -9 -n <Folder.temp>/bae-aep-fixtures/t44.aep into this
// folder.
// Test project: comp "Blending" with a text layer for each item of More
// Options > Inter-Character Blending, named by its value.
(function () {
    var out = new Folder(Folder.temp.fsName + "/bae-aep-fixtures");
    out.create();
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    var comp = app.project.items.addComp("Blending", 640, 360, 1, 4, 25);
    var separators = { 3: 1, 8: 1, 14: 1, 22: 1, 25: 1 };
    for (var i = 1; i <= 29; i++) {
        if (separators[i])
            continue;
        var layer = comp.layers.addText("OO");
        layer.name = String(i);
        layer.property("ADBE Text Properties").property("ADBE Text More Options").property("ADBE Text Character Blend Mode").setValue(i);
    }
    app.project.save(new File(out.fsName + "/t44.aep"));
    return comp.numLayers;
})();

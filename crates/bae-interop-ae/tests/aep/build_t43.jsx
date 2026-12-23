// Run with `tools/ae/aectl run crates/bae-interop-ae/tests/aep/build_t43.jsx`
// (AE 26), then gzip -9 -n <Folder.temp>/bae-aep-fixtures/t43.aep into this
// folder.
// Test project: comp "Alignment" with text layers "1" to "4", each with
// Character Value 87 and that item of the Character Alignment menu.
(function () {
    var out = new Folder(Folder.temp.fsName + "/bae-aep-fixtures");
    out.create();
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    var comp = app.project.items.addComp("Alignment", 640, 360, 1, 4, 25);
    for (var i = 1; i <= 4; i++) {
        var layer = comp.layers.addText("iiii");
        layer.name = String(i);
        var list = layer.property("ADBE Text Properties").property("ADBE Text Animators").addProperty("ADBE Text Animator").property("ADBE Text Animator Properties");
        list.addProperty("ADBE Text Character Replace").setValue(87);
        list.addProperty("ADBE Text Character Change Type").setValue(i);
    }
    app.project.save(new File(out.fsName + "/t43.aep"));
    return comp.numLayers;
})();

// Run with `tools/ae/aectl run crates/bae-interop-ae/tests/aep/build_t42.jsx`
// (AE 26), then gzip -9 -n <Folder.temp>/bae-aep-fixtures/t42.aep into this
// folder.
// Test project: comp "Off" with text whose fill is off ("fill") and text
// whose green stroke is off ("stroke"), each with an animator that brings it
// out: Fill Opacity 100; Stroke Opacity 100 and Stroke Width 6.
(function () {
    var out = new Folder(Folder.temp.fsName + "/bae-aep-fixtures");
    out.create();
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    var comp = app.project.items.addComp("Off", 640, 360, 1, 4, 25);
    function text(name, off, properties) {
        var layer = comp.layers.addText("Off"), props = layer.property("ADBE Text Properties");
        var source = props.property("ADBE Text Document"), doc = source.value;
        layer.name = name;
        doc.resetCharStyle();
        doc.font = "ArialMT";
        doc.fontSize = 90;
        doc.applyFill = true;
        doc.fillColor = [0.2, 0.6, 1];
        doc.applyStroke = true;
        doc.strokeColor = [0, 1, 0];
        doc.strokeWidth = 4;
        source.setValue(doc);
        doc = source.value;
        doc[off] = false;
        source.setValue(doc);
        var list = props.property("ADBE Text Animators").addProperty("ADBE Text Animator").property("ADBE Text Animator Properties");
        for (var name in properties)
            list.addProperty(name).setValue(properties[name]);
    }
    text("fill", "applyFill", { "ADBE Text Fill Opacity": 100 });
    text("stroke", "applyStroke", { "ADBE Text Stroke Opacity": 100, "ADBE Text Stroke Width": 6 });
    app.project.save(new File(out.fsName + "/t42.aep"));
    return comp.numLayers;
})();

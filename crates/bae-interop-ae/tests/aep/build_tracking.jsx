// Run with `tools/ae/aectl run crates/bae-interop-ae/tests/aep/build_tracking.jsx`
// (AE 26), then gzip -9 -n <Folder.temp>/bae-aep-fixtures/tracking.aep into
// this folder. The script's value is each layer's left and right edge at 0 s,
// 0.5 s and 1 s as AE draws it from the saved project (the test's expected
// values).
// Test project: a Tracking Type for each layer and one with keyframes, on
// centred text, and a Range Selector counting by index with a keyframed Offset.
(function () {
    var out = new Folder(Folder.temp.fsName + "/bae-aep-fixtures");
    out.create();
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    var comp = app.project.items.addComp("Tracking", 1000, 500, 1, 4, 25);
    function text(name) {
        var layer = comp.layers.addText("HHHH"), p = layer.property("ADBE Text Properties").property("ADBE Text Document"), d = p.value;
        layer.name = name;
        d.resetCharStyle();
        d.font = "ArialMT";
        d.fontSize = 100;
        d.applyFill = true;
        d.applyStroke = false;
        d.justification = ParagraphJustification.CENTER_JUSTIFY;
        p.setValue(d);
        layer.property("ADBE Text Properties").property("ADBE Text Animators").addProperty("ADBE Text Animator");
        return layer;
    }
    function animator(layer) {
        return layer.property("ADBE Text Properties").property("ADBE Text Animators").property(1);
    }
    function value(layer, name, v) {
        var g = animator(layer).property("ADBE Text Animator Properties");
        g.addProperty(name);
        g = animator(layer).property("ADBE Text Animator Properties").property(name);
        if (v !== undefined) g.setValue(v);
        return g;
    }
    function range(layer, from, to) {
        var s = animator(layer).property("ADBE Text Selectors").addProperty("ADBE Text Selector");
        s.property("ADBE Text Range Advanced").property("ADBE Text Range Units").setValue(2);
        s.property("ADBE Text Index Start").setValue(from);
        s.property("ADBE Text Index End").setValue(to);
        return s.property("ADBE Text Index Offset");
    }
    var type, names = ["both", "before", "after"], layer, p;
    for (type = 1; type <= 3; type += 1) {
        layer = text(names[type - 1]);
        value(layer, "ADBE Text Track Type", type);
        value(layer, "ADBE Text Tracking Amount", 100);
        range(layer, 0, 1);
    }
    layer = text("keys");
    p = value(layer, "ADBE Text Track Type");
    p.setValueAtTime(0, 2);
    p.setValueAtTime(1, 3);
    value(layer, "ADBE Text Tracking Amount", 100);
    range(layer, 0, 1);
    layer = text("offset");
    value(layer, "ADBE Text Tracking Amount", 100);
    p = range(layer, 0, 1);
    p.setValueAtTime(0, 0);
    p.setValueAtTime(1, 4);
    var file = new File(out.fsName + "/tracking.aep"), rows = [], i, t, r;
    app.project.save(file);
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.open(file);
    for (i = 1; i <= app.project.numItems; i += 1) if (app.project.item(i).name === "Tracking") comp = app.project.item(i);
    for (i = comp.numLayers; i >= 1; i -= 1) {
        layer = comp.layer(i);
        p = layer.name + ":";
        for (t = 0; t <= 1; t += 0.5) {
            r = layer.sourceRectAtTime(t, false);
            p += " " + r.left.toFixed(2) + ".." + (r.left + r.width).toFixed(2);
        }
        rows.push(p);
    }
    return rows.join("\n");
}());

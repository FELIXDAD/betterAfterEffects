// Builds t40.aep (AE 26.2.1, macOS): a stroke's Taper and Wave, a gradient's
// Scale, Rotation and Composite. Run through tools/ae (`aectl run`). Comp
// "main", 300x200, 2 s, 25 fps; each layer a line with one paint "Paint":
//   "percent": Stroke; Start Length 60 → 100, End Length 30, widths 10 and
//     20, eases 50 and -40; Wave Amount an expression (time * 50), Wavelength
//     40, Phase 90.
//   "pixels": Gradient Stroke; Length Units Pixels, 80 and 50; Wave Units
//     Cycles, 3; Amount 60; Scale [50, 200], Rotation 0 → 90; above.
//   "fill": Gradient Fill; Scale an expression [100, 100 + time * 50],
//     Rotation 30; above.
//   "plain": Stroke with none of it; it turns by an expression reading
//     "percent"'s taper and wave.
// Returns the values at 0 s and 0.48 s.
(function () {
    var out = new Folder(Folder.temp.fsName + "/bae-t40");
    if (!out.exists) out.create();
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    var comp = app.project.items.addComp("main", 300, 200, 1, 2, 25);
    var notes = [];
    function mn(name) {
        return "ADBE Vector " + name;
    }
    function layer(name, kind) {
        var l = comp.layers.addShape();
        l.name = name;
        var root = l.property("ADBE Root Vectors Group");
        var line = new Shape();
        line.vertices = [[-130, 0], [130, 0], [0, 60]];
        line.closed = false;
        root.addProperty("ADBE Vector Shape - Group").property("ADBE Vector Shape").setValue(line);
        var p = root.addProperty("ADBE Vector Graphic - " + kind);
        p.name = "Paint";
        return p;
    }
    function note(name, group, names) {
        var line = [];
        for (var i = 0; i < names.length; i++) {
            var p = group.property(mn(names[i]));
            line.push(names[i] + " " + String(p.valueAtTime(0, false)) + " > " + String(p.valueAtTime(0.48, false)));
        }
        notes.push(name + ": " + line.join(", "));
    }
    var s = layer("percent", "Stroke");
    s.property(mn("Stroke Width")).setValue(20);
    var t = s.property(mn("Stroke Taper"));
    t.property(mn("Taper Start Length")).setValueAtTime(0, 60);
    t.property(mn("Taper Start Length")).setValueAtTime(1, 100);
    t.property(mn("Taper End Length")).setValue(30);
    t.property(mn("Taper Start Width")).setValue(10);
    t.property(mn("Taper End Width")).setValue(20);
    t.property(mn("Taper Start Ease")).setValue(50);
    t.property(mn("Taper End Ease")).setValue(-40);
    var w = s.property(mn("Stroke Wave"));
    w.property(mn("Taper Wave Amount")).expression = "time * 50";
    w.property(mn("Taper Wavelength")).setValue(40);
    w.property(mn("Taper Wave Phase")).setValue(90);
    note("percent taper", t, ["Taper Start Length", "Taper End Length", "Taper Start Width", "Taper End Width", "Taper Start Ease", "Taper End Ease"]);
    note("percent wave", w, ["Taper Wave Amount", "Taper Wavelength", "Taper Wave Phase"]);

    s = layer("pixels", "G-Stroke");
    s.property(mn("Composite Order")).setValue(2);
    s.property(mn("Grad Scale")).setValue([50, 200]);
    s.property(mn("Grad Rotation")).setValueAtTime(0, 0);
    s.property(mn("Grad Rotation")).setValueAtTime(1, 90);
    t = s.property(mn("Stroke Taper"));
    t.property(mn("Taper Length Units")).setValue(2);
    t.property(mn("Taper StartWidthPx")).setValue(80);
    t.property(mn("Taper EndWidthPx")).setValue(50);
    w = s.property(mn("Stroke Wave"));
    w.property(mn("Taper Wave Amount")).setValue(60);
    w.property(mn("Taper Wave Units")).setValue(2);
    w.property(mn("Taper Wave Cycles")).setValue(3);
    note("pixels taper", t, ["Taper Length Units", "Taper StartWidthPx", "Taper EndWidthPx"]);
    note("pixels wave", w, ["Taper Wave Amount", "Taper Wave Units", "Taper Wave Cycles"]);
    note("pixels gradient", s, ["Composite Order", "Grad Scale", "Grad Rotation"]);

    var f = layer("fill", "G-Fill");
    f.property(mn("Composite Order")).setValue(2);
    f.property(mn("Grad Scale")).expression = "[100, 100 + time * 50]";
    f.property(mn("Grad Rotation")).setValue(30);
    note("fill", f, ["Composite Order", "Grad Scale", "Grad Rotation"]);

    layer("plain", "Stroke");
    var turned = comp.layer("plain").property("ADBE Transform Group").property("ADBE Rotate Z");
    turned.expression =
        'var s = thisComp.layer("percent").content("Paint"); s.taper.startLength + s.wave.wavelength * 100 + s("ADBE Vector Stroke Taper")("ADBE Vector Taper End Width") * 10000 + thisComp.layer("fill").content("Paint").rotation * 1000000';
    notes.push("turned " + String(turned.valueAtTime(0, false)) + " > " + String(turned.valueAtTime(0.48, false)) + " " + turned.expressionError);
    app.project.save(new File(out.fsName + "/t40.aep"));
    return out.fsName + "\n" + notes.join("\n");
})();

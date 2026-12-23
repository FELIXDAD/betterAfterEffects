// Run with `tools/ae/aectl run crates/bae-interop-ae/tests/aep/build_t34.jsx`
// (AE 26), then gzip -9 -n <Folder.temp>/bae-aep-fixtures/t34.aep into this
// folder. The script's value is every key's comp time as AE reads it (the
// test's expected values).
// Test project T34: layers stretched after they were animated. AE then keeps
// the properties' keys in a time base of their own (`tdb4`), not the comp's.
//   "150", "80", "-150": Position, Opacity, a mask's path, Source Text and
//   markers with keys at 0.4 s and 2 s, then the stretch factor.
//   "Retimed": keys at 25 fps, then the comp's frame rate set to 30.
(function () {
    var out = new Folder(Folder.temp.fsName + "/bae-aep-fixtures");
    out.create();
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    function square(size) {
        var s = new Shape();
        s.vertices = [[0, 0], [size, 0], [size, size], [0, size]];
        s.closed = true;
        return s;
    }
    function animate(p, a, b) {
        p.setValueAtTime(0.4, a);
        p.setValueAtTime(2, b);
    }
    function build(name) {
        var comp = app.project.items.addComp(name, 480, 270, 1, 10, 25);
        var solid = comp.layers.addSolid([1, 0, 0], "solid", 60, 40, 1);
        var t = solid.property("ADBE Transform Group");
        animate(t.property("ADBE Position"), [50, 50], [400, 200]);
        animate(t.property("ADBE Opacity"), 10, 90);
        var mask = solid.property("ADBE Mask Parade").addProperty("ADBE Mask Atom");
        animate(mask.property("ADBE Mask Shape"), square(20), square(40));
        animate(solid.property("ADBE Marker"), new MarkerValue("a"), new MarkerValue("b"));
        var text = comp.layers.addText("one");
        text.name = "text";
        animate(text.property("ADBE Text Properties").property("ADBE Text Document"), new TextDocument("one"), new TextDocument("two"));
        return comp;
    }
    var comps = [], factors = [150, 80, -150];
    for (var i = 0; i < factors.length; i++) {
        var comp = build(String(factors[i]));
        for (var l = 1; l <= comp.numLayers; l++) { comp.layer(l).stretch = factors[i]; }
        comps.push(comp);
    }
    var retimed = build("Retimed");
    retimed.frameRate = 30;
    comps.push(retimed);
    app.project.save(new File(out.fsName + "/t34.aep"));
    var rows = [];
    function row(comp, what, p) { rows.push(comp.name + " " + what + ": " + p.keyTime(1) + ", " + p.keyTime(2)); }
    for (i = 0; i < comps.length; i++) {
        var solid = comps[i].layer("solid"), t = solid.property("ADBE Transform Group");
        row(comps[i], "position", t.property("ADBE Position"));
        row(comps[i], "opacity", t.property("ADBE Opacity"));
        row(comps[i], "mask", solid.property("ADBE Mask Parade").property(1).property("ADBE Mask Shape"));
        row(comps[i], "markers", solid.property("ADBE Marker"));
        row(comps[i], "text", comps[i].layer("text").property("ADBE Text Properties").property("ADBE Text Document"));
        rows.push(comps[i].name + " start " + solid.startTime + " in " + solid.inPoint + " out " + solid.outPoint);
    }
    return out.fsName + "\n" + rows.join("\n");
}());

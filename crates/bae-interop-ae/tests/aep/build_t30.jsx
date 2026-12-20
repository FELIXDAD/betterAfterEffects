// Run with `tools/ae/aectl run crates/bae-interop-ae/tests/aep/build_t30.jsx`
// (AE 26), then gzip -9 -n <Folder.temp>/bae-aep-fixtures/t30.aep into
// this folder.
// Test project T30 for effect masks (an effect's Compositing Options >
// Masks): a mask an effect is limited to, and what AE draws with it.
//   "Limited": a red 200x100 solid; mask "Limit" (left half, Add) and mask
//   "Cut" (a 20x20 square, Subtract); a Fill effect (blue) limited to
//   "Limit". AE fills only inside "Limit" and does not mask the layer with
//   it; "Cut" still masks the layer.
//   "Feathered": the same with "Limit" feathered 40 px.
//   "Disabled": a red solid with mask "Limit" (feathered) referenced by a
//   switched-off Exposure effect: AE draws the whole solid.
// Each comp's frame 0 is written next to the project as <comp>.png.
(function () {
    var out = new Folder(Folder.temp.fsName + "/bae-aep-fixtures");
    out.create();
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    function shape(verts) {
        var s = new Shape();
        s.vertices = verts;
        s.closed = true;
        return s;
    }
    function mask(layer, name, verts, mode, feather) {
        var m = layer.property("ADBE Mask Parade").addProperty("ADBE Mask Atom");
        m.name = name;
        m.maskMode = mode;
        m.property("ADBE Mask Shape").setValue(shape(verts));
        m.property("ADBE Mask Feather").setValue([feather, feather]);
        return m;
    }
    function limit(effect, maskIndex) {
        var parade = effect.property("ADBE Effect Built In Params").property("ADBE Effect Mask Parade");
        var ref = parade.addProperty("ADBE Effect Mask");
        ref.property("ADBE Effect Path Stream Ref").setValue(maskIndex);
    }
    function save(comp) {
        var file = new File(out.fsName + "/" + comp.name + ".png");
        if (file.exists) { file.remove(); }
        comp.saveFrameToPng(0, file);
        for (var w = 0; w < 500 && !(new File(file.fsName).exists); w++) { $.sleep(20); }
        $.sleep(300);
    }
    var left = [[0, 0], [100, 0], [100, 100], [0, 100]];
    var square = [[140, 40], [160, 40], [160, 60], [140, 60]];
    var notes = [];
    for (var i = 0; i < 2; i++) {
        var comp = app.project.items.addComp(i === 0 ? "Limited" : "Feathered", 200, 100, 1, 1, 24);
        var solid = comp.layers.addSolid([1, 0, 0], "Red", 200, 100, 1);
        mask(solid, "Limit", left, MaskMode.ADD, i === 0 ? 0 : 40);
        mask(solid, "Cut", square, MaskMode.SUBTRACT, 0);
        var fill = solid.property("ADBE Effect Parade").addProperty("ADBE Fill");
        fill.property("ADBE Fill-0002").setValue([0, 0, 1, 1]);
        limit(fill, 1);
        save(comp);
        notes.push(comp.name);
    }
    var off = app.project.items.addComp("Disabled", 200, 100, 1, 1, 24);
    var red = off.layers.addSolid([1, 0, 0], "Red", 200, 100, 1);
    mask(red, "Limit", left, MaskMode.ADD, 40);
    var exposure = red.property("ADBE Effect Parade").addProperty("ADBE Exposure2");
    limit(exposure, 1);
    exposure.enabled = false;
    save(off);
    notes.push(off.name);
    app.project.save(new File(out.fsName + "/t30.aep"));
    return notes.join(", ");
})();

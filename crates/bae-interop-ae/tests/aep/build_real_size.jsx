// Run with `tools/ae/aectl run crates/bae-interop-ae/tests/aep/build_real_size.jsx`
// (AE 26), then gzip -9 -n <Folder.temp>/bae-aep-fixtures/real_size.aep
// into this folder. The script's value is what AE reads once sized.png, 300 by
// 200 when the project was saved, is 900 by 400 (the test's expected values).
// Test project: a layer of the picture with an anchor point off its centre, a
// mask, an effect point with and without keyframes, and a 3D one.
(function () {
    var out = new Folder(Folder.temp.fsName + "/bae-aep-fixtures");
    out.create();
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    var file = new File(out.fsName + "/real_size.aep");
    function picture(png, w, h) {
        if (png.exists) png.remove();
        var c = app.project.items.addComp("picture", w, h, 1, 1, 25), i, size = -1;
        c.layers.addSolid([1, 0, 0], "red", w, h, 1);
        c.saveFrameToPng(0, png);
        for (i = 0; i < 500; i += 1) {
            $.sleep(10);
            if (png.exists && png.length > 0 && png.length === size) break;
            size = png.exists ? png.length : -1;
        }
        c.remove();
    }
    var png = new File(out.fsName + "/sized.png");
    picture(png, 300, 200);
    var item = app.project.importFile(new ImportOptions(png));
    var comp = app.project.items.addComp("Sizes", 1000, 600, 1, 4, 25), layer = comp.layers.add(item);
    layer.name = "flat";
    layer.property("ADBE Transform Group").property("ADBE Anchor Point").setValue([40, 30]);
    var mask = layer.property("ADBE Mask Parade").addProperty("ADBE Mask Atom"), path = new Shape();
    path.vertices = [[30, 20], [150, 20], [150, 100], [30, 100]];
    path.inTangents = [[0, 0], [-10, -5], [0, 0], [0, 0]];
    path.closed = true;
    mask.property("ADBE Mask Shape").setValue(path);
    mask.property("ADBE Mask Feather").setValue([12, 6]);
    function ramp() {
        return layer.property("ADBE Effect Parade").addProperty("ADBE Ramp").property("ADBE Ramp-0001");
    }
    ramp().setValue([60, 50]);
    var keyed = ramp();
    keyed.setValueAtTime(0, [60, 50]);
    keyed.setValueAtTime(1, [90, 100]);
    var deep = comp.layers.add(item);
    deep.name = "deep";
    deep.threeDLayer = true;
    deep.property("ADBE Transform Group").property("ADBE Anchor Point").setValue([40, 30, 20]);
    app.project.save(file);
    picture(png, 900, 400);
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.open(file);
    var i, rows = [];
    for (i = 1; i <= app.project.numItems; i += 1) if (app.project.item(i).name === "Sizes") comp = app.project.item(i);
    layer = comp.layer("flat");
    // AE does this by itself once its window is active (Preferences > Import >
    // Automatically Reload Footage, on by default for all but sequences).
    layer.source.mainSource.reload();
    var shape = layer.property("ADBE Mask Parade").property(1).property("ADBE Mask Shape").value, fx = layer.property("ADBE Effect Parade");
    rows.push("size " + layer.width + " x " + layer.height);
    rows.push("anchor " + layer.anchorPoint.value.join(", "));
    rows.push("mask " + shape.vertices.join(" / ") + "; tangent " + shape.inTangents[1].join(", ") + "; feather " + layer.property("ADBE Mask Parade").property(1).property("ADBE Mask Feather").value.join(", "));
    rows.push("ramp " + fx.property(1).property("ADBE Ramp-0001").value.join(", ") + "; keys " + fx.property(2).property("ADBE Ramp-0001").keyValue(1).join(", ") + " / " + fx.property(2).property("ADBE Ramp-0001").keyValue(2).join(", "));
    rows.push("3D anchor " + comp.layer("deep").anchorPoint.value.join(", "));
    return rows.join("\n");
}());

// Run with `tools/ae/aectl run crates/bae-interop-ae/tests/aep/build_point_speed.jsx`
// (AE 26), then gzip -9 -n <Folder.temp>/bae-aep-fixtures/point_speed.aep
// into this folder. The script's value is each property's value at 0.25 s and
// 0.6 s as AE reads it from the saved project (the test's expected values).
// Test project: anchor points and effect points with two eased keyframes, on
// sources and comps whose width is not their height (AE keeps the points as
// fractions of the size, and their speeds as fractions of the height).
(function () {
    var out = new Folder(Folder.temp.fsName + "/bae-aep-fixtures");
    out.create();
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    var items = app.project.items, comp = items.addComp("Points", 400, 200, 1, 4, 25);
    function key(p, a, b, speeds, tangent) {
        p.setValueAtTime(0, a);
        p.setValueAtTime(1, b);
        p.setTemporalEaseAtKey(1, [new KeyframeEase(speeds[0], 40)], [new KeyframeEase(speeds[0], 40)]);
        p.setTemporalEaseAtKey(2, [new KeyframeEase(speeds[1], 60)], [new KeyframeEase(speeds[1], 60)]);
        if (tangent) p.setSpatialTangentsAtKey(1, tangent, tangent);
    }
    function ramp(layer) {
        return layer.property("ADBE Effect Parade").addProperty("ADBE Ramp").property("ADBE Ramp-0001");
    }
    function anchor(layer) {
        return layer.property("ADBE Transform Group").property("ADBE Anchor Point");
    }
    var wide = comp.layers.addSolid([1, 1, 1], "wide", 400, 100, 1, 4);
    key(anchor(wide), [40, 30], [140, 90], [50, 20], [60, 0, 0]);
    key(ramp(wide), [40, 30], [240, 80], [100, 10]);
    var point = wide.property("ADBE Effect Parade").addProperty("ADBE Point3D Control").property(1);
    key(point, [10, 20, 30], [110, 60, 90], [40, 0]);
    var inner = items.addComp("tall", 100, 500, 1, 4, 25), tall = comp.layers.add(inner);
    tall.threeDLayer = true;
    key(anchor(tall), [10, 20, 0], [90, 420, 100], [200, 50]);
    var text = comp.layers.addText("Points");
    text.name = "text";
    key(ramp(text), [40, 30], [240, 130], [100, 10]);
    var file = new File(out.fsName + "/point_speed.aep"), rows = [], i, j;
    app.project.save(file);
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.open(file);
    for (i = 1; i <= app.project.numItems; i += 1) if (app.project.item(i).name === "Points") comp = app.project.item(i);
    function row(name, p) {
        rows.push(name + " " + p.keyOutTemporalEase(1)[0].speed + ": " + p.valueAtTime(0.25, true).join(", ") + " / " + p.valueAtTime(0.6, true).join(", "));
    }
    row("wide anchor", anchor(comp.layer("wide")));
    row("wide ramp", comp.layer("wide").property("ADBE Effect Parade").property(1).property("ADBE Ramp-0001"));
    row("wide 3D point", comp.layer("wide").property("ADBE Effect Parade").property(2).property(1));
    row("tall anchor", anchor(comp.layer("tall")));
    row("text ramp", comp.layer("text").property("ADBE Effect Parade").property(1).property("ADBE Ramp-0001"));
    return rows.join("\n");
}());

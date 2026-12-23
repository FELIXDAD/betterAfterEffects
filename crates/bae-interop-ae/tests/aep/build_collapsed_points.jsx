// Run with `tools/ae/aectl run crates/bae-interop-ae/tests/aep/build_collapsed_points.jsx`
// (AE 26), then gzip -9 -n <Folder.temp>/bae-aep-fixtures/collapsed_points.aep
// into this folder. The script's value is each point as AE reads it from the
// saved project (the test's expected values).
// Test project: a 500 by 300 pre-comp in a 1920 by 1080 comp, collapsed and
// not, with an effect point that has keyframes and one that has none.
(function () {
    var out = new Folder(Folder.temp.fsName + "/bae-aep-fixtures");
    out.create();
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    var items = app.project.items, inner = items.addComp("inner", 500, 300, 1, 4, 25), comp = items.addComp("outer", 1920, 1080, 1, 4, 25);
    function add(name, collapse) {
        var layer = comp.layers.add(inner), fx = layer.property("ADBE Effect Parade"), flare, ramp;
        layer.name = name;
        layer.collapseTransformation = collapse;
        flare = fx.addProperty("ADBE Lens Flare").property("ADBE Lens Flare-0001");
        flare.setValueAtTime(0, [300, 120]);
        flare.setValueAtTime(1, [1200, 700]);
        ramp = fx.addProperty("ADBE Ramp").property("ADBE Ramp-0001");
        ramp.setValue([1500, 90]);
    }
    add("collapsed", true);
    add("plain", false);
    var file = new File(out.fsName + "/collapsed_points.aep"), rows = [], i;
    app.project.save(file);
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.open(file);
    for (i = 1; i <= app.project.numItems; i += 1) if (app.project.item(i).name === "outer") comp = app.project.item(i);
    function row(name) {
        var fx = comp.layer(name).property("ADBE Effect Parade"), flare = fx.property(1).property("ADBE Lens Flare-0001");
        rows.push(name + " " + comp.layer(name).collapseTransformation + ": flare " + flare.keyValue(1).join(", ") + " / " + flare.keyValue(2).join(", ") + "; ramp " + fx.property(2).property("ADBE Ramp-0001").value.join(", ") + "; ramp end (default) " + fx.property(2).property("ADBE Ramp-0003").value.join(", "));
    }
    row("collapsed");
    row("plain");
    return rows.join("\n");
}());

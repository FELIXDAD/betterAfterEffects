// Run with `tools/ae/aectl run crates/bae-interop-ae/tests/aep/build_long_lists.jsx`
// (AE 26), then gzip -9 -n <Folder.temp>/bae-aep-fixtures/long_lists.aep into
// this folder. The script's value is the number of keyframes.
// Test project: properties of every kind with many keyframes, and paths with
// many vertices, still and with keyframes.
(function () {
    var out = new Folder(Folder.temp.fsName + "/bae-aep-fixtures"), count = 0, i;
    out.create();
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    var comp = app.project.items.addComp("Long lists", 400, 300, 1, 40, 25);
    var layer = comp.layers.addSolid([1, 1, 1], "Keys", 400, 300, 1), transform = layer.property("ADBE Transform Group");
    function keys(property, n, value) {
        var times = [], values = [], k;
        for (k = 0; k < n; k += 1) {
            times.push(k / 25);
            values.push(value(k));
        }
        property.setValuesAtTimes(times, values);
        count += n;
    }
    function circle(vertices, radius) {
        var s = new Shape(), v = [], k;
        for (k = 0; k < vertices; k += 1) v.push([200 + radius * Math.cos(2 * Math.PI * k / vertices), 150 + radius * Math.sin(2 * Math.PI * k / vertices)]);
        s.vertices = v;
        return s;
    }
    keys(transform.property("ADBE Opacity"), 40, function (k) { return 100 - k; });
    keys(transform.property("ADBE Position"), 6, function (k) { return [200 + k, 150]; });
    keys(transform.property("ADBE Scale"), 9, function (k) { return [100 + k, 100]; });
    layer.property("ADBE Effect Parade").addProperty("ADBE Fill");
    keys(layer.property("ADBE Effect Parade").property(1).property("ADBE Fill-0002"), 13, function (k) { return [k / 13, 0, 1, 1]; });
    var mask = comp.layers.addSolid([1, 1, 1], "Paths", 400, 300, 1).property("ADBE Mask Parade");
    mask.addProperty("ADBE Mask Atom").property("ADBE Mask Shape").setValue(circle(300, 100));
    keys(mask.addProperty("ADBE Mask Atom").property("ADBE Mask Shape"), 7, function (k) { return circle(10, 80 + k); });
    app.project.save(new File(out.fsName + "/long_lists.aep"));
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    return count;
})();

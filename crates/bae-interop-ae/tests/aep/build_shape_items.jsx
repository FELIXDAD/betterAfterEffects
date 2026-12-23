// Run with `tools/ae/aectl run crates/bae-interop-ae/tests/aep/build_shape_items.jsx`
// (AE 26), then gzip -9 -n <Folder.temp>/bae-aep-fixtures/shape_items.aep into
// this folder. The script's value is the number of properties set.
// Test project: every shape path, paint and path operation in a layer of its
// own with every property that can be set away from its default, then the same
// again with two keyframes on each.
(function () {
    var out = new Folder(Folder.temp.fsName + "/bae-aep-fixtures"), count = 0, i, j;
    out.create();
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    var comp = app.project.items.addComp("Shapes", 1000, 500, 1, 4, 25);
    var names = ["Shape - Rect", "Shape - Ellipse", "Shape - Star", "Graphic - Fill", "Graphic - Stroke", "Graphic - G-Fill", "Graphic - G-Stroke", "Filter - Merge", "Filter - Offset", "Filter - PB", "Filter - Repeater", "Filter - RC", "Filter - Trim", "Filter - Twist", "Filter - Roughen", "Filter - Wiggler", "Filter - Zigzag"];
    function other(p, v) {
        var w = [], k;
        if (typeof v === "number") return p.hasMax && v + 1 > p.maxValue ? v - 1 : v + 1;
        for (k = 0; k < v.length; k += 1) w.push(p.propertyValueType === PropertyValueType.COLOR ? 0.25 * (k + 1) : v[k] + 3 + k);
        return w;
    }
    function set(p, keys) {
        var k, v;
        if (p.propertyType !== PropertyType.PROPERTY) {
            for (k = 1; k <= p.numProperties; k += 1) set(p.property(k), keys);
            return;
        }
        if (p.propertyValueType === PropertyValueType.NO_VALUE) return;
        v = p.value;
        try {
            if (keys && p.canVaryOverTime) {
                p.setValueAtTime(0, v);
                p.setValueAtTime(1, other(p, v));
            } else {
                p.setValue(other(p, v));
            }
            count += 1;
        } catch (e) {
            // Hidden: another property's value turns it off.
        }
    }
    for (j = 0; j < 2; j += 1) for (i = 0; i < names.length; i += 1) {
        var layer = comp.layers.addShape(), group;
        layer.name = (j ? "keys " : "") + names[i];
        layer.property("ADBE Root Vectors Group").addProperty("ADBE Vector Group").property("ADBE Vectors Group").addProperty("ADBE Vector " + names[i]);
        group = layer.property("ADBE Root Vectors Group").property(1);
        set(group.property("ADBE Vectors Group").property(1), j);
        if (i === 0) set(group.property("ADBE Vector Transform Group"), j);
    }
    app.project.save(new File(out.fsName + "/shape_items.aep"));
    return count;
}());

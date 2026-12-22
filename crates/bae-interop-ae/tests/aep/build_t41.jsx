// Run with `tools/ae/aectl run crates/bae-interop-ae/tests/aep/build_t41.jsx`
// (AE 26), then gzip -9 -n <Folder.temp>/bae-aep-fixtures/t41.aep into this
// folder. The script's value is what AE says of each expression: on or off,
// and the property's value at 0.5 s.
// Test project: comp "Expressions" with the same expression turned on in the
// layer "on" and off in the layer "off", on properties of every storage
// kind (one number, scale, a position with keys, separated position,
// orientation, a mask path, an effect parameter, Source Text, a text
// animator, a shape's size and path).
(function () {
    var out = new Folder(Folder.temp.fsName + "/bae-aep-fixtures");
    out.create();
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    var comp = app.project.items.addComp("Expressions", 640, 360, 1, 4, 25), rows = [];
    function build(on) {
        var tag = on ? "on" : "off";
        function put(p, source) {
            p.expression = source;
            p.expressionEnabled = on;
            var v = p.valueAtTime(0.5, false);
            if (p.propertyValueType === PropertyValueType.SHAPE)
                v = v.vertices;
            else if (p.propertyValueType === PropertyValueType.TEXT_DOCUMENT)
                v = v.text;
            rows.push(tag + " " + p.matchName + ": " + p.expressionEnabled + " " + String(v));
        }
        function path(points) {
            var s = new Shape();
            s.vertices = points;
            s.closed = true;
            return s;
        }
        var solid = comp.layers.addSolid([1, 1, 1], tag + " solid", 100, 100, 1), t = solid.property("ADBE Transform Group");
        put(t.property("ADBE Opacity"), "40");
        put(t.property("ADBE Scale"), "[50, 50]");
        t.property("ADBE Position").setValueAtTime(0, [100, 100]);
        t.property("ADBE Position").setValueAtTime(1, [200, 200]);
        put(t.property("ADBE Position"), "[10, 20]");
        var mask = solid.property("ADBE Mask Parade").addProperty("ADBE Mask Atom");
        mask.property("ADBE Mask Shape").setValue(path([[0, 0], [50, 0], [50, 50]]));
        put(mask.property("ADBE Mask Shape"), "createPath([[0, 0], [9, 0], [9, 9]], [], [], true)");
        var blur = solid.property("ADBE Effect Parade").addProperty("ADBE Gaussian Blur 2");
        put(blur.property("ADBE Gaussian Blur 2-0001"), "12");
        var split = comp.layers.addSolid([1, 1, 1], tag + " 3D", 100, 100, 1), q = split.property("ADBE Transform Group");
        split.threeDLayer = true;
        q.property("ADBE Position").dimensionsSeparated = true;
        put(q.property("ADBE Position_0"), "33");
        put(q.property("ADBE Orientation"), "[1, 2, 3]");
        var text = comp.layers.addText("Expressions"), props = text.property("ADBE Text Properties");
        text.name = tag + " text";
        put(props.property("ADBE Text Document"), "\"changed\"");
        var animator = props.property("ADBE Text Animators").addProperty("ADBE Text Animator").property("ADBE Text Animator Properties");
        var skew = animator.addProperty("ADBE Text Skew");
        skew.setValueAtTime(0, 10);
        skew.setValueAtTime(1, 20);
        put(skew, "5");
        var shape = comp.layers.addShape(), group = shape.property("ADBE Root Vectors Group").addProperty("ADBE Vector Group").property("ADBE Vectors Group");
        shape.name = tag + " shape";
        put(group.addProperty("ADBE Vector Shape - Rect").property("ADBE Vector Rect Size"), "[7, 8]");
        var free = group.addProperty("ADBE Vector Shape - Group").property("ADBE Vector Shape");
        free.setValue(path([[0, 0], [60, 0], [60, 60]]));
        put(free, "createPath([[0, 0], [5, 0], [5, 5]], [], [], true)");
        put(group.addProperty("ADBE Vector Graphic - Fill").property("ADBE Vector Fill Color"), "[1, 0, 0, 1]");
    }
    build(true);
    build(false);
    app.project.save(new File(out.fsName + "/t41.aep"));
    return rows.join("\n");
})();

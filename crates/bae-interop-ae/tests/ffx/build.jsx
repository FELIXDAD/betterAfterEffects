// The animation presets of tests/ffx, saved by After Effects itself (26.2.1):
// parts of a layer as a user selects them. Run by build.py, which says where
// they go in OUT.
(function () {
    var comp = app.project.items.addComp("Presets", 1920, 1080, 1, 10, 25);
    function solid() {
        return comp.layers.addSolid([1, 0, 0], "Layer", 1920, 1080, 1, 10);
    }
    function deselect(group) {
        for (var i = 1; i <= group.numProperties; i++) {
            var p = group.property(i);
            try { p.selected = false; } catch (e) { /* hidden */ }
            if (p.propertyType != PropertyType.PROPERTY) deselect(p);
        }
    }
    // Layer.savePreset saves what is selected, of every selected layer.
    function save(name, parts) {
        var layer = parts[0].propertyGroup(parts[0].propertyDepth);
        for (var i = 1; i <= comp.numLayers; i++) {
            if (comp.layer(i).selected) deselect(comp.layer(i));
            comp.layer(i).selected = false;
        }
        for (i = 0; i < parts.length; i++) parts[i].selected = true;
        layer.savePreset(new File(OUT + "/" + name + ".ffx"));
    }
    function path(points) {
        var s = new Shape();
        s.vertices = points;
        s.closed = true;
        return s;
    }

    // The Transform group, Position keyed; again with separated dimensions.
    var t = solid().property("ADBE Transform Group");
    t.property("ADBE Position").setValueAtTime(1, [100, 200]);
    t.property("ADBE Position").setValueAtTime(2, [700, 500]);
    t.property("ADBE Scale").setValue([50, 60]);
    t.property("ADBE Rotate Z").setValue(30);
    t.property("ADBE Opacity").setValue(70);
    save("transform", [t]);
    t = solid().property("ADBE Transform Group");
    t.property("ADBE Anchor Point").setValue([480, 270]);
    save("anchor", [t.property("ADBE Anchor Point")]);
    t = solid().property("ADBE Transform Group");
    t.property("ADBE Position").dimensionsSeparated = true;
    t.property("ADBE Position_0").setValueAtTime(0, 5);
    t.property("ADBE Position_0").setValueAtTime(1, 50);
    save("x-position", [t.property("ADBE Position_0")]);

    // Material Options: a color among them.
    var l = solid();
    l.threeDLayer = true;
    var m = l.property("ADBE Material Options Group");
    m.property("ADBE Casts Shadows").setValue(1);
    m.property("ADBE Light Transmission").setValue(40);
    save("material", [m]);

    // Two masks; one's Opacity and Expansion alone.
    var masks = solid().property("ADBE Mask Parade");
    masks.addProperty("ADBE Mask Atom");
    masks.addProperty("ADBE Mask Atom");
    masks.property(1).name = "First";
    masks.property(1).property("ADBE Mask Shape").setValueAtTime(1, path([[100, 100], [600, 100], [600, 500]]));
    masks.property(1).property("ADBE Mask Shape").setValueAtTime(2, path([[200, 100], [700, 150], [600, 700]]));
    masks.property(2).property("ADBE Mask Opacity").setValueAtTime(1, 20);
    masks.property(2).property("ADBE Mask Opacity").setValueAtTime(3, 90);
    masks.property(2).property("ADBE Mask Offset").expression = "time * 3";
    save("two-masks", [masks.property(1), masks.property(2)]);
    save("mask-opacity", [masks.property(2).property("ADBE Mask Opacity"), masks.property(2).property("ADBE Mask Offset")]);

    // Shapes: a Trim Paths and a Stroke without their group; the Contents.
    var shape = comp.layers.addShape(), root = shape.property("ADBE Root Vectors Group");
    root.addProperty("ADBE Vector Group");
    var inner = function () { return root.property(1).property("ADBE Vectors Group"); };
    inner().addProperty("ADBE Vector Shape - Ellipse");
    inner().addProperty("ADBE Vector Filter - Trim");
    inner().addProperty("ADBE Vector Graphic - Stroke");
    inner().property(2).property("ADBE Vector Trim End").setValueAtTime(1, 0);
    inner().property(2).property("ADBE Vector Trim End").setValueAtTime(2, 100);
    inner().property(3).property("ADBE Vector Stroke Width").setValue(9);
    save("trim-end", [inner().property(2).property("ADBE Vector Trim End")]);
    root.addProperty("ADBE Vector Shape - Rect");
    inner().addProperty("ADBE Vector Shape - Group");
    inner().property(4).property("ADBE Vector Shape").setValue(path([[-50, 10], [120, 10], [30, 90]]));
    save("contents", [root]);

    // Effects: the whole group, a renamed one asked for by an expression.
    var fx = solid().property("ADBE Effect Parade");
    fx.addProperty("ADBE Slider Control").name = "Amount";
    fx.addProperty("ADBE Gaussian Blur 2");
    fx.property(2).property(1).expression = 'effect("Amount")(1) * 2';
    save("effects", [fx]);
})();

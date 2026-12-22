// Run with `tools/ae/aectl run crates/bae-interop-ae/tests/aep/build_t33.jsx`
// (AE 26), then gzip -9 -n <Folder.temp>/bae-aep-fixtures/t33.aep into this
// folder. The script's value is every layer's anchor point as AE reads it
// (the test's expected values).
// Test project T33: anchor points of every kind of layer. AE stores the
// anchor point of a layer with a source as a fraction of the source's size
// (a null's source is a solid: 100x100, or whatever size it was given), and
// of a layer without one (text, shape, camera, light) in pixels.
//   "Nulls": nulls with the default anchor point, a set one (scaled 788%,
//   with a solid and a text layer parented to it), another source size,
//   keyframes with spatial tangents, an expression, separated dimensions
//   and 3D.
//   "Kinds": the other kinds of layers, each with an anchor point of its own.
//   "Instance": a pre-comp layer overriding published anchor points of a
//   null, a solid and a text layer.
(function () {
    var out = new Folder(Folder.temp.fsName + "/bae-aep-fixtures");
    out.create();
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    var comp;
    function transform(layer, name) {
        return layer.property("ADBE Transform Group").property(name);
    }
    function add(layer, name, anchor, position) {
        layer.name = name;
        if (anchor) { transform(layer, "ADBE Anchor Point").setValue(anchor); }
        if (position) { transform(layer, "ADBE Position").setValue(position); }
        return layer;
    }
    function child(layer, name, parent, position) {
        add(layer, name);
        layer.parent = parent;
        transform(layer, "ADBE Position").setValue(position);
        return layer;
    }
    function solid(w, h) {
        return comp.layers.addSolid([0.2, 0.6, 1], "Blue", w, h, 1);
    }

    comp = app.project.items.addComp("Nulls", 1280, 720, 1, 4, 25);
    add(comp.layers.addNull(), "default");
    var big = add(comp.layers.addNull(), "set", [730.5, 475.5], [640, 360]);
    transform(big, "ADBE Scale").setValue([788, 788]);
    child(solid(20, 10), "solid child", big, [735, 480]);
    child(comp.layers.addText("Ag"), "text child", big, [730.5, 475.5]);
    var wide = comp.layers.addNull();
    wide.source.width = 300;
    wide.source.height = 40;
    add(wide, "wide", [60, 30], [200, 100]);
    var keyed = add(comp.layers.addNull(), "keyed");
    var anchor = transform(keyed, "ADBE Anchor Point");
    anchor.setValueAtTime(0, [10, 20]);
    anchor.setValueAtTime(2, [110, 70]);
    anchor.setSpatialTangentsAtKey(1, [0, 0, 0], [30, -10, 0]);
    anchor.setSpatialTangentsAtKey(2, [-20, 15, 0], [0, 0, 0]);
    var expr = add(comp.layers.addNull(), "expression", [25, 75]);
    transform(expr, "ADBE Anchor Point").expression = "value + [10, 0]";
    var separated = add(comp.layers.addNull(), "separated", [15, 5], [300, 200]);
    transform(separated, "ADBE Position").dimensionsSeparated = true;
    var deep = comp.layers.addNull();
    deep.threeDLayer = true;
    add(deep, "3d", [40, 60, -80], [500, 300, 10]);

    comp = app.project.items.addComp("Small", 320, 180, 1, 4, 25);
    add(comp.layers.addNull(), "inner null", [12, 34]);
    add(comp.layers.addSolid([1, 0, 0], "Red", 60, 30, 1), "inner solid", [6, 12]);
    add(comp.layers.addText("Ag"), "inner text", [7, -9]);
    var small = comp;

    comp = app.project.items.addComp("Kinds", 1280, 720, 1, 4, 25);
    add(solid(200, 100), "solid", [20, 30]);
    var adjustment = add(solid(400, 300), "adjustment", [40, 50]);
    adjustment.adjustmentLayer = true;
    add(comp.layers.add(small), "pre-comp", [32, 90]);
    add(comp.layers.add(app.project.importPlaceholder("Clip", 640, 360, 25, 4)), "placeholder", [64, 36]);
    add(comp.layers.addText("Ag"), "text", [11, -22]);
    add(comp.layers.addBoxText([300, 120], "Ag"), "box text", [13, -26]);
    add(comp.layers.addShape(), "shape", [17, 23]);
    add(comp.layers.addCamera("camera", [640, 360]), "camera", [600, 300, 25], [700, 200, -900]);
    var light = comp.layers.addLight("light", [640, 360]);
    light.lightType = LightType.SPOT;
    add(light, "light", [610, 310, 35], [500, 100, -400]);

    transform(small.layer("inner null"), "ADBE Anchor Point").addToMotionGraphicsTemplateAs(small, "Null Anchor");
    transform(small.layer("inner solid"), "ADBE Anchor Point").addToMotionGraphicsTemplateAs(small, "Solid Anchor");
    transform(small.layer("inner text"), "ADBE Anchor Point").addToMotionGraphicsTemplateAs(small, "Text Anchor");
    comp = app.project.items.addComp("Instance", 1280, 720, 1, 4, 25);
    var essential = add(comp.layers.add(small), "instance").property("ADBE Layer Overrides");
    essential.property("Null Anchor").setValue([21, 43]);
    essential.property("Solid Anchor").setValue([18, 27]);
    essential.property("Text Anchor").setValue([-5, 8]);

    app.project.save(new File(out.fsName + "/t33.aep"));
    var rows = [];
    for (var i = 1; i <= app.project.numItems; i++) {
        var item = app.project.item(i);
        if (!(item instanceof CompItem)) { continue; }
        for (var l = 1; l <= item.numLayers; l++) {
            var layer = item.layer(l);
            var a = transform(layer, "ADBE Anchor Point");
            var text = a.numKeys ? String(a.keyValue(1)) + " .. " + String(a.keyValue(2)) : String(a.valueAtTime(0, true));
            rows.push(item.name + "/" + layer.name + ": " + text);
        }
    }
    for (var n = 1; n <= essential.numProperties; n++) {
        rows.push("override " + essential.property(n).name + ": " + String(essential.property(n).value));
    }
    return out.fsName + "\n" + rows.join("\n");
}());

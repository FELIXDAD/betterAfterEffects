// Run in a new, empty AE project with File > Scripts > Run Script File.
// The returned directory contains the AEP and alpha PNGs at frame 12.
(function () {
    if (app.project.numItems || app.project.file) {
        throw Error("Open a new, empty project before generating the preview fixture.");
    }
    var out = new Folder(Folder.temp.fullName + "/bae-preview-" + new Date().getTime());
    if (!out.create()) throw Error("Could not create " + out.fsName);
    var grid = app.project.items.addComp("Scale Parity", 641, 359, 1, 2, 24);
    var inner = app.project.items.addComp("Inset", 193, 141, 1, 2, 24);
    var ink = app.project.items.addComp("Ink Parity", 641, 359, 1, 2, 24);
    function set(layer, property, value) {
        layer.property("ADBE Transform Group").property(property).setValue(value);
    }
    function label(comp, value, size, position) {
        var layer = comp.layers.addText(value);
        var prop = layer.property("ADBE Text Properties").property("ADBE Text Document");
        var doc = prop.value;
        doc.font = "ArialMT";
        doc.fontSize = size;
        doc.fillColor = [1, 1, 1];
        prop.setValue(doc);
        set(layer, "ADBE Position", position);
        return layer;
    }
    function maskedTile(name, position, kind, edgeProperty) {
        var layer = grid.layers.addSolid([1, 1, 1], name, 169, 111, 1, 2);
        set(layer, "ADBE Position", position);
        var mask = layer.property("ADBE Mask Parade").addProperty("ADBE Mask Atom");
        var shape = new Shape();
        shape.vertices = [[36, 22], [132, 22], [132, 86], [36, 86]];
        shape.closed = true;
        mask.property("ADBE Mask Shape").setValue(shape);
        var effect = layer.property("ADBE Effect Parade").addProperty(kind);
        effect.property(1).setValue(24);
        effect.property(edgeProperty).setValue(false);
    }
    function transformedText(name, position, kind) {
        var layer = label(ink, "HM 07", 57, position);
        layer.name = name;
        set(layer, "ADBE Anchor Point", [24.75, -11.25]);
        set(layer, "ADBE Scale", [132, 117]);
        return layer.property("ADBE Effect Parade").addProperty(kind);
    }
    var shape = inner.layers.addShape();
    var group = shape.property("ADBE Root Vectors Group");
    var rect = group.addProperty("ADBE Vector Shape - Rect");
    rect.property("ADBE Vector Rect Size").setValue([99, 65]);
    group.addProperty("ADBE Vector Graphic - Fill").property("ADBE Vector Fill Color").setValue([1, 1, 1]);
    set(shape, "ADBE Position", [91.4, 68.8]);
    var nested = grid.layers.add(inner);
    set(nested, "ADBE Anchor Point", [47.7, 34.8]);
    set(nested, "ADBE Scale", [117, 112]);
    set(nested, "ADBE Position", [432.3, 57.7]);
    label(grid, "AH   02", 51, [35.25, 87.75]);
    maskedTile("Gaussian", [141.25, 242.75], "ADBE Gaussian Blur 2", 3);
    maskedTile("Box", [451.75, 241.25], "ADBE Box Blur2", 4);
    var blur = transformedText("Horizontal Box", [70.25, 96.5], "ADBE Box Blur2");
    blur.property(1).setValue(10);
    blur.property(3).setValue(2);
    blur.property(4).setValue(false);
    var shadow = transformedText("Shadow only", [279.6, 244.8], "ADBE Drop Shadow");
    var shadowValues = [[1, 1, 1], 255, 135, 38, 32, true];
    for (var j = 0; j < shadowValues.length; j++) shadow.property(j + 1).setValue(shadowValues[j]);
    var comps = [grid, ink];
    var steps = [[1, 1], [2, 2], [3, 3], [4, 4], [5, 5], [2, 3], [3, 2]];
    for (var i = 0; i < comps.length; i++) {
        var comp = comps[i];
        comp.time = 12 / comp.frameRate;
        for (var k = 1; k <= comp.numLayers; k++) comp.layer(k).selected = false;
        var viewer = comp.openInViewer();
        viewer.views[viewer.activeViewIndex].options.zoom = 0.961;
        for (var s = 0; s < steps.length; s++) {
            comp.resolutionFactor = steps[s];
            var suffix = steps[s][0] + "x" + steps[s][1];
            comp.saveFrameToPng(comp.time, new File(out.fullName + "/" + comp.name + "-" + suffix + ".png"));
        }
        comp.resolutionFactor = [1, 1];
    }
    grid.openInViewer();
    app.project.save(new File(out.fullName + "/scale-parity.aep"));
    return out.fsName;
})();

// A deterministic, self-contained project. Each frame has a different position.
(function () {
    var comp = app.project.items.addComp("Tiny", 320, 180, 1, 1, 24);
    var back = comp.layers.addSolid([0.08, 0.22, 0.37], "Background", 320, 180, 1, 1);
    var ramp = back.property("ADBE Effect Parade").addProperty("ADBE Ramp");
    ramp.property(1).setValue([0, 0]);
    ramp.property(2).setValue([0.12, 0.15, 0.24, 1]);
    ramp.property(3).setValue([300, 175]);
    ramp.property(4).setValue([0.43, 0.27, 0.11, 1]);
    var shape = comp.layers.addShape();
    var group = shape.property("ADBE Root Vectors Group");
    group.addProperty("ADBE Vector Shape - Ellipse").property("ADBE Vector Ellipse Size").setValue([72, 60]);
    group.addProperty("ADBE Vector Graphic - Fill").property("ADBE Vector Fill Color").setValue([0.2, 0.9, 0.6, 1]);
    var pos = shape.property("ADBE Transform Group").property("ADBE Position");
    pos.setValueAtTime(0, [50, 65]);
    pos.setValueAtTime(1, [265, 125]);
    return comp.numLayers;
}());

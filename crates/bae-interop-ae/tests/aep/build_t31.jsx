// Run with `tools/ae/aectl run crates/bae-interop-ae/tests/aep/build_t31.jsx`
// (AE 26), then gzip -9 -n <Folder.temp>/bae-aep-fixtures/t31.aep into
// this folder.
// Test project T31 for shape path direction (Shape Direction, the Timeline's
// Reverse Path Direction button, AE-SHP-014), one comp "Directions":
//   "<Kind> <d>": a shape layer with one path of that kind, its Shape
//   Direction set to d (1, 2, 3), Trim Paths ending at 20 % and a 6 px
//   stroke. Kinds: Rect, Ellipse, Star (a four-point polygon), PathCW and
//   PathCCW (a 120x80 free path from its top-left corner, drawn clockwise or
//   counter-clockwise). AE 26.2.1 draws 2 exactly like 1 and reverses 3.
//   "Overlap": two rectangles 60 px apart under one Non-Zero fill, the
//   second with Shape Direction 3: the overlap is a hole.
(function () {
    var out = new Folder(Folder.temp.fsName + "/bae-aep-fixtures");
    out.create();
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    var comp = app.project.items.addComp("Directions", 256, 256, 1, 1, 24);
    function addPath(root, kind, dir, dx) {
        var p;
        if (kind == "Rect") {
            p = root.addProperty("ADBE Vector Shape - Rect");
            p.property("ADBE Vector Rect Size").setValue([120, 80]);
            p.property("ADBE Vector Rect Position").setValue([dx, 0]);
        } else if (kind == "Ellipse") {
            p = root.addProperty("ADBE Vector Shape - Ellipse");
            p.property("ADBE Vector Ellipse Size").setValue([120, 80]);
            p.property("ADBE Vector Ellipse Position").setValue([dx, 0]);
        } else if (kind == "Star") {
            p = root.addProperty("ADBE Vector Shape - Star");
            p.property("ADBE Vector Star Type").setValue(2);
            p.property("ADBE Vector Star Points").setValue(4);
            p.property("ADBE Vector Star Outer Radius").setValue(60);
            p.property("ADBE Vector Star Position").setValue([dx, 0]);
        } else {
            p = root.addProperty("ADBE Vector Shape - Group");
            var v = [[-60, -40], [60, -40], [60, 40], [-60, 40]];
            if (kind == "PathCCW") v = [[-60, -40], [-60, 40], [60, 40], [60, -40]];
            for (var i = 0; i < v.length; i++) v[i] = [v[i][0] + dx, v[i][1]];
            var s = new Shape();
            s.vertices = v;
            s.closed = true;
            p.property("ADBE Vector Shape").setValue(s);
        }
        p.property("ADBE Vector Shape Direction").setValue(dir);
        return p;
    }
    var kinds = ["Rect", "Ellipse", "Star", "PathCW", "PathCCW"];
    var notes = [];
    for (var k = 0; k < kinds.length; k++) {
        for (var dir = 1; dir <= 3; dir++) {
            var layer = comp.layers.addShape();
            layer.name = kinds[k] + " " + dir;
            var root = layer.property("ADBE Root Vectors Group");
            addPath(root, kinds[k], dir, 0);
            root.addProperty("ADBE Vector Filter - Trim").property("ADBE Vector Trim End").setValue(20);
            var stroke = root.addProperty("ADBE Vector Graphic - Stroke");
            stroke.property("ADBE Vector Stroke Width").setValue(6);
            stroke.property("ADBE Vector Stroke Line Cap").setValue(1);
            layer.enabled = false;
            notes.push(layer.name);
        }
    }
    var overlap = comp.layers.addShape();
    overlap.name = "Overlap";
    var o = overlap.property("ADBE Root Vectors Group");
    addPath(o, "Rect", 1, -30);
    addPath(o, "Rect", 3, 30);
    o.addProperty("ADBE Vector Graphic - Fill");
    notes.push(overlap.name);
    app.project.save(new File(out.fsName + "/t31.aep"));
    return notes.join(", ");
})();

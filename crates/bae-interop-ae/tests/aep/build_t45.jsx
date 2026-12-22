// Run with `tools/ae/aectl run crates/bae-interop-ae/tests/aep/build_t45.jsx`
// (AE 26), then gzip -9 -n <Folder.temp>/bae-aep-fixtures/t45.aep into this
// folder. The script's value is the strokes in AE's order.
// Test project T45 for the .aep reader: paint strokes. Scripts can add a
// stroke but not set its path, so each path is a mask's, copied and pasted.
//   "Paint" (320x240, 24 fps, 4 s): layer "s", a solid of the comp's size,
//   with, topmost first:
//     "plain": nothing but its name and path (AE's defaults; never shows);
//     "all": every option set, shown from 1 s for 2 s;
//     "keys": End, Diameter, Color, Position and Scale keyed, Rotation by an
//       expression, a path keyed at 0 s and 1 s.
//   "Late" (100x50 in a 320x240 comp): a stroke on a layer that starts at
//     1 s, its anchor point and position set.
(function () {
    var out = new Folder(Folder.temp.fsName + "/bae-aep-fixtures");
    out.create();
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    var file = new File(out.fsName + "/t45.aep");
    app.project.save(file);
    function none(c) {
        for (var l = 1; l <= c.numLayers; l++) c.layer(l).selected = false;
        var q = c.selectedProperties;
        for (var i = 0; i < q.length; i++) q[i].selected = false;
    }
    function group(s) {
        return s.property("ADBE Effect Parade").property("ADBE Paint").property("ADBE Paint Group");
    }
    function find(s, name) {
        for (var i = 1; i <= group(s).numProperties; i++)
            if (group(s).property(i).name == name) return group(s).property(i);
        return null;
    }
    // The path v/i/o onto stroke `name` at time `t`.
    function draw(c, s, name, v, i, o, t) {
        c.openInViewer();
        c.time = t || 0;
        var zero = [];
        for (var n = 0; n < v.length; n++) zero.push([0, 0]);
        var mask = s.property("ADBE Mask Parade").addProperty("ADBE Mask Atom");
        var shape = new Shape();
        mask.maskMode = MaskMode.NONE;
        shape.vertices = v;
        shape.inTangents = i || zero;
        shape.outTangents = o || zero;
        shape.closed = false;
        mask.property("ADBE Mask Shape").setValue(shape);
        none(c);
        s.property("ADBE Mask Parade").property(1).property("ADBE Mask Shape").selected = true;
        app.findMenuCommandId("Copy");
        app.executeCommand(19);
        none(c);
        find(s, name).property("ADBE Paint Shape").selected = true;
        app.findMenuCommandId("Paste");
        app.executeCommand(20);
        s.property("ADBE Mask Parade").property(1).remove();
    }
    function add(s, name) {
        if (!s.property("ADBE Effect Parade").property("ADBE Paint"))
            s.property("ADBE Effect Parade").addProperty("ADBE Paint");
        group(s).addProperty("ADBE Paint Atom");
        group(s).property(group(s).numProperties).name = name;
    }
    function set(s, name, values) {
        for (var mn in values) {
            var a = find(s, name);
            var p = a.property(mn) || a.property("ADBE Paint Properties").property(mn) || a.property("ADBE Paint Transform").property(mn);
            if (values[mn] instanceof Function) values[mn](p);
            else p.setValue(values[mn]);
        }
    }
    function keys(a, b) {
        return function (p) {
            p.setValueAtTime(0, a);
            p.setValueAtTime(1, b);
        };
    }
    var curve = [[40, 60], [160, 60], [280, 180]];
    var curveIn = [[0, 0], [-30, 0], [0, -40]];
    var curveOut = [[0, 0], [30, 0], [0, 0]];

    var c = app.project.items.addComp("Paint", 320, 240, 1, 4, 24);
    var s = c.layers.addSolid([0.2, 0.4, 0.8], "s", 320, 240, 1);
    add(s, "plain");
    draw(c, s, "plain", [[40, 20], [280, 20]]);
    add(s, "all");
    draw(c, s, "all", curve, curveIn, curveOut);
    set(s, "all", {
        "ADBE Paint Transfer Mode": 5,
        "ADBE Paint Duration": [1, 2],
        "ADBE Paint Begin": 10,
        "ADBE Paint End": 90,
        "ADBE Paint Color": [0.25, 0.5, 0.75, 1],
        "ADBE Paint Diameter": 31,
        "ADBE Paint Angle": 33,
        "ADBE Paint Hardness": 44,
        "ADBE Paint Roundness": 55,
        "ADBE Paint Tip Spacing": 66,
        "ADBE Paint Target Channels": 2,
        "ADBE Paint Opacity": 77,
        "ADBE Paint Flow": 88,
        "ADBE Paint Anchor Point": [5, 6],
        "ADBE Paint Position": [7, 8],
        "ADBE Paint Scale": [110, 120],
        "ADBE Paint Rotation": 45
    });
    add(s, "keys");
    find(s, "keys").property("ADBE Paint Shape").addKey(0);
    find(s, "keys").property("ADBE Paint Shape").addKey(1);
    draw(c, s, "keys", curve, curveIn, curveOut, 0);
    draw(c, s, "keys", [[40, 200], [160, 220], [280, 200]], null, null, 1);
    set(s, "keys", {
        "ADBE Paint Duration": [0, 4],
        "ADBE Paint End": keys(0, 100),
        "ADBE Paint Diameter": keys(10, 30),
        "ADBE Paint Color": keys([1, 1, 0, 1], [0, 1, 0, 1]),
        "ADBE Paint Position": keys([0, 0], [16, -12]),
        "ADBE Paint Scale": keys([100, 100], [50, 80]),
        "ADBE Paint Rotation": function (p) { p.expression = "time * 5"; }
    });

    var d = app.project.items.addComp("Late", 320, 240, 1, 4, 24);
    var l = d.layers.addSolid([0.8, 0.8, 0.8], "l", 100, 50, 1);
    add(l, "late");
    draw(d, l, "late", [[10, 25], [90, 25]]);
    set(l, "late", {
        "ADBE Paint Duration": [0.5, 1],
        "ADBE Paint Diameter": 12,
        "ADBE Paint Hardness": 100,
        "ADBE Paint Anchor Point": [50, 25],
        "ADBE Paint Position": [50, 15]
    });
    l.startTime = 1;
    app.project.save(file);
    var names = [];
    for (var i = 1; i <= group(s).numProperties; i++) names.push(group(s).property(i).name);
    return names.join(", ");
})();

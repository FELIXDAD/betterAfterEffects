// Builds t38.aep (AE 26.2.1, macOS): motion trackers. Run through tools/ae
// (`aectl run`), in After Effects in Chinese (Track Motion is a menu command:
// a tracker with a type and options comes only from it, not from a script).
// Comp "main", 640x360, 2 s, 25 fps:
//   "mover": a solid with effects (a slider, then a point control).
//   "src": a pre-comp with the trackers, one of each use:
//     "one": Transform, position; 3 feature, attach and confidence keys,
//       feature and search region and offsets of its own, an expression on
//       the attach point's offset; channel RGB, enhance on, threshold 55.
//     "two": Transform, position, rotation and scale, 2 points; saturation,
//       subpixel off, below the threshold: stop.
//     "still": Stabilize, rotation; 2 points.
//     "corner": Parallel Corner Pin, 4 points.
//     "wide": Perspective Corner Pin, 4 points; below the threshold: predict.
//     "raw": Raw, 1 point and one added.
//     "point": Transform to the point control's point.
// Types and options have no scripting: they are set in the saved file's
// bytes, which After Effects then opens and saves again.
(function () {
    var out = new Folder(Folder.temp.fsName + "/bae-t38");
    if (!out.exists) out.create();
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    var comp = app.project.items.addComp("main", 640, 360, 1, 2, 25);
    comp.layers.addSolid([0.2, 0.2, 0.2], "picture", 640, 360, 1);
    comp.openInViewer();
    comp.layers.precompose([1], "src", true);
    var mover = comp.layers.addSolid([1, 0, 0], "mover", 100, 100, 1);
    mover.property("ADBE Effect Parade").addProperty("ADBE Slider Control");
    mover.property("ADBE Effect Parade").addProperty("ADBE Point Control");
    var src = comp.layer("src");
    var all = src.property("ADBE MTrackers");
    function at(p, name) {
        return p.property("ADBE MTracker Pt " + name);
    }
    // name, points, type number, layer or [effect, parameter], options
    var trackers = [
        ["one", 1, 3, 0, { 5: 0, 11: 55, 12: 1 }],
        ["two", 2, 16, 0, { 5: 2, 13: 0, 16: 2 }],
        ["still", 2, 1, "self", {}],
        ["corner", 4, 6, 0, {}],
        ["wide", 4, 7, 0, { 16: 3 }],
        ["raw", 2, 8, "none", {}],
        ["point", 1, 3, [1, 1], {}]
    ];
    var corners = [[200, 100], [420, 110], [210, 260], [430, 280]];
    for (var i = 0; i < trackers.length; i++) {
        mover.selected = false;
        src.selected = true;
        app.findMenuCommandId("跟踪运动");
        app.executeCommand(2568);
        if (all.numProperties !== i + 1) return "no tracker " + (i + 1);
        var t = all.property(i + 1);
        t.name = trackers[i][0];
        while (t.numProperties < trackers[i][1]) t.addProperty("ADBE MTracker Pt");
        for (var k = 1; k <= t.numProperties; k++) {
            var c = corners[k - 1];
            at(t.property(k), "Feature Center").setValueAtTime(0, c);
            at(t.property(k), "Feature Center").setValueAtTime(1, [c[0] + 40, c[1] + 10 * k]);
            at(t.property(k), "Attach Pt").setValue(c);
        }
    }
    var p = all.property("one").property(1);
    at(p, "Feature Center").setValueAtTime(0.48, [215, 131]);
    at(p, "Feature Size").setValue([30, 22]);
    at(p, "Search Ofst").setValue([3, -4]);
    at(p, "Search Size").setValue([80, 60]);
    at(p, "Confidence").setValueAtTime(0, 100);
    at(p, "Confidence").setValueAtTime(0.48, 97.5);
    at(p, "Confidence").setValueAtTime(1, 60);
    at(p, "Attach Pt").setValueAtTime(0, [210, 105]);
    at(p, "Attach Pt").setValueAtTime(1, [250, 115]);
    at(p, "Attach Pt Ofst").expression = "[time * 10, 5]";

    var file = new File(out.fsName + "/raw.aep");
    app.project.save(file);
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    file.encoding = "BINARY";
    file.open("r");
    var bytes = file.read();
    file.close();
    function put(offset, values) {
        var s = "";
        for (var i = 0; i < values.length; i++) s += String.fromCharCode(values[i]);
        bytes = bytes.substr(0, offset) + s + bytes.substr(offset + s.length);
    }
    var from = 0;
    var own = 0;
    for (i = 0; i < trackers.length; i++) {
        var info = bytes.indexOf("mtif", from) + 8;
        var target = bytes.indexOf("mtpr", info) + 8;
        var options = bytes.indexOf("mtpd", target) + 8;
        from = options;
        put(info, [0, 0, 0, trackers[i][2]]);
        if (trackers[i][1] === 4) put(info + 4, [0, 0, 0, 3]);
        var to = trackers[i][3];
        if (to === "self") put(target, [0, 0, 0, src_id(bytes)]);
        if (to === "none") put(target, [0, 0, 0, 0, 255, 255, 255, 255]);
        if (to instanceof Array) put(target + 4, [0, 0, 0, 1, 0, 0, 0, to[0], 0, 0, 0, to[1]]);
        for (var o in trackers[i][4]) put(options + Number(o), [trackers[i][4][o]]);
    }
    // The id (`ldta`) of the layer with the trackers.
    function src_id(b) {
        var at = b.lastIndexOf("ldta", b.indexOf("ADBE MTrackers"));
        at = b.lastIndexOf("ldta", b.indexOf("mtif"));
        return b.charCodeAt(at + 11);
    }
    var patched = new File(out.fsName + "/patched.aep");
    patched.encoding = "BINARY";
    patched.open("w");
    patched.write(bytes);
    patched.close();
    app.open(patched);
    app.project.save(new File(out.fsName + "/t38.aep"));

    comp = null;
    for (i = 1; i <= app.project.numItems; i++) if (app.project.item(i).name === "main") comp = app.project.item(i);
    var notes = [];
    all = comp.layer("src").property("ADBE MTrackers");
    for (i = 1; i <= all.numProperties; i++) {
        t = all.property(i);
        var line = [];
        for (k = 1; k <= t.numProperties; k++) {
            var v = [];
            for (var n = 1; n <= t.property(k).numProperties; n++) {
                var q = t.property(k).property(n);
                var read = [];
                for (var m = 0; m < 2; m++) {
                    try {
                        read.push(q.valueAtTime([0, 0.6][m], false));
                    } catch (e) {
                        read.push("(" + e.message + ")");
                    }
                }
                v.push(read.join(">"));
            }
            line.push(t.property(k).name + " " + v.join(" | "));
        }
        notes.push(t.name + ": " + line.join(" ; "));
    }
    return out.fsName + "\n" + notes.join("\n");
})();

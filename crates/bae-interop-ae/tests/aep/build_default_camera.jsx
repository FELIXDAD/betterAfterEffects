// The comps' default cameras, and 3D layers and loops as a rig has them: what AE 26.2.1 makes of
// them, for tests/default_camera.rs. Three steps, in the system's temporary folder
// (`tools/ae/ae_script` runs a script without a window):
//   tools/ae/ae_script crates/bae-interop-ae/tests/aep/build_default_camera.jsx
//   python3 crates/bae-interop-ae/tests/aep/build_default_camera.py
//   tools/ae/ae_script crates/bae-interop-ae/tests/aep/build_default_camera.jsx
// The first makes the project. A script cannot set a default camera, so the comps "set" and "one node" have a camera
// layer, which the second makes the comp's default camera. The third opens that, writes down where AE puts each layer
// and what each property is (default_camera.json), and saves it (default_camera.aep; `gzip -9 -n` it into this folder).
(function () {
    var dir = Folder.temp.fsName + "/bae-default-camera/";
    new Folder(dir).create();
    var TIMES = [0, 0.4, 1.3, 2.6, 4.1, 5.7, 7.4];
    var made = new File(dir + "with_cameras.aep"), set = new File(dir + "set.aep");
    var items = app.project.items;
    function tr(l, name) { return l.property("ADBE Transform Group").property("ADBE " + name); }
    function keys(p, list) { for (var i = 0; i < list.length; i++) p.setValueAtTime(list[i][0], list[i][1]); return p; }
    function ease(p) { for (var k = 1; k <= p.numKeys; k++) p.setInterpolationTypeAtKey(k, KeyframeInterpolationType.BEZIER); }
    function solid(c, name, at) { var l = c.layers.addSolid([1, 0, 0], name, 200, 100, 1); l.threeDLayer = true; if (at) l.position.setValue(at); return l; }
    function pair(c) { solid(c, "far", [300, 300, 400]); solid(c, "near", [650, 450, -300]); return c; }

    if (!set.exists) {
        pair(items.addComp("as made", 1000, 800, 1, 8, 30));
        var c = pair(items.addComp("larger", 1000, 800, 1, 8, 30)); c.width = 2000; c.height = 1600;
        c = pair(items.addComp("smaller", 1920, 1080, 1, 8, 30)); c.width = 960; c.height = 540;
        c = pair(items.addComp("wide pixels", 1000, 800, 1, 8, 30)); c.pixelAspect = 2;
        var turned = ["set", "one node", "in wide pixels"];
        for (var i = 0; i < turned.length; i++) {
            c = pair(items.addComp(turned[i], 1000, 800, i == 2 ? 1.5 : 1, 8, 30));
            var k = c.layers.addCamera("camera", [500, 400]);
            if (i == 1) k.autoOrient = AutoOrientType.NO_AUTO_ORIENT;
            else tr(k, "Anchor Point").setValue([450, 420, 50]);
            k.position.setValue([700, 200, -1100]);
            tr(k, "Orientation").setValue([5, 10, 15]);
            tr(k, "Rotate X").setValue(3); tr(k, "Rotate Y").setValue(-7); tr(k, "Rotate Z").setValue(11);
            var o = k.property("ADBE Camera Options Group");
            o.property("ADBE Camera Zoom").setValue(900);
            if (i == 0) {
                o.property("ADBE Camera Depth of Field").setValue(1);
                o.property("ADBE Camera Focus Distance").setValue(1500);
                o.property("ADBE Camera Aperture").setValue(120);
                o.property("ADBE Camera Blur Level").setValue(150);
            }
        }

        // Three 3D layers, each the next one's parent; orientation and every rotation have keyframes at once.
        c = items.addComp("rig", 1000, 800, 1, 8, 30); c.width = 1400;
        function empty(name) { var l = c.layers.addNull(8); l.name = name; l.threeDLayer = true; tr(l, "Anchor Point").setValue([0, 0, 0]); return l; }
        var a = empty("a"), b = empty("b"), s = solid(c, "s");
        b.parent = a; s.parent = b; a.inPoint = 0.3;
        ease(keys(a.position, [[0.5, [500, 400, 0]], [2, [260, 520, -137]]]));
        ease(keys(a.scale, [[0.5, [100, 100, 100]], [2, [60, 60, 60]]]));
        ease(keys(tr(a, "Orientation"), [[0.5, [0, 0, 0]], [2, [20, 312, 10]], [3, [0, 40, 350]]]));
        // (Speeds from key to key: 1 is linear; 6 with half the way would go past it.)
        var turn = tr(a, "Orientation"), eases = [[0, 20, 0, 60], [0, 54, 1.5, 40], [6, 50, 0, 20]];
        for (var k = 0; k < 3; k++) turn.setTemporalEaseAtKey(k + 1, [new KeyframeEase(eases[k][0], eases[k][1])], [new KeyframeEase(eases[k][2], eases[k][3])]);
        keys(tr(a, "Rotate X"), [[0.8, 0], [2.5, 35]]); keys(tr(a, "Rotate Y"), [[0.2, 10], [2.2, -40]]);
        keys(b.position, [[1, [190, -97, 100]], [1.5, [190, -327, 100]], [2.2, [190, -97, 100]]]).expression = "loopOut('pingpong')";
        tr(b, "Orientation").setValue([0, 360, 0]);
        keys(tr(b, "Rotate X"), [[1, 0], [2.2, 180]]).expression = "loopOut('pingpong')";
        keys(tr(b, "Rotate Z"), [[1, 0], [2.2, 180]]).expression = "loopOut('offset')";
        s.scale.setValue([169, 120, 80]);
        keys(s.position, [[0, [0, 339, -100]], [1, [0, 97, -100]], [1.6, [0, 154, -200]], [2, [0, 0, 200]], [3, [0, 254, 300]]]).expression = "loopOut('pingpong', 2)";
        tr(s, "Orientation").expression = "transform.orientation";
        ease(keys(tr(s, "Rotate X"), [[0, 51], [0.9, 0], [1.4, -5], [2, 5], [2.4, 5], [3.1, -5]])); tr(s, "Rotate X").expression = "loopOut('cycle', 4)";
        keys(tr(s, "Rotate Y"), [[0, 51], [1.2, 0]]); keys(tr(s, "Rotate Z"), [[0, 85], [1.2, 0]]);

        // Each loop on a value and on a path; and on layers that run backwards and slower.
        var types = ["'cycle'", "'pingpong'", "'offset'", "'continue'"], calls = ["loopIn", "loopOut", "loopInDuration", "loopOutDuration"];
        var ways = [["loops", 0, 100, [0, 1, 2, 3]], ["loops backwards", 6, -100, [0, 2]], ["loops slower", 0.2, 150, [0, 1]], ["loops backwards and slower", 6, -150, [0, 1]]];
        for (var w = 0; w < ways.length; w++) for (var t = 0; t < 4; t++) for (var f = 0; f < 4; f++) for (var i = 0; i < (t == 3 ? 1 : ways[w][3].length); i++) {
            if (!t && !f && !i) c = items.addComp(ways[w][0], 1000, 800, 1, 8, 30);
            var n = ways[w][3][i], by = f < 2 ? n : [0, 0.4, 0.7, 3][n], call = calls[f] + "(" + types[t] + (n ? ", " + by : "") + ")";
            var l = c.layers.addNull(8); l.name = call;
            if (w) { l.stretch = ways[w][2]; l.startTime = ways[w][1]; }
            ease(keys(tr(l, "Rotate Z"), [[1.5, 10], [1.9, 55], [2.3, -20], [3.1, 70]])); tr(l, "Rotate Z").expression = call;
            ease(keys(l.position, [[1.5, [100, 100]], [1.9, [300, 150]], [2.3, [200, 400]], [3.1, [500, 300]]])); l.position.expression = call;
        }

        // Layers backwards, slower, late, trimmed; of comps made shorter since.
        c = items.addComp("times", 1000, 800, 1, 8, 30);
        var inner = items.addComp("inner", 200, 100, 1, 6, 30);
        inner.layers.addSolid([0, 1, 0], "in it", 200, 100, 1);
        function timed(name, change) {
            var l = c.layers.add(inner); l.name = name; l.threeDLayer = true;
            keys(tr(l, "Rotate Y"), [[0.5, 0], [1.5, 40]]).expression = "loopOut('pingpong')"; change(l);
        }
        timed("plain", function (l) {});
        timed("late", function (l) { l.startTime = 1.5; });
        timed("trimmed", function (l) { l.inPoint = 1; l.outPoint = 4; });
        timed("trimmed past it", function (l) { l.inPoint = 4; l.outPoint = 5; });
        timed("slower", function (l) { l.stretch = 150; });
        timed("backwards", function (l) { l.stretch = -100; l.startTime = 7; });
        timed("backwards and slower", function (l) { l.stretch = -150; l.startTime = 7.5; });
        timed("remapped", function (l) { l.timeRemapEnabled = true; l.outPoint = 7; });
        inner.duration = 3;
        app.project.save(made);
        say("made " + made.fsName + ": now build_default_camera.py");
        return;
    }

    app.open(set);
    var out = [];
    function list(v) { return "[" + (v instanceof Array ? v : [v]).join(",") + "]"; }
    for (var i = 1; i <= app.project.numItems; i++) {
        var c = app.project.item(i);
        if (!(c instanceof CompItem) || c.name == "inner") continue;
        var layers = [], count = c.numLayers, probe = c.layers.addText("x");
        var text = probe.property("ADBE Text Properties").property("ADBE Text Document");
        for (var n = 2; n <= count + 1; n++) {
            var l = c.layer(n), times = [];
            // (An expression has more digits than a property gives a script.)
            text.expression = "var l = thisComp.layer(" + n + "), t = l.transform, v = [t.rotation.value], p = t.position.value; try { v = [t.xRotation.value, t.yRotation.value, t.zRotation.value].concat(t.orientation.value); } catch (e) {} " +
                "[[0, 0, 0], [l.width, 0, 0], [l.width, l.height, 0]].map(function (q) { return l.toComp(q).slice(0, 2); }).reduce(function (a, b) { return a.concat(b); }).concat(p).concat(v).map(function (x) { return x.toFixed(4); }).join(',')";
            for (var t = 0; t < TIMES.length; t++) times.push("[" + text.valueAtTime(TIMES[t], false).text + "]");
            layers.push('{"name": "' + l.name + '", "three_d": ' + l.threeDLayer + ', "span": ' + list([l.inPoint, l.outPoint]) + ', "at": [' + times.join(", ") + "]}");
        }
        probe.remove();
        out.push('{"name": "' + c.name + '", "layers": [\n  ' + layers.join(",\n  ") + "]}");
    }
    var f = new File(dir + "default_camera.json"); f.encoding = "UTF-8"; f.open("w");
    f.write('{"times": ' + list(TIMES) + ', "comps": [\n' + out.join(",\n") + "]}\n"); f.close();
    app.project.save(new File(dir + "default_camera.aep"));
    say("written " + dir);
})();

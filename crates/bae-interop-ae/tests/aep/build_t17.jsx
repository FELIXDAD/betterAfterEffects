// Run with `tools/ae/aectl run crates/bae-interop-ae/tests/aep/build_t17.jsx`
// (AE 26). Test project T17 for 3D cameras: two-node and one-node cameras,
// zooms, non-16:9 and non-square-pixel comps, a camera parented to a null,
// auto-orient along the path, 3D layers with anchor points, orientations and
// X/Y/Z rotations, and 3D pre-comps. Next to t17.aep it writes
// t17.ae-points.json: where AE's toComp() puts each 3D layer's corners and
// anchor point (comp pixels, through the active camera) at 0 s and 1.5 s.
(function () {
    // Output goes to the system temp folder; gzip -9 -n t17.aep and copy
    // t17.ae-points.json from there into this folder.
    var out = new Folder(Folder.temp.fsName + "/bae-aep-fixtures");
    out.create();
    var dir = out.fsName + "/";
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    var proj = app.project;
    var TIMES = [0, 1.5];

    function solid(comp, name, color, w, h, props) {
        var l = comp.layers.addSolid(color, name, w, h, comp.pixelAspect);
        l.threeDLayer = true;
        for (var k in props) {
            l.property("ADBE Transform Group").property(k).setValue(props[k]);
        }
        return l;
    }

    // Two-node camera, 1920 x 1080, zoom 1500, animated position.
    var a = proj.items.addComp("Two Node", 1920, 1080, 1, 5, 30);
    solid(a, "Plain", [1, 0, 0], 400, 300, {});
    solid(a, "Anchored", [0, 1, 0], 300, 300, {
        "ADBE Position": [400, 300, 500],
        "ADBE Anchor Point": [50, 100, 0],
        "ADBE Orientation": [30, 45, 0]
    });
    solid(a, "Rotated", [0, 0, 1], 200, 400, {
        "ADBE Position": [1500, 800, -300],
        "ADBE Rotate X": 20,
        "ADBE Rotate Y": -35,
        "ADBE Rotate Z": 15
    });
    solid(a, "Both", [1, 1, 0], 250, 150, {
        "ADBE Position": [700, 700, 200],
        "ADBE Orientation": [0, 60, 20],
        "ADBE Rotate X": -25,
        "ADBE Rotate Z": 40,
        "ADBE Scale": [150, 80, 100]
    });
    var parent = a.layers.addNull();
    parent.name = "Parent Null";
    parent.threeDLayer = true;
    parent.position.setValue([1200, 400, 100]);
    parent.property("ADBE Transform Group").property("ADBE Rotate Y").setValue(30);
    parent.property("ADBE Transform Group").property("ADBE Orientation").setValue([15, 0, 0]);
    var child = solid(a, "Child", [1, 0, 1], 160, 160, {});
    child.parent = parent;
    child.position.setValue([100, 50, -200]);
    var pre = proj.items.addComp("Inner", 800, 600, 1, 5, 30);
    pre.layers.addSolid([0, 1, 1], "Inner Solid", 800, 600, 1);
    var preLayer = a.layers.add(pre);
    preLayer.name = "Pre 3D";
    preLayer.threeDLayer = true;
    preLayer.position.setValue([960, 540, 300]);
    preLayer.property("ADBE Transform Group").property("ADBE Rotate Y").setValue(30);
    var collapsed = a.layers.add(pre);
    collapsed.name = "Pre Collapsed";
    collapsed.threeDLayer = true;
    collapsed.collapseTransformation = true;
    collapsed.position.setValue([600, 500, -100]);
    collapsed.property("ADBE Transform Group").property("ADBE Rotate X").setValue(-20);
    var camA = a.layers.addCamera("Camera A", [960, 540]);
    camA.property("ADBE Camera Options Group").property("ADBE Camera Zoom").setValue(1500);
    camA.position.setValueAtTime(0, [700, 300, -1800]);
    camA.position.setValueAtTime(3, [1100, 500, -1500]);
    camA.pointOfInterest.setValue([1000, 600, 200]);

    // One-node camera, square comp, orientation and rotation.
    var b = proj.items.addComp("One Node Square", 1000, 1000, 1, 5, 25);
    solid(b, "Front", [1, 0, 0], 300, 300, {"ADBE Position": [500, 500, 0]});
    solid(b, "Side", [0, 1, 0], 300, 200, {
        "ADBE Position": [250, 650, 300],
        "ADBE Rotate Y": 70
    });
    solid(b, "Back", [0, 0, 1], 500, 500, {
        "ADBE Position": [700, 300, 900],
        "ADBE Orientation": [10, 0, 30]
    });
    var camB = b.layers.addCamera("Camera B", [500, 500]);
    camB.autoOrient = AutoOrientType.NO_AUTO_ORIENT;
    camB.property("ADBE Camera Options Group").property("ADBE Camera Zoom").setValue(700);
    camB.position.setValue([450, 520, -900]);
    camB.property("ADBE Transform Group").property("ADBE Orientation").setValue([8, 12, 0]);
    camB.property("ADBE Transform Group").property("ADBE Rotate Z").setValueAtTime(0, 0);
    camB.property("ADBE Transform Group").property("ADBE Rotate Z").setValueAtTime(3, 10);

    // A two-node camera parented to a rotated null, portrait comp.
    var c = proj.items.addComp("Parented Portrait", 1080, 1920, 1, 5, 24);
    solid(c, "Card 1", [1, 0, 0], 600, 400, {"ADBE Position": [540, 900, 0]});
    solid(c, "Card 2", [0, 1, 0], 300, 300, {
        "ADBE Position": [300, 1400, 400],
        "ADBE Rotate X": 45
    });
    var rig = c.layers.addNull();
    rig.name = "Rig";
    rig.threeDLayer = true;
    rig.position.setValue([540, 960, 0]);
    rig.property("ADBE Transform Group").property("ADBE Rotate Y").setValueAtTime(0, 0);
    rig.property("ADBE Transform Group").property("ADBE Rotate Y").setValueAtTime(3, 40);
    rig.property("ADBE Transform Group").property("ADBE Orientation").setValue([0, 0, 10]);
    var camC = c.layers.addCamera("Camera C", [540, 960]);
    camC.parent = rig;
    camC.position.setValue([0, -100, -1600]);
    camC.pointOfInterest.setValue([0, 0, 0]);

    // One-node camera oriented along its path.
    var d = proj.items.addComp("Along Path", 1280, 720, 1, 5, 30);
    solid(d, "Wall", [1, 0, 0], 800, 500, {"ADBE Position": [640, 360, 400]});
    solid(d, "Floor", [0, 1, 0], 800, 800, {
        "ADBE Position": [640, 600, 300],
        "ADBE Orientation": [90, 0, 0]
    });
    var camD = d.layers.addCamera("Camera D", [640, 360]);
    camD.autoOrient = AutoOrientType.ALONG_PATH;
    camD.position.setValueAtTime(0, [300, 360, -900]);
    camD.position.setValueAtTime(3, [900, 300, -400]);

    // No camera layer: the default camera, non-square pixels.
    var e = proj.items.addComp("Default HDV", 1440, 1080, 4 / 3, 5, 25);
    solid(e, "Near", [1, 0, 0], 400, 400, {"ADBE Position": [500, 400, -300]});
    solid(e, "Far", [0, 1, 0], 400, 400, {
        "ADBE Position": [900, 600, 800],
        "ADBE Rotate Y": 30
    });
    // Square pixels in the 4:3 comp: narrower than they are tall.
    var sq = e.layers.addSolid([0, 0, 1], "Square Pixels", 300, 300, 1);
    sq.threeDLayer = true;
    sq.position.setValue([1100, 300, 200]);
    sq.property("ADBE Transform Group").property("ADBE Rotate X").setValue(25);

    // Wide angle, cinemascope.
    var f = proj.items.addComp("Wide Scope", 2048, 858, 1, 5, 24);
    solid(f, "Mid", [1, 0, 0], 500, 300, {"ADBE Position": [1024, 429, 0]});
    solid(f, "Off", [0, 1, 0], 300, 300, {
        "ADBE Position": [300, 200, 600],
        "ADBE Orientation": [0, -40, 0]
    });
    var camF = f.layers.addCamera("Camera F", [1024, 429]);
    camF.property("ADBE Camera Options Group").property("ADBE Camera Zoom").setValue(600);
    camF.position.setValue([1024, 429, -600]);
    camF.pointOfInterest.setValue([900, 500, 0]);

    // Where toComp() puts each 3D layer's corners and anchor point.
    function num(v) {
        return Math.round(v * 10000) / 10000;
    }
    var comps = [a, b, c, d, e, f];
    var json = [];
    for (var ci = 0; ci < comps.length; ci++) {
        var comp = comps[ci];
        var probe = comp.layers.addNull();
        probe.name = "probe";
        var ctl = probe.property("ADBE Effect Parade").addProperty("ADBE Point3D Control");
        var point = ctl.property(1);
        var layers = [];
        for (var li = 1; li <= comp.numLayers; li++) {
            var l = comp.layer(li);
            if (l === probe || !l.threeDLayer || l.nullLayer || !l.source) continue;
            var w = l.source.width, h = l.source.height;
            var at = [[0, 0, 0], [w, 0, 0], [w, h, 0], [0, h, 0], "anchor"];
            var times = [];
            for (var ti = 0; ti < TIMES.length; ti++) {
                var pts = [];
                for (var pi = 0; pi < at.length; pi++) {
                    var L = "thisComp.layer(\"" + l.name + "\")";
                    var p = at[pi] === "anchor" ? L + ".transform.anchorPoint" : "[" + at[pi].join(",") + "]";
                    point.expression = L + ".toComp(" + p + ")";
                    var v = point.valueAtTime(TIMES[ti], false);
                    pts.push("[" + num(v[0]) + "," + num(v[1]) + "]");
                }
                times.push("\"" + TIMES[ti] + "\": [" + pts.join(", ") + "]");
            }
            layers.push("    \"" + l.name + "\": {" + times.join(", ") + "}");
        }
        probe.remove();
        json.push("  \"" + comp.name + "\": {\n" + layers.join(",\n") + "\n  }");
    }
    var jf = new File(dir + "t17.ae-points.json");
    jf.encoding = "UTF-8";
    jf.open("w");
    jf.write("{\n" + json.join(",\n") + "\n}\n");
    jf.close();
    proj.save(new File(dir + "t17.aep"));
    return "ok";
})();

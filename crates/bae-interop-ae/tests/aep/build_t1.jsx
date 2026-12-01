// Run with `tools/ae/aectl run crates/bae-interop-ae/tests/aep/build_t1.jsx`
// (AE 26). It saves the project as .aep and exports it with
// bridges/ae/bae-export.jsx, the ground truth for tests/aep.rs.
// Test project T1 for the .aep reader: folders, still footage, pre-comps,
// eased and spatial keys, switches, separated dimensions.
(function () {
    // Output goes to the system temp folder; gzip -9 tN.aep and
    // tN.bae-interchange.json from there into this folder.
    var here = new File($.fileName).parent;
    var out = new Folder(Folder.temp.fsName + "/bae-aep-fixtures");
    out.create();
    var dir = out.fsName + "/";
    var repo = here.parent.parent.parent.parent;
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    var proj = app.project;
    var top = proj.items.addFolder("Top Folder");
    var inner = proj.items.addFolder("Inner");
    inner.parentFolder = top;
    // A 64x48 PNG for the footage item.
    var hex = "89504e470d0a1a0a0000000d49484452000000400000003008020000002e29eb480000006549444154789cedcf5109002014c0c017c210f64f612c43f871088305b8cdd9ebeb860b1ad08206b4a0012d68400b1ad08206b4a0012d68400b1ad08206b4a0012d68400b1ad08206b4a0012d68400b1ad08206b4a0012d68400b1ad08206b4a0012d78ec02013630b597d0f73e0000000049454e44ae426082";
    var png = new File(dir + "tile.png");
    png.encoding = "BINARY";
    png.open("w");
    for (var b = 0; b < hex.length; b += 2) png.write(String.fromCharCode(parseInt(hex.substr(b, 2), 16)));
    png.close();
    var tile = proj.importFile(new ImportOptions(new File(dir + "tile.png")));
    tile.parentFolder = inner;

    var main = proj.items.addComp("Main Comp", 1920, 1080, 1, 10, 29.97);
    main.parentFolder = top;
    main.bgColor = [0.1, 0.2, 0.3];
    main.workAreaStart = 1;
    main.workAreaDuration = 4;
    main.motionBlur = true;
    main.label = 9;

    var pre = proj.items.addComp("Pre comp", 640, 360, 1, 5, 25);
    pre.parentFolder = inner;
    var preSolid = pre.layers.addSolid([0, 1, 0], "Green Solid", 640, 360, 1, 5);
    preSolid.opacity.setValue(80);

    // Layers, bottom first (the last added is layer 1).
    var precompLayer = main.layers.add(pre);
    precompLayer.startTime = 1;
    precompLayer.stretch = 200;
    precompLayer.inPoint = 1.5;
    precompLayer.outPoint = 8;
    precompLayer.blendingMode = BlendingMode.MULTIPLY;

    var tileLayer = main.layers.add(tile);
    tileLayer.position.setValue([300, 200]);
    tileLayer.scale.setValue([150, 75]);
    tileLayer.label = 3;

    var red = main.layers.addSolid([1, 0, 0], "Red Solid", 400, 300, 1, 10);
    red.threeDLayer = true;
    red.position.setValue([960, 540, 100]);
    red.orientation.setValue([10, 20, 30]);
    red.shy = true;
    red.blendingMode = BlendingMode.SCREEN;
    red.trackMatteType = TrackMatteType.ALPHA;

    var matte = main.layers.addSolid([1, 1, 1], "Matte", 200, 200, 1, 10);

    var nul = main.layers.addNull(10);
    nul.name = "Controller";
    nul.position.setValue([100, 100]);

    var shape = main.layers.addShape();
    shape.name = "Box";
    var g = shape.property("ADBE Root Vectors Group").addProperty("ADBE Vector Group");
    var rect = g.property("ADBE Vectors Group").addProperty("ADBE Vector Shape - Rect");
    rect.property("ADBE Vector Rect Size").setValue([200, 120]);
    var fill = g.property("ADBE Vectors Group").addProperty("ADBE Vector Graphic - Fill");
    fill.property("ADBE Vector Fill Color").setValue([0.2, 0.6, 1]);
    shape.parent = nul;
    // Position: three keys, eased, a spatial curve, a hold at the end.
    var p = shape.property("ADBE Transform Group").property("ADBE Position");
    p.setValueAtTime(0, [200, 540]);
    p.setValueAtTime(30 / 29.97, [960, 300]);
    p.setValueAtTime(60 / 29.97, [1720, 540]);
    p.setSpatialTangentsAtKey(2, [-100, 0, 0], [100, 0, 0]);
    var ease = new KeyframeEase(0, 75);
    p.setTemporalEaseAtKey(1, [ease], [ease]);
    p.setInterpolationTypeAtKey(3, KeyframeInterpolationType.HOLD, KeyframeInterpolationType.HOLD);
    p.setRovingAtKey(2, true);
    // Scale: two keys, linear.
    var s = shape.property("ADBE Transform Group").property("ADBE Scale");
    s.setValueAtTime(0, [100, 100]);
    s.setValueAtTime(15 / 29.97, [160, 80]);
    s.setInterpolationTypeAtKey(1, KeyframeInterpolationType.LINEAR, KeyframeInterpolationType.LINEAR);
    s.setInterpolationTypeAtKey(2, KeyframeInterpolationType.LINEAR, KeyframeInterpolationType.LINEAR);
    // Rotation and opacity: keys with ease, one with label.
    var r = shape.property("ADBE Transform Group").property("ADBE Rotate Z");
    r.setValueAtTime(1, 0);
    r.setValueAtTime(3, 270);
    r.setTemporalEaseAtKey(2, [new KeyframeEase(0, 50)], [new KeyframeEase(0, 20)]);
    r.setLabelAtKey(1, 4);
    var o = shape.property("ADBE Transform Group").property("ADBE Opacity");
    o.setValueAtTime(0, 0);
    o.setValueAtTime(1, 100);

    var text = main.layers.addText("Hello BAE");
    text.name = "Title";
    text.locked = false;
    text.position.setValue([960, 900]);
    text.enabled = true;
    text.solo = false;

    var cam = main.layers.addCamera("Camera 1", [960, 540]);
    var light = main.layers.addLight("Light 1", [960, 540]);
    light.lightType = LightType.POINT;

    // A second comp at 25 fps with a separated-dimension position.
    var side = proj.items.addComp("Side 25", 1280, 720, 1, 4, 25);
    var dot = side.layers.addSolid([1, 1, 0], "Dot", 50, 50, 1, 4);
    dot.position.dimensionsSeparated = true;
    var px = dot.property("ADBE Transform Group").property("ADBE Position_0");
    px.setValueAtTime(0, 100);
    px.setValueAtTime(2, 1100);
    dot.inPoint = 0.4;
    dot.outPoint = 3.2;
    dot.label = 12;

    proj.save(new File(dir + "t1.aep"));
    BAE_EXPORT_OPTIONS = {outputPath: dir + "t1.bae-interchange.json", pretty: true};
    $.evalFile(repo.fsName + "/bridges/ae/bae-export.jsx");
    return dir + " done " + proj.numItems;
})();

// Run with `tools/ae/aectl run crates/bae-interop-ae/tests/aep/build_t9.jsx`
// (AE 26). It saves the project as .aep and exports it with
// bridges/ae/bae-export.jsx, the ground truth for tests/aep.rs.
// Test project T9 for the .aep reader: markers, time remapping, camera and
// light options.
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
    var inner = proj.items.addComp("Inner", 320, 180, 1, 6, 30);
    inner.layers.addSolid([1, 0, 0], "red", 320, 180, 1, 6);
    var comp = proj.items.addComp("Main", 1280, 720, 1, 8, 30);
    // Comp markers.
    var cm = new MarkerValue("Intro");
    cm.duration = 1.5;
    cm.label = 3;
    comp.markerProperty.setValueAtTime(0.5, cm);
    comp.markerProperty.setValueAtTime(4, new MarkerValue("Outro"));
    var pm = new MarkerValue("Protected");
    pm.protectedRegion = true;
    pm.eventCuePoint = false;
    pm.duration = 1;
    comp.markerProperty.setValueAtTime(6, pm);
    // Layer markers with fields, on a layer that starts later.
    var pre = comp.layers.add(inner);
    pre.name = "remapped";
    pre.startTime = 1;
    var m1 = new MarkerValue("Hit");
    m1.chapter = "Chapter 1";
    m1.url = "https://example.com";
    m1.frameTarget = "_blank";
    m1.cuePointName = "cue";
    m1.duration = 0.5;
    m1.label = 5;
    pre.property("ADBE Marker").setValueAtTime(2, m1);
    pre.property("ADBE Marker").setValueAtTime(3, new MarkerValue(""));
    var pv = new MarkerValue("With params");
    pv.eventCuePoint = false;
    pv.setParameters({"speed": "fast", "n": "2"});
    pre.property("ADBE Marker").setValueAtTime(4, pv);
    // Time remapping with keys.
    pre.timeRemapEnabled = true;
    var tr = pre.property("ADBE Time Remapping");
    tr.setValueAtTime(1, 0);
    tr.setValueAtTime(5, 4);
    tr.setValueAtTime(3, 1);
    // A two-node camera with depth of field; a one-node camera.
    var cam = comp.layers.addCamera("Cam DOF", [640, 360]);
    cam.autoOrient = AutoOrientType.CAMERA_OR_POINT_OF_INTEREST;
    var co = cam.property("ADBE Camera Options Group");
    co.property("ADBE Camera Zoom").setValue(1500);
    co.property("ADBE Camera Depth of Field").setValue(1);
    co.property("ADBE Camera Focus Distance").setValueAtTime(0, 800);
    co.property("ADBE Camera Focus Distance").setValueAtTime(2, 1200);
    co.property("ADBE Camera Aperture").setValue(40);
    co.property("ADBE Camera Blur Level").setValue(150);
    co.property("ADBE Iris Shape").setValue(4);
    co.property("ADBE Iris Rotation").setValue(30);
    var one = comp.layers.addCamera("Cam One", [640, 360]);
    one.autoOrient = AutoOrientType.NO_AUTO_ORIENT;
    // A spot light with options.
    var light = comp.layers.addLight("Spot", [640, 360]);
    light.lightType = LightType.SPOT;
    var lo = light.property("ADBE Light Options Group");
    lo.property("ADBE Light Intensity").setValue(150);
    lo.property("ADBE Light Color").setValue([1, 0.8, 0.5, 1]);
    lo.property("ADBE Light Cone Angle").setValue(60);
    lo.property("ADBE Light Cone Feather 2").setValue(30);
    lo.property("ADBE Light Falloff Type").setValue(2);
    lo.property("ADBE Light Falloff Start").setValue(100);
    lo.property("ADBE Light Falloff Distance").setValue(400);
    lo.property("ADBE Casts Shadows").setValue(1);
    lo.property("ADBE Light Shadow Darkness").setValue(60);
    lo.property("ADBE Light Shadow Diffusion").setValue(20);
    proj.save(new File(dir + "t9.aep"));
    BAE_EXPORT_OPTIONS = {outputPath: dir + "t9.bae-interchange.json", pretty: true};
    $.evalFile(repo.fsName + "/bridges/ae/bae-export.jsx");
    return dir + " done";
})();

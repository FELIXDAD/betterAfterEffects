// Run with `tools/ae/aectl run crates/bae-interop-ae/tests/aep/build_t22.jsx`
// (AE 26), then gzip -9 -n t22.aep into this folder.
// Test project T22 for the .aep writer: cameras (one-node and two-node,
// zoom keyed, depth of field and iris set) and lights (parallel, spot,
// point and ambient; intensity, color, cone, falloff and shadows set, some
// keyed), and a 3D solid they light, in a Classic 3D comp; comps with the
// Advanced 3D and Cinema 4D renderers.
(function () {
    var out = new Folder(Folder.temp.fsName + "/bae-aep-fixtures");
    out.create();
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    var c = app.project.items.addComp("cams", 640, 360, 1, 3, 30);
    // Classic 3D (the default; its file name is "ADBE Escher").
    c.renderer = "ADBE Advanced 3d";

    var floor = c.layers.addSolid([0.5, 0.5, 0.5], "Floor", 640, 360, 1);
    floor.threeDLayer = true;

    // One-node camera: no point of interest, zoom keyed, every depth of
    // field and iris setting changed.
    var one = c.layers.addCamera("One", [320, 180]);
    one.autoOrient = AutoOrientType.NO_AUTO_ORIENT;
    var t1 = one.property("ADBE Transform Group");
    t1.property("ADBE Position").setValue([300, 160, -700]);
    t1.property("ADBE Orientation").setValue([10, 20, 0]);
    t1.property("ADBE Rotate Z").setValue(15);
    var o1 = one.property("ADBE Camera Options Group");
    o1.property("ADBE Camera Zoom").setValueAtTime(0, 800);
    o1.property("ADBE Camera Zoom").setValueAtTime(2, 1200);
    o1.property("ADBE Camera Depth of Field").setValue(1);
    o1.property("ADBE Camera Focus Distance").setValue(900);
    o1.property("ADBE Camera Aperture").setValue(50);
    o1.property("ADBE Camera Blur Level").setValue(120);
    o1.property("ADBE Iris Shape").setValue(4);
    o1.property("ADBE Iris Rotation").setValue(30);
    o1.property("ADBE Iris Roundness").setValue(20);
    o1.property("ADBE Iris Aspect Ratio").setValue(1.5);
    o1.property("ADBE Iris Diffraction Fringe").setValue(50);
    o1.property("ADBE Iris Highlight Gain").setValue(10);
    o1.property("ADBE Iris Highlight Threshold").setValue(0.8);
    o1.property("ADBE Iris Hightlight Saturation").setValue(50);

    // Two-node camera: point of interest (its "ADBE Anchor Point") moved,
    // position keyed.
    var two = c.layers.addCamera("Two", [320, 180]);
    var t2 = two.property("ADBE Transform Group");
    t2.property("ADBE Anchor Point").setValue([340, 200, 50]);
    t2.property("ADBE Position").setValueAtTime(0, [320, 180, -900]);
    t2.property("ADBE Position").setValueAtTime(1, [100, 120, -600]);
    two.enabled = false;

    function light(name, type) {
        var l = c.layers.addLight(name, [320, 180]);
        l.lightType = type;
        return l;
    }
    var par = light("Par", LightType.PARALLEL);
    var lo = par.property("ADBE Light Options Group");
    lo.property("ADBE Light Intensity").setValue(80);
    lo.property("ADBE Light Color").setValue([1, 0.8, 0.6]);
    lo.property("ADBE Casts Shadows").setValue(1);
    lo.property("ADBE Light Shadow Darkness").setValue(60);

    var spot = light("Spot", LightType.SPOT);
    var so = spot.property("ADBE Light Options Group");
    so.property("ADBE Light Intensity").setValueAtTime(0, 50);
    so.property("ADBE Light Intensity").setValueAtTime(2, 150);
    so.property("ADBE Light Cone Angle").setValue(60);
    so.property("ADBE Light Cone Feather 2").setValue(30);
    so.property("ADBE Light Falloff Type").setValue(2);
    so.property("ADBE Light Falloff Start").setValue(300);
    so.property("ADBE Light Falloff Distance").setValue(400);
    // Diffusion is hidden on parallel lights.
    so.property("ADBE Casts Shadows").setValue(1);
    so.property("ADBE Light Shadow Diffusion").setValue(10);
    spot.property("ADBE Transform Group").property("ADBE Anchor Point").setValue([200, 100, 0]);

    var point = light("Point", LightType.POINT);
    point.property("ADBE Light Options Group").property("ADBE Light Color").setValue([0.2, 0.4, 1]);
    point.property("ADBE Transform Group").property("ADBE Position").setValue([500, 80, -200]);

    var amb = light("Amb", LightType.AMBIENT);
    amb.property("ADBE Light Options Group").property("ADBE Light Intensity").setValue(50);

    // The other renderers, each with a camera.
    var adv = app.project.items.addComp("adv", 320, 180, 1, 1, 30);
    adv.renderer = "ADBE Calder";
    adv.layers.addCamera("AdvCam", [160, 90]);
    var c4d = app.project.items.addComp("c4d", 320, 180, 1, 1, 30);
    c4d.renderer = "ADBE Ernst";
    c4d.layers.addCamera("C4dCam", [160, 90]);

    app.project.save(new File(out.fsName + "/t22.aep"));
    return out.fsName + "/t22.aep";
})();

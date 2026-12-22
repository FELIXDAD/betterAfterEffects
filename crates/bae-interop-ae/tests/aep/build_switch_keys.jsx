// Run with `tools/ae/aectl run crates/bae-interop-ae/tests/aep/build_switch_keys.jsx`
// (AE 26), then gzip -9 -n <Folder.temp>/bae-aep-fixtures/switch_keys.aep
// into this folder. The script's value is each property's value at 0.5 s and
// 1.5 s as AE reads it (the test's expected values).
// Test project: switches, menus and whole numbers with keyframes at 0 s and
// 1 s, in comp "Switches": a camera's Depth of Field and Iris Shape, a
// light's Falloff, text path options, a Range Selector's Mode and Random
// Seed, a Wiggly Selector's Mode, Lock Dimensions and Random Seed.
(function () {
    var out = new Folder(Folder.temp.fsName + "/bae-aep-fixtures");
    out.create();
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    var comp = app.project.items.addComp("Switches", 640, 360, 1, 4, 25), rows = [];
    function key(p, a, b) {
        p.setValueAtTime(0, a);
        p.setValueAtTime(1, b);
        rows.push(p.matchName + ": " + p.valueAtTime(0.5, false) + ", " + p.valueAtTime(1.5, false));
    }
    var camera = comp.layers.addCamera("camera", [320, 180]).property("ADBE Camera Options Group");
    key(camera.property("ADBE Camera Depth of Field"), 0, 1);
    key(camera.property("ADBE Iris Shape"), 1, 5);
    var light = comp.layers.addLight("light", [320, 180]);
    light.lightType = LightType.POINT;
    key(light.property("ADBE Light Options Group").property("ADBE Light Falloff Type"), 1, 3);
    var text = comp.layers.addText("Switches"), props = text.property("ADBE Text Properties");
    text.name = "text";
    var mask = text.property("ADBE Mask Parade").addProperty("ADBE Mask Atom"), path = new Shape();
    path.vertices = [[0, 0], [300, 40]];
    path.closed = false;
    mask.property("ADBE Mask Shape").setValue(path);
    var options = props.property("ADBE Text Path Options");
    options.property("ADBE Text Path").setValue(1);
    key(options.property("ADBE Text Reverse Path"), 0, 1);
    key(options.property("ADBE Text Perpendicular To Path"), 1, 0);
    key(options.property("ADBE Text Force Align Path"), 0, 1);
    var animator = props.property("ADBE Text Animators").addProperty("ADBE Text Animator");
    animator.property("ADBE Text Animator Properties").addProperty("ADBE Text Position 3D").setValue([0, 20, 0]);
    var range = animator.property("ADBE Text Selectors").addProperty("ADBE Text Selector").property("ADBE Text Range Advanced");
    range.property("ADBE Text Randomize Order").setValue(1);
    key(range.property("ADBE Text Selector Mode"), 1, 2);
    key(range.property("ADBE Text Random Seed"), 3, 8);
    var wiggly = animator.property("ADBE Text Selectors").addProperty("ADBE Text Wiggly Selector");
    key(wiggly.property("ADBE Text Selector Mode"), 3, 6);
    key(wiggly.property("ADBE Text Wiggly Lock Dim"), 0, 1);
    key(wiggly.property("ADBE Text Wiggly Random Seed"), 2, 7);
    app.project.save(new File(out.fsName + "/switch_keys.aep"));
    return out.fsName + "\n" + rows.join("\n");
}());

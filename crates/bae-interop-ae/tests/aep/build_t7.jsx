// Run with `tools/ae/aectl run crates/bae-interop-ae/tests/aep/build_t7.jsx`
// (AE 26). It saves the project as .aep and exports it with
// bridges/ae/bae-export.jsx, the ground truth for tests/aep.rs.
// Test project T7 for the .aep reader: text animators (properties, range,
// wiggly and expression selectors, keys).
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
    var comp = proj.items.addComp("Animators", 1280, 720, 1, 4, 30);
    var l = comp.layers.addText("Animated text");
    l.name = "animated";
    var animators = l.property("ADBE Text Properties").property("ADBE Text Animators");
    // 1: position, opacity, fill color; a range selector with keyed offset.
    var a1 = animators.addProperty("ADBE Text Animator");
    a1.name = "Fly in";
    var p1 = a1.property("ADBE Text Animator Properties");
    p1.addProperty("ADBE Text Position 3D").setValue([0, -50, 0]);
    p1.addProperty("ADBE Text Opacity").setValue(0);
    p1.addProperty("ADBE Text Fill Color").setValue([1, 0.5, 0, 1]);
    var r = a1.property("ADBE Text Selectors").addProperty("ADBE Text Selector");
    r.property("ADBE Text Percent Start").setValue(10);
    r.property("ADBE Text Percent End").setValue(90);
    r.property("ADBE Text Percent Offset").setValueAtTime(0, -100);
    r.property("ADBE Text Percent Offset").setValueAtTime(2, 100);
    var adv = r.property("ADBE Text Range Advanced");
    adv.property("ADBE Text Range Units").setValue(2);
    adv.property("ADBE Text Range Type2").setValue(3);
    adv.property("ADBE Text Selector Mode").setValue(2);
    adv.property("ADBE Text Selector Max Amount").setValue(80);
    // Smoothness shows only for the Square shape: set it first.
    adv.property("ADBE Text Selector Smoothness").setValue(50);
    adv.property("ADBE Text Levels Max Ease").setValue(25);
    adv.property("ADBE Text Levels Min Ease").setValue(-10);
    adv.property("ADBE Text Range Shape").setValue(3);
    adv.property("ADBE Text Randomize Order").setValue(1);
    adv.property("ADBE Text Random Seed").setValue(7);
    // 2: scale, rotation, tracking; wiggly and expression selectors.
    var a2 = animators.addProperty("ADBE Text Animator");
    var p2 = a2.property("ADBE Text Animator Properties");
    p2.addProperty("ADBE Text Scale 3D").setValue([150, 150, 100]);
    p2.addProperty("ADBE Text Rotation").setValue(15);
    p2.addProperty("ADBE Text Tracking Amount").setValue(20);
    var w = a2.property("ADBE Text Selectors").addProperty("ADBE Text Wiggly Selector");
    w.property("ADBE Text Wiggly Max Amount").setValue(60);
    w.property("ADBE Text Temporal Freq").setValue(3);
    var e = a2.property("ADBE Text Selectors").addProperty("ADBE Text Expressible Selector");
    e.property("ADBE Text Expressible Amount").expression = "textIndex * 10";
    // 3: blur and skew, no selector.
    var a3 = animators.addProperty("ADBE Text Animator");
    var p3 = a3.property("ADBE Text Animator Properties");
    p3.addProperty("ADBE Text Blur").setValue([4, 2]);
    p3.addProperty("ADBE Text Skew").setValue(12);
    proj.save(new File(dir + "t7.aep"));
    BAE_EXPORT_OPTIONS = {outputPath: dir + "t7.bae-interchange.json", pretty: true};
    $.evalFile(repo.fsName + "/bridges/ae/bae-export.jsx");
    return dir + " done";
})();

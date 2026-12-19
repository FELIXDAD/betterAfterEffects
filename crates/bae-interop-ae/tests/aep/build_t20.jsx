// Run with `tools/ae/aectl run crates/bae-interop-ae/tests/aep/build_t20.jsx`
// (AE 26), then gzip -9 -n t20.aep into this folder.
// Test project T20 for the .aep reader and writer (#1058): text animator
// properties added at the values of properties nobody added (AE shows them,
// `tdsb` bit 1 clear), and a Range Selector in Units: Index. AE keeps one
// range: switching Units converts it (20–80 % offset 10 % of "Hello" became
// Index 1–4 offset 0.5) and the file holds the other units' properties at
// their defaults (Percent 0, 100, 0).
(function () {
    var out = new Folder(Folder.temp.fsName + "/bae-aep-fixtures");
    out.create();
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    var c = app.project.items.addComp("anim", 640, 360, 1, 2, 30);
    var tx = c.layers.addText("Hello");
    tx.name = "Tx";
    var animators = tx.property("ADBE Text Properties").property("ADBE Text Animators");
    // Animator 1: Fill Hue 0°, Line Anchor 0 % (added at 50 %), Position 0,0,
    // Tracking 0 (each AE's value for a property nobody added) and Opacity 50 %.
    var a1 = animators.addProperty("ADBE Text Animator");
    a1.name = "Defaults";
    var p1 = a1.property("ADBE Text Animator Properties");
    p1.addProperty("ADBE Text Fill Hue");
    p1.addProperty("ADBE Text Line Anchor").setValue(0);
    p1.addProperty("ADBE Text Position 3D");
    p1.addProperty("ADBE Text Tracking Amount");
    p1.addProperty("ADBE Text Opacity").setValue(50);
    // Animator 2: a Range Selector 20–80 % offset 10 %, then Units: Index
    // with characters 1–3, offset 1 (named: AE names it in its UI language).
    var a2 = animators.addProperty("ADBE Text Animator");
    a2.name = "Index";
    a2.property("ADBE Text Animator Properties").addProperty("ADBE Text Opacity").setValue(0);
    var sel = a2.property("ADBE Text Selectors").addProperty("ADBE Text Selector");
    sel.name = "Range";
    sel.property("ADBE Text Percent Start").setValue(20);
    sel.property("ADBE Text Percent End").setValue(80);
    sel.property("ADBE Text Percent Offset").setValue(10);
    sel.property("ADBE Text Range Advanced").property("ADBE Text Range Units").setValue(2);
    sel.property("ADBE Text Index Start").setValue(1);
    sel.property("ADBE Text Index End").setValue(3);
    sel.property("ADBE Text Index Offset").setValue(1);
    app.project.save(new File(out.fsName + "/t20.aep"));
    return out.fsName + "/t20.aep";
})();

// Run with `tools/ae/aectl run crates/bae-interop-ae/tests/aep/build_t32.jsx`
// (AE 26), then gzip -9 -n <Folder.temp>/bae-aep-fixtures/t32.aep into
// this folder.
// Test project T32 for the .aep reader: Essential Graphics properties of
// text animators. Comp "Ticker" has a text layer "Ruler" with three
// animators, "Fade", "Slide" and "On", each with one range selector renamed
// "Range" (Fade and On animate opacity, Slide position). The comp publishes
//   "Offset": the Offset of On's selector (the third animator's), and
//   "Slide Position": Slide's Position (an animator property).
// Comp "Main" has the template as layer "instance" with its own values:
// Offset 25 %, Slide Position (0, 10, 0). The return value lists the
// instance's Essential Properties as AE reads them back.
(function () {
    var out = new Folder(Folder.temp.fsName + "/bae-aep-fixtures");
    out.create();
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    var proj = app.project;
    var tpl = proj.items.addComp("Ticker", 400, 100, 1, 4, 24);
    var txt = tpl.layers.addText("RULER");
    txt.name = "Ruler";
    // Adding a property can invalidate references to its siblings: look
    // each animator up again.
    function animators() {
        return txt.property("ADBE Text Properties").property("ADBE Text Animators");
    }
    function animator(i) {
        return animators().property(i);
    }
    var names = ["Fade", "Slide", "On"];
    for (var i = 0; i < names.length; i++) {
        animators().addProperty("ADBE Text Animator").name = names[i];
    }
    for (var i = 1; i <= names.length; i++) {
        animator(i).property("ADBE Text Selectors").addProperty("ADBE Text Selector").name = "Range";
        animator(i).property("ADBE Text Animator Properties")
            .addProperty(i == 2 ? "ADBE Text Position 3D" : "ADBE Text Opacity");
    }
    animator(1).property("ADBE Text Animator Properties").property("ADBE Text Opacity").setValue(0);
    animator(2).property("ADBE Text Animator Properties").property("ADBE Text Position 3D").setValue([0, 30, 0]);
    animator(3).property("ADBE Text Animator Properties").property("ADBE Text Opacity").setValue(0);
    animator(3).property("ADBE Text Selectors").property(1).property("ADBE Text Percent Offset")
        .addToMotionGraphicsTemplateAs(tpl, "Offset");
    animator(2).property("ADBE Text Animator Properties").property("ADBE Text Position 3D")
        .addToMotionGraphicsTemplateAs(tpl, "Slide Position");
    var main = proj.items.addComp("Main", 400, 100, 1, 4, 24);
    var inst = main.layers.add(tpl);
    inst.name = "instance";
    var ep = inst.essentialProperty;
    for (var k = 1; k <= ep.numProperties; k++) {
        if (ep.property(k).name == "Offset") ep.property(k).setValue(25);
        if (ep.property(k).name == "Slide Position") ep.property(k).setValue([0, 10, 0]);
    }
    var notes = [];
    ep = inst.essentialProperty;
    for (var k = 1; k <= ep.numProperties; k++) {
        notes.push(ep.property(k).name + " = " + ep.property(k).value.toString());
    }
    proj.save(new File(out.fsName + "/t32.aep"));
    return notes.join("; ");
})();

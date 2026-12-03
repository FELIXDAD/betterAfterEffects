// Run with `tools/ae/aectl run crates/bae-interop-ae/tests/aep/build_t13.jsx`
// (AE 26). It saves the project as .aep and exports it with
// bridges/ae/bae-export.jsx, the ground truth for tests/aep.rs.
// Test project T13 for the .aep reader: Essential Graphics. A template comp
// publishes four properties (a position, an effect color, an opacity, the
// source text); two pre-comp layers give them their own values (static,
// keyed, an expression, a text).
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
    var tpl = proj.items.addComp("Template", 640, 360, 1, 4, 30);
    var txt = tpl.layers.addText("Hello");
    txt.name = "title";
    var bg = tpl.layers.addSolid([0.2, 0.3, 0.8], "bg", 640, 360, 1, 4);
    var fill = bg.property("ADBE Effect Parade").addProperty("ADBE Fill");
    txt.property("ADBE Text Properties").property("ADBE Text Document").addToMotionGraphicsTemplateAs(tpl, "Title Text");
    bg.property("ADBE Transform Group").property("ADBE Opacity").addToMotionGraphicsTemplateAs(tpl, "BG Opacity");
    fill.property("ADBE Fill-0002").addToMotionGraphicsTemplateAs(tpl, "BG Color");
    txt.property("ADBE Transform Group").property("ADBE Position").addToMotionGraphicsTemplate(tpl);
    tpl.motionGraphicsTemplateName = "Lower Third";
    var main = proj.items.addComp("Main", 1280, 720, 1, 4, 30);
    var a = main.layers.add(tpl);
    a.name = "instance A";
    var b = main.layers.add(tpl);
    b.name = "instance B";
    // Essential Properties come in the template's list order (AE lists the
    // last added first): position, color, opacity, text.
    var ep = a.essentialProperty;
    ep.property(3).setValue(40);
    ep.property(2).setValueAtTime(0, [1, 0, 0, 1]);
    ep.property(2).setValueAtTime(2, [0, 1, 0, 1]);
    ep.property(1).setValue([100, 200]);
    ep.property(4).setValue(new TextDocument("Override A"));
    b.essentialProperty.property(3).expression = "50 + 10 * time";
    proj.save(new File(dir + "t13.aep"));
    BAE_EXPORT_OPTIONS = {outputPath: dir + "t13.bae-interchange.json", pretty: true};
    $.evalFile(repo.fsName + "/bridges/ae/bae-export.jsx");
    return dir + " done";
})();

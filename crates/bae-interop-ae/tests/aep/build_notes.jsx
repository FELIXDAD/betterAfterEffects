// Builds notes.aep: comments of layers and items, Interpret Footage's alpha
// and loop settings, and the project's time display (AE 26.2.1).
// Run with tools/ae/aectl after making the pictures:
//   python3 crates/bae-interop-ae/tests/aep/build_notes.py <Folder.temp>/bae-aep-fixtures
// Footage is named by what is set on it.
(function () {
    var dir = Folder.temp.fsName + "/bae-aep-fixtures/";
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    function sequence(name, change) {
        var options = new ImportOptions(new File(dir + "alpha_0000.png"));
        options.sequence = true;
        var item = app.project.importFile(options);
        item.name = name;
        if (change) change(item.mainSource);
        return item;
    }
    sequence("As it is");
    sequence("Ignore", function (s) { s.alphaMode = AlphaMode.IGNORE; });
    sequence("Premultiplied", function (s) { s.alphaMode = AlphaMode.PREMULTIPLIED; s.premulColor = [1, 0.5, 0.25]; });
    sequence("Black", function (s) { s.alphaMode = AlphaMode.PREMULTIPLIED; s.premulColor = [0, 0, 0]; });
    sequence("Inverted", function (s) { s.invertAlpha = true; });
    sequence("Loop 3", function (s) { s.loop = 3; }).comment = "三遍";
    sequence("Loop 300", function (s) { s.loop = 300; });
    app.project.items.addFolder("Folder").comment = "a folder";
    var comp = app.project.items.addComp("Comp", 64, 48, 1, 2, 25);
    comp.comment = "a comp\nin two lines";
    comp.layers.addSolid([1, 0, 0], "Plain", 64, 48, 1);
    comp.layers.addText("text").comment = "说明 £ \"x\"";
    comp.layers.addCamera("Camera", [32, 24]).comment = "camera";
    app.project.timeDisplayType = TimeDisplayType.FRAMES;
    app.project.save(new File(dir + "notes.aep"));
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    return "saved";
})();

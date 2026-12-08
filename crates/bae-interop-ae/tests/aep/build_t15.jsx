// Run with `tools/ae/aectl run crates/bae-interop-ae/tests/aep/build_t15.jsx`
// (AE 26). It saves the project as .aep (no export).
// Test project T15 for the .aep reader: footage AE draws as colour bars. A
// placeholder item (File > Import > Placeholder, 640 x 360, 30 fps, 10 s)
// and a 320 x 180 still whose file is deleted after import.
(function () {
    // Output goes to the system temp folder; gzip -9 t15.aep from there into
    // this folder.
    var out = new Folder(Folder.temp.fsName + "/bae-aep-fixtures");
    out.create();
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    var src = app.project.items.addComp("Src", 320, 180, 1, 2, 30);
    src.layers.addSolid([0.2, 0.6, 0.3], "Green", 320, 180, 1);
    var png = new File(out.fsName + "/src.png");
    src.saveFrameToPng(0, png);
    for (var i = 0; i < 200 && !(png.exists && png.length > 0); i++) {
        $.sleep(50);
    }
    src.remove();
    var ph = app.project.importPlaceholder("Placeholder Clip", 640, 360, 30, 10);
    app.project.items.addComp("PH", 640, 360, 1, 10, 30).layers.add(ph);
    var item = app.project.importFile(new ImportOptions(png));
    var comp = app.project.items.addComp("Missing", 640, 360, 1, 10, 30);
    comp.layers.addSolid([1, 1, 1], "White BG", 640, 360, 1);
    comp.layers.add(item);
    app.project.save(new File(out.fsName + "/t15.aep"));
    png.remove();
    return "saved";
})();

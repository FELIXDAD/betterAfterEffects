// Run build_t23_media.py first, then
// `tools/ae/aectl run crates/bae-interop-ae/tests/aep/build_t23.jsx` (AE 26),
// then gzip -9 -n t23.aep into this folder.
// Test project T23 for the .aep writer: footage of each kind BAE reads —
// PNG, TIFF and EXR sequences (frames 10-19, 15 missing; two with their
// frame rate conformed), stills in each image format, a QuickTime and an
// MP4 movie rendered here, WAV, AIFF and AAC audio, a placeholder and a
// file that is gone — each used by a layer.
(function () {
    var media = "/private/tmp/bae-aep-media/";
    var out = new Folder(Folder.temp.fsName + "/bae-aep-fixtures");
    out.create();
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);

    // The movies: rendered from a moving solid.
    app.newProject();
    var src = app.project.items.addComp("src", 64, 36, 1, 1, 30);
    var box = src.layers.addSolid([0.2, 0.6, 1], "box", 16, 16, 1);
    box.property("ADBE Transform Group").property("ADBE Position").setValueAtTime(0, [8, 18]);
    box.property("ADBE Transform Group").property("ADBE Position").setValueAtTime(1, [56, 18]);
    var movies = [["clip.mov", "高品质"], ["clip.mp4", "H.264 - 匹配渲染设置 - 5 Mbps"]];
    for (var m = 0; m < movies.length; m++) {
        var rq = app.project.renderQueue.items.add(src);
        rq.outputModule(1).applyTemplate(movies[m][1]);
        rq.outputModule(1).file = new File(media + movies[m][0]);
    }
    app.project.renderQueue.render();
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);

    app.newProject();
    var c = app.project.items.addComp("foot", 320, 180, 1, 2, 30);
    function add(item) {
        c.layers.add(item);
        return item;
    }
    function sequence(dir, ext, fps) {
        var io = new ImportOptions(new File(media + dir + "/frame_0010." + ext));
        io.sequence = true;
        var item = app.project.importFile(io);
        if (fps) item.mainSource.conformFrameRate = fps;
        return add(item);
    }
    sequence("seq_png", "png", 0);
    sequence("seq_tif", "tif", 24);
    sequence("seq_exr", "exr", 29.97);
    var stills = ["png", "tif", "exr", "psd", "gif", "bmp", "tga", "jpg"];
    for (var s = 0; s < stills.length; s++) {
        var io = new ImportOptions(new File(media + "still." + stills[s]));
        io.importAs = ImportAsType.FOOTAGE;
        add(app.project.importFile(io));
    }
    var files = ["clip.mov", "clip.mp4", "tone.wav", "tone.aif", "tone.m4a"];
    for (var f = 0; f < files.length; f++) {
        add(app.project.importFile(new ImportOptions(new File(media + files[f]))));
    }
    add(app.project.importPlaceholder("Placeholder", 320, 180, 30, 2));
    // A file that is gone by the time the project is saved.
    var gone = new File(media + "gone.png");
    new File(media + "still.png").copy(gone);
    add(app.project.importFile(new ImportOptions(gone)));
    gone.remove();

    app.project.save(new File(out.fsName + "/t23.aep"));
    return out.fsName + "/t23.aep";
})();

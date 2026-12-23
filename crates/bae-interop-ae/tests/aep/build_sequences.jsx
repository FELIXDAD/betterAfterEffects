// Run with `tools/ae/aectl run crates/bae-interop-ae/tests/aep/build_sequences.jsx`
// (AE 26), then gzip -9 -n <Folder.temp>/bae-aep-fixtures/sequences.aep into
// this folder. The script's value is each item's name and length.
// Test project: the same three pictures (rendered here) as a sequence in
// alphabetical order, as one by number, and as a still; each in a comp.
(function () {
    var out = new Folder(Folder.temp.fsName + "/bae-aep-fixtures"), log = [], i;
    var media = new Folder("/private/tmp/bae-aep-sequences"), names = ["apple 1", "bird 2", "cat 3"];
    out.create();
    media.create();
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    app.project.bitsPerChannel = 8;
    for (i = 0; i < 3; i += 1) {
        var picture = app.project.items.addComp(names[i], 64, 36, 1, 1, 25);
        picture.layers.addSolid([i / 2, 1 - i / 2, 1], "colour", 64, 36, 1);
        picture.saveFrameToPng(0, new File(media.fsName + "/" + names[i] + ".png"));
        picture.saveFrameToPng(0, new File(media.fsName + "/frame_" + (i + 5) + ".png"));
    }
    $.sleep(1000);
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    var comp = app.project.items.addComp("Sequences", 64, 36, 1, 1, 25);
    function add(file, sequence, alphabetical) {
        var options = new ImportOptions(new File(media.fsName + "/" + file));
        options.sequence = sequence;
        options.forceAlphabetical = alphabetical;
        var item = app.project.importFile(options);
        comp.layers.add(item);
        log.push(item.name + " " + item.duration.toFixed(3));
    }
    add("apple 1.png", true, true);
    add("frame_5.png", true, false);
    add("cat 3.png", false, false);
    app.project.save(new File(out.fsName + "/sequences.aep"));
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    return log.join("\n");
})();

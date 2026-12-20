// Run with `tools/ae/aectl run crates/bae-interop-ae/tests/aep/build_t29.jsx`
// (AE 26), after writing the PSD it imports into the same folder it saves
// to (`<Folder.temp>/bae-aep-fixtures/layers.psd`):
//     python3 crates/bae-interop-ae/tests/aep/build_t29_psd.py <that path>
// then gzip -9 -n t29.aep into this folder (the PSD is not kept: the
// project reads it as missing).
// Test project T29 for one layer of a PSD file as footage: the PSD imported
// as a composition with its layers at the canvas's size, again with each
// layer at its own size (cropped), and the whole file merged.
(function () {
    var out = new Folder(Folder.temp.fsName + "/bae-aep-fixtures");
    out.create();
    var psd = new File(out.fsName + "/layers.psd");
    if (!psd.exists) throw new Error("write " + psd.fsName + " first (build_t29_psd.py)");
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    var names = [];
    var kinds = [[ImportAsType.COMP, "PSD canvas"], [ImportAsType.COMP_CROPPED_LAYERS, "PSD layers"]];
    for (var k = 0; k < kinds.length; k++) {
        var io = new ImportOptions(psd);
        io.importAs = kinds[k][0];
        var comp = app.project.importFile(io);
        comp.name = kinds[k][1];
        // Each layer's footage named for its import (AE names both
        // "layer/file"), the group's too.
        var rename = function (c, suffix) {
            for (var j = 1; j <= c.numLayers; j++) {
                var s = c.layer(j).source;
                if (s instanceof FootageItem) {
                    s.name = c.layer(j).name + suffix;
                } else if (s instanceof CompItem) {
                    s.name = s.name + suffix;
                    rename(s, suffix);
                }
            }
        };
        rename(comp, k === 0 ? " canvas" : " cropped");
        for (var i = 1; i <= comp.numLayers; i++) {
            var src = comp.layer(i).source;
            names.push(comp.name + "/" + comp.layer(i).name + " " + src.width + "x" + src.height);
        }
    }
    var io2 = new ImportOptions(psd);
    io2.importAs = ImportAsType.FOOTAGE;
    var merged = app.project.importFile(io2);
    merged.name = "merged";
    names.push("merged " + merged.width + "x" + merged.height);
    app.project.save(new File(out.fsName + "/t29.aep"));
    return names.join("; ");
})();

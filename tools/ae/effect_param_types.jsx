// Run with `tools/ae/aectl run tools/ae/effect_param_types.jsx` (AE 26), then
// `tools/ae/effect_param_types.py` on the project it saves.
// Applies every effect of AE's Effect menu (the match names in
// crates/bae-ui-motion/src/catalog/effects.tsv) to a solid of its own and
// saves the project to <temp>/bae-effect-params/effects.aep. AE writes each
// effect's parameter definitions (`pard`) into the project once (`EfdG`);
// the Python script reads their kinds from there. Effects AE will not apply
// to a solid, or that open a dialog (skip.txt), are listed in effects.txt
// beside it.
(function () {
    var here = new File($.fileName).parent;
    var tsv = new File(here.fsName + "/../../crates/bae-ui-motion/src/catalog/effects.tsv");
    tsv.encoding = "UTF-8";
    if (!tsv.open("r")) {
        throw new Error("cannot read " + tsv.fsName);
    }
    var names = [];
    while (!tsv.eof) {
        var line = tsv.readln();
        if (line === "" || line.charAt(0) === "#") continue;
        var cols = line.split("\t");
        if (cols.length > 1 && cols[1] !== "") names.push(cols[1]);
    }
    tsv.close();

    var out = new Folder(Folder.temp.fsName + "/bae-effect-params");
    out.create();
    // Effects that open a dialog when applied (one per line in skip.txt,
    // added by hand from progress.txt after aectl reports the dialog).
    var skip = {};
    var skipFile = new File(out.fsName + "/skip.txt");
    if (skipFile.exists && skipFile.open("r")) {
        while (!skipFile.eof) skip[skipFile.readln()] = true;
        skipFile.close();
    }
    var progress = new File(out.fsName + "/progress.txt");
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    var comp = app.project.items.addComp("effects", 640, 360, 1, 1, 30);
    var failed = [];
    for (var i = 0; i < names.length; i++) {
        if (skip[names[i]]) {
            failed.push(names[i] + "\tskipped (opens a dialog)");
            continue;
        }
        progress.open("w");
        progress.write(names[i]);
        progress.close();
        var layer = comp.layers.addSolid([0.5, 0.5, 0.5], names[i], 640, 360, 1);
        try {
            layer.property("ADBE Effect Parade").addProperty(names[i]);
        } catch (e) {
            failed.push(names[i] + "\t" + e.toString());
            layer.remove();
        }
    }
    app.project.save(new File(out.fsName + "/effects.aep"));
    var log = new File(out.fsName + "/effects.txt");
    log.encoding = "UTF-8";
    log.open("w");
    log.write(names.length + " effects, " + failed.length + " not applied\n" + failed.join("\n") + "\n");
    log.close();
    return names.length + " effects, " + failed.length + " not applied";
})();

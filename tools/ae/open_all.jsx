// Opens AE projects one after the other in After Effects and notes what is in them, or why AE does not open them.
// A list file has a path on each line (UTF-8). Next to it: `<list>.out`, a line per project as soon as it is known:
// line number, "ok" or the error, comps, layers, effects, keyframes, text layers.
//   AfterFX.exe -s "var LIST='E:/list.txt'; $.evalFile('…/tools/ae/open_all.jsx')"
// Nothing is saved.
(function () {
    var list = new File(LIST), out = new File(LIST + ".out"), done = {};
    list.encoding = out.encoding = "UTF-8";
    // Goes on where it stopped (AE quit on one of them).
    if (out.exists && out.open("r")) {
        while (!out.eof) { done[out.readln().split("\t")[0]] = true; }
        out.close();
    }
    list.open("r");
    var files = [];
    while (!list.eof) files.push(list.readln());
    list.close();
    function note(line) { out.open("a"); out.writeln(line); out.close(); }
    function keys(group) {
        var n = 0;
        for (var i = 1; i <= group.numProperties; i++) {
            var p = group.property(i);
            if (p.propertyType === PropertyType.PROPERTY) n += p.numKeys; else n += keys(p);
        }
        return n;
    }
    app.beginSuppressDialogs();
    for (var i = 0; i < files.length; i++) {
        if (!files[i] || done[i]) continue;
        // In case AE does not come back from this one.
        note(i + "\tSTARTED");
        try {
            app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
            app.open(new File(files[i]));
            var comps = 0, layers = 0, effects = 0, frames = 0, texts = 0;
            for (var k = 1; k <= app.project.numItems; k++) {
                var item = app.project.item(k);
                if (!(item instanceof CompItem)) continue;
                comps++;
                for (var l = 1; l <= item.numLayers; l++) {
                    var layer = item.layer(l), parade = layer.property("ADBE Effect Parade");
                    layers++;
                    if (parade) effects += parade.numProperties;
                    if (layer instanceof TextLayer) texts++;
                    frames += keys(layer);
                }
            }
            note([i, "ok", comps, layers, effects, frames, texts].join("\t"));
        } catch (e) {
            note(i + "\t" + e.toString().replace(/[\r\n\t]+/g, " "));
        }
    }
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.endSuppressDialogs(false);
    note("end\tall");
})();

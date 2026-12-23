// Draws comps of the projects of a list in After Effects, each into a PNG file (saveFrameToPng, the frame at 0). Run by
// tools/ae/aep_pictures, which sets LIST (a file, UTF-8, with a line per project: its path, a tab, the folder for its
// pictures), PREFIX (only comps whose names start with it) and UNTIL (seconds: no further project after them). Next to
// the list, `<list>.out` gets a line per project as soon as it is known: line number, "ok" or the error; and one per
// comp AE drew nothing for: line number, "NOTHING", the comp's name. Run again it goes on where it stopped. Nothing is
// saved.
(function () {
    var begun = new Date().getTime();
    var list = new File(LIST), out = new File(LIST + ".out"), done = {};
    list.encoding = out.encoding = "UTF-8";
    if (out.exists && out.open("r")) {
        while (!out.eof) { done[out.readln().split("\t")[0]] = true; }
        out.close();
    }
    list.open("r");
    var lines = [];
    while (!list.eof) lines.push(list.readln());
    list.close();
    function note(line) { out.open("a"); out.writeln(line); out.close(); }
    // AE writes the file a moment after the call; where it has nothing to draw it writes none and says nothing.
    function written(file, seconds) {
        for (var t = 0; t < 20 * seconds; t++) {
            var now = new File(file.fsName);
            if (now.exists && now.length > 0) return true;
            $.sleep(50);
        }
        return false;
    }
    app.beginSuppressDialogs();
    // What an earlier run left; between the projects of this one nothing is purged.
    app.purge(PurgeTarget.IMAGE_CACHES);
    for (var i = 0; i < lines.length; i++) {
        if (!lines[i] || done[i]) continue;
        if (new Date().getTime() - begun > UNTIL * 1000) { app.endSuppressDialogs(false); return "more"; }
        // In case AE does not come back from this one.
        note(i + "\tSTARTED");
        try {
            var parts = lines[i].split("\t");
            app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
            app.open(new File(parts[0]));
            var late = [];
            for (var n = 1; n <= app.project.numItems; n++) {
                var comp = app.project.item(n);
                if (!(comp instanceof CompItem) || comp.name.indexOf(PREFIX) !== 0) continue;
                var file = new File(parts[1] + "/" + comp.name + ".png");
                if (file.exists) file.remove();
                comp.saveFrameToPng(0, file);
                if (!written(file, 1)) late.push(comp);
            }
            // The first 3D model after AE started takes it some seconds: those that did not come get more time.
            for (n = 0; n < late.length; n++) {
                file = new File(parts[1] + "/" + late[n].name + ".png");
                if (!written(file, n ? 1 : 8)) note(i + "\tNOTHING\t" + late[n].name);
            }
            note(i + "\tok");
        } catch (e) {
            note(i + "\t" + String(e.message).replace(/[\r\n\t]+/g, " "));
        }
    }
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    app.endSuppressDialogs(false);
    return "end";
})();

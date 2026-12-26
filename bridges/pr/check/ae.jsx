// The After Effects half: what it makes of the project Premiere saved. Run with
// AfterFX.exe -r. ExtendScript (ES3, ASCII only). BAECheckRoot is set by run.ps1.
(function () {
    "use strict";
    var OUT = $.global.BAECheckRoot + "/results", report = [];
    var CHECK = [0.5, 1.48, 1.76, 2, 2.24, 2.52, 5.6, 6, 6.4, 8.88, 9, 9.12, 10.76, 11, 11.24, 11.96, 12, 13.96, 14.52, 18.5, 20.5, 21.5, 22.5, 24.5];

    function note(text) {
        var f = new File(OUT + "/ae.txt");
        report.push(text);
        f.encoding = "UTF-8";
        f.open("w");
        f.write(report.join("\n"));
        f.close();
    }

    function comp(name) {
        var i, one;
        for (i = 1; i <= app.project.numItems; i += 1) {
            one = app.project.item(i);
            if (one instanceof CompItem && one.name === name) { return one; }
        }
        return null;
    }

    function layers(c) {
        var i, l;
        for (i = 1; i <= c.numLayers; i += 1) {
            l = c.layer(i);
            note([i, l.name, l.inPoint, l.outPoint, l.startTime, l.stretch, l.enabled, l.blendingMode].join("\t"));
        }
    }

    // Without leave to write files nothing is heard of it otherwise: a project can be saved always.
    note("started");
    if (!new File(OUT + "/ae.txt").exists) { app.project.save(new File(OUT + "/ae_may_not_write_files.aep")); }
    app.beginSuppressDialogs();
    try {
        note("After Effects " + app.version);
        app.newProject();
        app.project.importFile(new ImportOptions(new File(OUT + "/check.prproj")));
        var c = comp("Check"), i, dir = new Folder(OUT + "/ae_frames");
        if (!c) { throw new Error("no comp Check came: " + app.project.numItems + " items"); }
        note("imported: " + app.project.numItems + " items");
        layers(c);
        app.project.save(new File(OUT + "/check_by_ae.aep"));
        note("saved");
        dir.create();
        for (i = 0; i < CHECK.length; i += 1) {
            c.saveFrameToPng(CHECK[i], new File(dir.fsName + "/ae-" + ("000" + Math.round(CHECK[i] * 100)).slice(-4) + ".png"));
        }
        note("done");
    } catch (e) {
        note("failed: " + e.message + " (line " + e.line + ")");
    }
    app.endSuppressDialogs(false);
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.quit();
}());

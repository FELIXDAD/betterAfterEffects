// Opens the projects of a list one after the other in After Effects and reads back what is in each
// (aep_readback.jsx), into `<project>.json` next to it. Run by tools/ae/aep_random_edits, which sets LIST (a file with
// a path on each line, UTF-8), READBACK (the path of aep_readback.jsx) and UNTIL (seconds: no further project after
// them). Next to the list, `<list>.out` gets a line per project as soon as it is known: line number, "ok" or the error.
// Run again it goes on where it stopped. Nothing is saved.
(function () {
    var begun = new Date().getTime();
    var list = new File(LIST), out = new File(LIST + ".out"), done = {};
    list.encoding = out.encoding = "UTF-8";
    if (out.exists && out.open("r")) {
        while (!out.eof) { done[out.readln().split("\t")[0]] = true; }
        out.close();
    }
    list.open("r");
    var files = [];
    while (!list.eof) files.push(list.readln());
    list.close();
    function note(line) { out.open("a"); out.writeln(line); out.close(); }
    for (var i = 0; i < files.length; i++) {
        if (!files[i] || done[i]) continue;
        if (new Date().getTime() - begun > UNTIL * 1000) return "more";
        // In case AE does not come back from this one.
        note(i + "\tSTARTED");
        try {
            BAE_AEP_CHECK_FILE = files[i];
            var read = $.evalFile(new File(READBACK));
            var json = new File(files[i] + ".json");
            json.encoding = "UTF-8";
            json.open("w");
            json.write(read);
            json.close();
            note(i + "\tok");
        } catch (e) {
            note(i + "\t" + String(e.message).replace(/[\r\n\t]+/g, " "));
        }
    }
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    return "end";
})();

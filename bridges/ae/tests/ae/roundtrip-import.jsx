// Round trip in After Effects: interchange file -> bae-import.jsx -> new AE project -> bae-export.jsx.
// Run with tools/ae/aectl (it closes the open project without saving):
//   tools/ae/aectl eval 'var BAE_RT = {input: "/abs/in.bae-interchange.json", output: "/abs/out.json"};
//       $.evalFile("/abs/bridges/ae/tests/ae/roundtrip-import.jsx");'
// Then compare: python3 bridges/ae/tests/compare_interchange.py in.json out.json
(function () {
    var root = new File($.fileName).parent.parent.parent;
    BAE_EXPORT_NO_AUTORUN = true;
    BAE_IMPORT_NO_AUTORUN = true;
    $.evalFile(root.fsName + "/bae-export.jsx");
    $.evalFile(root.fsName + "/bae-import.jsx");
    var opts = BAE_RT;
    if (app.project) {
        app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    }
    app.newProject();
    var f = new File(opts.input);
    f.encoding = "UTF-8";
    f.open("r");
    var doc = BAE_EXPORT.parseJSON(f.read());
    f.close();
    var res = BAE_IMPORT.run(doc, {baseFolder: f.parent, quiet: true});
    var out = BAE_EXPORT.exportProject({outputPath: opts.output, pretty: true});
    var w = new File(opts.output.replace(/\.json$/, "") + ".import-warnings.json");
    w.encoding = "UTF-8";
    w.open("w");
    w.write(BAE_EXPORT.stringify(res, "  "));
    w.close();
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    return res.warnings.length + " import warnings, " + out.report.stats.layers + " layers re-exported";
}());

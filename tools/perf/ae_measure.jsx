// Renders the comp "Survey" (tools/perf/ae_survey.jsx builds it) through After Effects'
// render queue and appends a line per round to MEASURE_DIR/ae.log.
//
//   MEASURE_TAG     what the line is called
//   MEASURE_FRAMES  frames a round (default 60)
//   MEASURE_ROUNDS  rounds (default 3), every cache purged before each
//   MEASURE_FORMAT  "tiff" (uncompressed, default) | "prores" (422 HQ)
//   MEASURE_SPAN    "next": each round renders other frames (default) | "same": from the start
//   MEASURE_DIR     default /private/tmp/bae-perf/ae
//   MEASURE_OUT     folder for the rendered files (default MEASURE_DIR/out); a disk in
//                   memory keeps the speed of the SSD out of the numbers
// The written files are deleted; with MEASURE_KEEP those of the last round stay.

(function () {
    function given(name, other) { return typeof $.global[name] !== "undefined" ? $.global[name] : other; }
    var dir = given("MEASURE_DIR", "/private/tmp/bae-perf/ae");
    var frames = given("MEASURE_FRAMES", 60), rounds = given("MEASURE_ROUNDS", 3);
    var format = given("MEASURE_FORMAT", "tiff"), tag = given("MEASURE_TAG", "?");
    var comp = null;
    for (var i = 1; i <= app.project.numItems; i++) {
        if (app.project.item(i).name === "Survey") comp = app.project.item(i);
    }
    if (!comp) throw new Error("no comp Survey: run ae_survey.jsx first");

    function remove(folder) {
        var files = folder.getFiles();
        for (var f = 0; f < files.length; f++) files[f].remove();
        folder.remove();
    }
    var template = format === "prores" ? /^High Quality$/ : /^TIFF Sequence with Alpha$/;
    var log = new File(dir + "/ae.log");
    var rq = app.project.renderQueue;
    for (var r = 0; r < rounds; r++) {
        while (rq.numItems > 0) rq.item(1).remove();
        var item = rq.items.add(comp);
        item.timeSpanStart = given("MEASURE_SPAN", "next") === "same" ? 0 : (frames * r + 1) / 60;
        item.timeSpanDuration = frames / 60;
        var om = item.outputModule(1), name = null;
        for (var k = 0; k < om.templates.length; k++) {
            if (template.test(om.templates[k])) name = om.templates[k];
        }
        if (!name) throw new Error("no output template for " + format + ": " + om.templates.join(", "));
        om.applyTemplate(name);
        var out = new Folder(given("MEASURE_OUT", dir + "/out"));
        if (out.exists) remove(out);
        if (!out.create()) throw new Error("cannot create " + out.fsName);
        om.file = new File(out.fsName + (format === "prores" ? "/movie.mov" : "/[#####].tif"));
        app.purge(PurgeTarget.ALL_CACHES);
        var start = new Date().getTime();
        rq.render();
        var ms = new Date().getTime() - start;
        var gpu = "other";
        if (app.project.gpuAccelType === GpuAccelType.METAL) gpu = "metal";
        if (app.project.gpuAccelType === GpuAccelType.SOFTWARE) gpu = "software";
        log.lineFeed = "Unix";
        log.open("a");
        log.writeln(tag + " layers=" + comp.numLayers + " gpu=" + gpu + " bpc=" + app.project.bitsPerChannel +
            " format=" + format + " round=" + r + " frames=" + frames + " ms=" + ms +
            " ms_per_frame=" + (ms / frames).toFixed(1) + " done=" + (item.status === RQItemStatus.DONE));
        log.close();
        if (r + 1 < rounds || !given("MEASURE_KEEP", false)) remove(out);
    }
    return tag + " done";
})();

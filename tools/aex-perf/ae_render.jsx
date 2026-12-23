// Times one render-queue render of the measurement comp in After Effects
// (run with tools/ae/aectl; aerender is not used). The caller defines PERF:
// build_comp.jsx's fields plus
//   out:   output folder (an existing real path, not through /tmp)
//   mfr:   Multi-Frame Rendering on (true) or off (false), for this render only
//   gpu:   "metal" (Mercury GPU) or "software"
//   build: path of build_comp.jsx
// Closes the open project without saving, builds the comp in a new one,
// purges every cache, renders TIFF with alpha ("Best Settings"), closes it.
// Returns the timing as an object literal.
(function () {
    var P = PERF;
    var r = {};
    if (app.project) app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    app.project.gpuAccelType = P.gpu === "software" ? GpuAccelType.SOFTWARE : GpuAccelType.METAL;
    $.evalFile(new File(P.build));
    var comp = null;
    for (var i = 1; i <= app.project.numItems; i++) {
        var it = app.project.item(i);
        if (it instanceof CompItem && it.name === P.name) comp = it;
    }
    if (!comp) throw new Error("comp not built");
    r.gpu = app.project.gpuAccelType === GpuAccelType.METAL ? "metal" : "software";
    r.bpc = app.project.bitsPerChannel;
    var rq = app.project.renderQueue.items.add(comp);
    // Template names are localised: find them by what they contain.
    var t = rq.templates, best = null;
    for (var k = 0; k < t.length; k++) if (t[k] === "Best Settings" || t[k] === "最佳设置") best = t[k];
    if (best) rq.applyTemplate(best);
    var om = rq.outputModule(1);
    t = om.templates;
    var tiff = null;
    for (k = 0; k < t.length; k++) if (t[k].indexOf("TIFF") >= 0 && t[k].indexOf("Alpha") >= 0) tiff = t[k];
    if (!tiff) throw new Error("no TIFF-with-alpha output module template");
    om.applyTemplate(tiff);
    var dir = new Folder(P.out);
    if (!dir.exists && !dir.create()) throw new Error("cannot create " + P.out);
    om.file = new File(P.out + "/f_[####].tif");
    rq.timeSpanStart = 0;
    rq.timeSpanDuration = P.frames / P.fps;
    app.setMultiFrameRenderingConfig(P.mfr, 100);
    app.purge(PurgeTarget.ALL_CACHES);
    var t0 = new Date().getTime();
    app.project.renderQueue.render();
    var t1 = new Date().getTime();
    r.done = rq.status === RQItemStatus.DONE;
    r.render_ms = t1 - t0;
    r.t0 = t0;
    r.mfr = P.mfr;
    // Setting a project's renderer also makes it the default for new
    // projects: leave Metal the default for everyone else.
    app.project.gpuAccelType = GpuAccelType.METAL;
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    return r.toSource();
})();

// Builds the measurement comp, the same in After Effects and in BAE (BAE runs
// it through its MCP server's script_run). The caller defines PERF first:
//   { name, w, h, bpc, fps, frames,
//     footage: first file of a PNG sequence (gen_footage.py),
//     match: effect matchName, "" for the comp without effect,
//     anim: null, or { match: parameter matchName, from, to } (keyframed
//           from the first to the last frame) }
// Effects and parameters are found by matchName (UI-language independent).
// Returns "ok,<comp id>,<effect name>,<layer name>" or throws.
(function () {
    var P = PERF;
    app.project.bitsPerChannel = P.bpc;
    var io = new ImportOptions(new File(P.footage));
    io.sequence = P.sequence !== false;
    var foot = app.project.importFile(io);
    try { foot.mainSource.conformFrameRate = P.fps; } catch (e) {}
    var comp = app.project.items.addComp(P.name, P.w, P.h, 1, P.frames / P.fps, P.fps);
    var layer = comp.layers.add(foot);
    var fxName = "";
    if (P.match) {
        var fx = layer.property("ADBE Effect Parade").addProperty(P.match);
        if (!fx) throw new Error("effect not added: " + P.match);
        fxName = fx.name;
        var vals = P.values || [];
        for (var v = 0; v < vals.length; v++) {
            var q = fx.property(vals[v].match);
            if (!q) throw new Error("parameter not found: " + vals[v].match);
            q.setValue(vals[v].value);
        }
        if (P.anim) {
            var p = fx.property(P.anim.match);
            if (!p) throw new Error("parameter not found: " + P.anim.match);
            p.setValueAtTime(0, P.anim.from);
            p.setValueAtTime((P.frames - 1) / P.fps, P.anim.to);
        }
    }
    return "ok," + comp.id + "," + fxName + "," + layer.name;
})();

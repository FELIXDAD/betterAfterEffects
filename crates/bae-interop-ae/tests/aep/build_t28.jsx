// Run with `tools/ae/aectl run crates/bae-interop-ae/tests/aep/build_t28.jsx`
// (AE 26), then gzip -9 -n t28.aep into this folder.
// Test project T28 for the layer switches AE keeps in the layer's own record:
// Preserve Underlying Transparency, frame blending (Frame Mix, Pixel
// Motion) and sampling (Bicubic), each on a layer of its own beside one at
// AE's defaults, then together; on a solid and on a pre-comp layer (whose
// source is a comp, as frame blending is meant for).
(function () {
    var out = new Folder(Folder.temp.fsName + "/bae-aep-fixtures");
    out.create();
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    var inner = app.project.items.addComp("Inner", 160, 90, 1, 2, 30);
    inner.layers.addSolid([0.2, 0.6, 0.9], "inner solid", 160, 90, 1, 2);
    var comp = app.project.items.addComp("Switches", 320, 180, 1, 2, 30);
    comp.frameBlending = true;
    function solid(name) {
        return comp.layers.addSolid([0.8, 0.5, 0.2], name, 120, 60, 1, 2);
    }
    function precomp(name) {
        var l = comp.layers.add(inner);
        l.name = name;
        return l;
    }
    solid("defaults");
    solid("preserve").preserveTransparency = true;
    solid("bicubic").samplingQuality = LayerSamplingQuality.BICUBIC;
    solid("frame mix").frameBlendingType = FrameBlendingType.FRAME_MIX;
    solid("pixel motion").frameBlendingType = FrameBlendingType.PIXEL_MOTION;
    precomp("pre-comp defaults");
    precomp("pre-comp frame mix").frameBlendingType = FrameBlendingType.FRAME_MIX;
    precomp("pre-comp pixel motion").frameBlendingType = FrameBlendingType.PIXEL_MOTION;
    var all = precomp("pre-comp all");
    all.preserveTransparency = true;
    all.samplingQuality = LayerSamplingQuality.BICUBIC;
    all.frameBlendingType = FrameBlendingType.PIXEL_MOTION;
    var draft = solid("draft bicubic");
    draft.quality = LayerQuality.DRAFT;
    draft.samplingQuality = LayerSamplingQuality.BICUBIC;
    app.project.save(new File(out.fsName + "/t28.aep"));
    var r = [];
    for (var i = 1; i <= comp.numLayers; i++) {
        var l = comp.layer(i);
        r.push(l.name + ": " + l.preserveTransparency + " " + l.samplingQuality + " " + l.frameBlendingType);
    }
    return r.join("; ");
})();

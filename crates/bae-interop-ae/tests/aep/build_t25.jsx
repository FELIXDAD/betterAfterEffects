// Run with `tools/ae/aectl run crates/bae-interop-ae/tests/aep/build_t25.jsx`
// (AE 26), then gzip -9 -n t25.aep into this folder.
// Test project T25 for Composition Settings: drop-frame and non-drop-frame
// timecode at 29.97 and 59.94 fps, the resolution at Full, Half, Quarter
// and a custom 3 × 5, and start timecodes (one hour in drop-frame, ten
// seconds, a frame past a second).
(function () {
    var out = new Folder(Folder.temp.fsName + "/bae-aep-fixtures");
    out.create();
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    function comp(name, fps, dropFrame, resolution, start) {
        var c = app.project.items.addComp(name, 640, 360, 1, 4, fps);
        c.dropFrame = dropFrame;
        c.resolutionFactor = resolution;
        c.displayStartTime = start;
        c.layers.addSolid([0.5, 0.5, 0.5], "solid", 640, 360, 1);
        return c;
    }
    comp("df 29.97", 29.97, true, [1, 1], 0);
    comp("ndf 29.97", 29.97, false, [1, 1], 0);
    comp("df 59.94", 59.94, true, [2, 2], 0);
    comp("half", 25, false, [2, 2], 0);
    comp("quarter", 24, false, [4, 4], 0);
    comp("custom", 30, false, [3, 5], 0);
    comp("one hour df", 29.97, true, [1, 1], 3600);
    comp("ten seconds", 25, false, [1, 1], 10);
    comp("a frame past a second", 30, false, [1, 1], 31 / 30);
    app.project.save(new File(out.fsName + "/t25.aep"));
    return out.fsName;
})();

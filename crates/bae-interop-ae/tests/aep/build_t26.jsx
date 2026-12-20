// Run with `tools/ae/aectl run crates/bae-interop-ae/tests/aep/build_t26.jsx`
// (AE 26), then gzip -9 -n t26.aep into this folder.
// Test project T26 for writing Levels and Curves: Levels with each channel
// (RGB, red, green, blue, alpha) set differently, Levels keyed three times,
// Levels (Individual Controls); Curves from AE's own presets (scripts
// cannot set curves; the presets' other effects are removed) and Curves
// keyed twice (scripts cannot key different curves); Hue/Saturation keyed
// twice (the master channel, then reds as well).
(function () {
    var out = new Folder(Folder.temp.fsName + "/bae-aep-fixtures");
    out.create();
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    var levelsComp = app.project.items.addComp("Levels", 256, 16, 1, 2, 30);
    function solid(comp, name) {
        return comp.layers.addSolid([0.5, 0.5, 0.5], name, 256, 16, 1, 2);
    }
    function param(effect, mn) {
        for (var k = 1; k <= effect.numProperties; k++) {
            if (effect.property(k).matchName == mn) return effect.property(k);
        }
        return null;
    }
    // Each channel's input black, input white, gamma, output black, output
    // white (Channel selects which one the controls show).
    var every = solid(levelsComp, "every channel").property("ADBE Effect Parade").addProperty("ADBE Easy Levels2");
    for (var ch = 1; ch <= 5; ch++) {
        param(every, "ADBE Easy Levels2-0001").setValue(ch);
        var values = [0.02 * ch, 1 - 0.03 * ch, 1 + 0.1 * ch, 0.01 * ch, 1 - 0.02 * ch];
        for (var i = 0; i < 5; i++) {
            param(every, "ADBE Easy Levels2-000" + (3 + i)).setValue(values[i]);
        }
    }
    param(every, "ADBE Easy Levels2-0001").setValue(2);
    // Keyed: Levels keeps its settings in its data, keyed as a whole.
    var keyed = solid(levelsComp, "keyed").property("ADBE Effect Parade").addProperty("ADBE Easy Levels2");
    var data = param(keyed, "ADBE Easy Levels2-0002");
    var times = [0, 1, 1.5], blacks = [0.1, 0.3, 0.5];
    for (var t = 0; t < times.length; t++) {
        levelsComp.time = times[t];
        data.addKey(times[t]);
        param(keyed, "ADBE Easy Levels2-0003").setValue(blacks[t]);
        param(keyed, "ADBE Easy Levels2-0005").setValue(1 + blacks[t]);
    }
    levelsComp.time = 0;
    var pro = solid(levelsComp, "individual").property("ADBE Effect Parade").addProperty("ADBE Pro Levels2");
    pro.property(4).setValue(0.1);
    pro.property(6).setValue(1.3);

    var curvesComp = app.project.items.addComp("Curves", 256, 16, 1, 2, 30);
    var presets = Folder.appPackage.parent.fsName + "/Presets/Image - Creative/";
    var names = ["Contrast - luminance", "Grayscale 4", "Colorize - sepia", "Colorize - infrared", "Colorize - gold dip", "Colorize - moonshadows"];
    var kept = [];
    for (var n = 0; n < names.length; n++) {
        var layer = solid(curvesComp, names[n]);
        layer.applyPreset(new File(presets + names[n] + ".ffx"));
        var parade = layer.property("ADBE Effect Parade");
        for (var e = parade.numProperties; e >= 1; e--) {
            if (parade.property(e).matchName != "ADBE CurvesCustom") parade.property(e).remove();
        }
        if (parade.numProperties == 0) {
            layer.remove();
        } else {
            kept.push(names[n] + " " + parade.numProperties);
        }
    }
    var keyedCurves = curvesComp.layer(1).property("ADBE Effect Parade").property(1);
    var curve = param(keyedCurves, "ADBE CurvesCustom-0001");
    curve.addKey(0);
    curve.addKey(1);

    // Hue/Saturation keeps its settings in its data (Channel Range), keyed
    // as a whole like Levels'; Channel Control selects what the Hue,
    // Saturation and Lightness controls set.
    var hueComp = app.project.items.addComp("Hue Saturation", 256, 16, 1, 2, 30);
    var hue = solid(hueComp, "keyed").property("ADBE Effect Parade").addProperty("ADBE HUE SATURATION");
    var range = param(hue, "ADBE HUE SATURATION-0003");
    var hueKeys = [[0, 1, 30, 20], [1, 2, -60, -40]];
    for (var h = 0; h < hueKeys.length; h++) {
        hueComp.time = hueKeys[h][0];
        range.addKey(hueKeys[h][0]);
        param(hue, "ADBE HUE SATURATION-0002").setValue(hueKeys[h][1]);
        param(hue, "ADBE HUE SATURATION-0004").setValue(hueKeys[h][2]);
        param(hue, "ADBE HUE SATURATION-0005").setValue(hueKeys[h][3]);
    }
    hueComp.time = 0;
    app.project.save(new File(out.fsName + "/t26.aep"));
    return kept.join(", ");
})();

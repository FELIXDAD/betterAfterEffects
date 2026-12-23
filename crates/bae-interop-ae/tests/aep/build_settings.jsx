// Builds settings.aep: every setting scripts can change of the project, of
// items, of footage's interpretation, of comps and of layers, each on an item
// or a layer of its own, named after it (AE 26.2.1).
// Run with tools/ae/aectl after making the media:
//   python3 crates/bae-interop-ae/tests/aep/build_settings.py /private/tmp/bae-aep-settings
// The script's value is what AE did not take.
(function () {
    var dir = "/private/tmp/bae-aep-settings/", refused = [], p, i;
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    p = app.project;
    function attempt(name, change) {
        try {
            change();
        } catch (e) {
            refused.push(name + ": " + e.message);
        }
    }
    // Sets `values` one by one on what `make` makes for each.
    function each(make, values) {
        for (var k in values) {
            if (!values.hasOwnProperty(k)) continue;
            (function (k) {
                attempt(k, function () {
                    var o = make(k);
                    o[k.split(" ")[0]] = values[k];
                });
            })(k);
        }
    }
    function put(o, values) {
        for (var k in values) {
            if (values.hasOwnProperty(k)) (function (k) { attempt(k, function () { o[k] = values[k]; }); })(k);
        }
    }

    // The project. AE gives what was set last to each new project: as it was at
    // the end.
    var before = {}, last = ["bitsPerChannel", "displayStartFrame", "expressionEngine", "feetFramesFilmType",
        "footageTimecodeDisplayStartType", "framesCountType", "framesUseFeetFrames", "timeDisplayType",
        "transparencyGridThumbnails", "gpuAccelType", "linearBlending", "workingGamma",
        "compensateForSceneReferredProfiles"];
    for (i = 0; i < last.length; i++) before[last[i]] = p[last[i]];
    put(p, {
        bitsPerChannel: 16, displayStartFrame: 1, expressionEngine: "extendscript",
        feetFramesFilmType: FeetFramesFilmType.MM16, footageTimecodeDisplayStartType: FootageTimecodeDisplayStartType.FTCS_START_0,
        framesCountType: FramesCountType.FC_START_1, framesUseFeetFrames: true, timeDisplayType: TimeDisplayType.TIMECODE,
        transparencyGridThumbnails: true, gpuAccelType: GpuAccelType.SOFTWARE, linearBlending: true,
        workingGamma: 2.2, compensateForSceneReferredProfiles: false
    });

    // Interpret Footage, on a movie and on a sequence.
    function movie(name) {
        var item = p.importFile(new ImportOptions(new File(dir + "set.mov")));
        item.name = "movie " + name;
        return item;
    }
    function sequence(name) {
        var options = new ImportOptions(new File(dir + "set_0000.png"));
        options.sequence = true;
        var item = p.importFile(options);
        item.name = "sequence " + name;
        return item;
    }
    movie("as it is");
    sequence("as it is");
    each(function (k) { return movie(k).mainSource; }, {
        "conformFrameRate 12": 12, "loop 4": 4,
        "fieldSeparationType upper": FieldSeparationType.UPPER_FIELD_FIRST,
        "fieldSeparationType lower": FieldSeparationType.LOWER_FIELD_FIRST
    });
    attempt("high quality fields", function () {
        var s = movie("highQualityFieldSeparation").mainSource;
        s.fieldSeparationType = FieldSeparationType.LOWER_FIELD_FIRST;
        s.highQualityFieldSeparation = true;
    });
    var pulldown = [["WSSWW", PulldownPhase.WSSWW], ["SSWWW", PulldownPhase.SSWWW], ["SWWWS", PulldownPhase.SWWWS],
        ["WWWSS", PulldownPhase.WWWSS], ["WWSSW", PulldownPhase.WWSSW], ["WWWSW 24P", PulldownPhase.WWWSW_24P_ADVANCE],
        ["WWSWW 24P", PulldownPhase.WWSWW_24P_ADVANCE], ["WSWWW 24P", PulldownPhase.WSWWW_24P_ADVANCE],
        ["SWWWW 24P", PulldownPhase.SWWWW_24P_ADVANCE], ["WWWWS 24P", PulldownPhase.WWWWS_24P_ADVANCE]];
    for (i = 0; i < pulldown.length; i++) {
        attempt("pulldown " + pulldown[i][0], function () {
            var s = movie("removePulldown " + pulldown[i][0]).mainSource;
            s.fieldSeparationType = FieldSeparationType.LOWER_FIELD_FIRST;
            s.removePulldown = pulldown[i][1];
        });
    }
    each(function (k) { return movie(k); }, { "pixelAspect 2": 2, "label 9": 9, "comment": "a movie" });
    each(function (k) { return sequence(k); }, { "pixelAspect 1.0940": 1.0940170940171 });
    each(function (k) { return sequence(k).mainSource; }, {
        "conformFrameRate 50": 50, "loop 2": 2, "alphaMode ignore": AlphaMode.IGNORE, "invertAlpha": true
    });
    attempt("guides", function () {
        var m = movie("guides");
        m.addGuide(0, 12);
        m.addGuide(1, 20);
    });

    // Items: solids, placeholders, folders.
    var solids = p.items.addComp("solids", 64, 48, 1, 2, 25);
    solids.layers.addSolid([0.2, 0.4, 0.6], "solid", 64, 48, 2);
    solids.layers.addSolid([1, 0.4, 0.6], "solid label", 30, 20, 1).source.label = 12;
    p.importPlaceholder("placeholder", 320, 200, 24, 3).label = 5;
    var outer = p.items.addFolder("outer"), inner = p.items.addFolder("inner");
    inner.parentFolder = outer;
    inner.label = 3;
    solids.parentFolder = inner;

    // Composition Settings.
    function comp(name) { return p.items.addComp("comp " + name, 64, 48, 1, 4, 25); }
    each(comp, {
        "bgColor": [0.2, 0.4, 0.8], "comment": "a comp", "displayStartTime": 2, "displayStartTime minus": -1,
        "frameBlending": true, "hideShyLayers": true, "label 7": 7, "motionBlur": true,
        "motionBlurAdaptiveSampleLimit": 200, "motionBlurSamplesPerFrame": 32, "pixelAspect 2": 2,
        "preserveNestedFrameRate": true, "preserveNestedResolution": true, "resolutionFactor": [2, 2],
        "resolutionFactor custom": [3, 5], "shutterAngle": 270, "shutterPhase": -45, "time": 1.2, "workAreaStart": 1,
        "workAreaDuration": 2, "frameRate 23.976": 23.976, "duration": 2.52, "renderer calder": "ADBE Calder",
        "renderer ernst": "ADBE Ernst", "motionGraphicsTemplateName": "a template"
    });
    attempt("drop frame", function () {
        var c = p.items.addComp("comp dropFrame", 64, 48, 1, 4, 29.97);
        c.dropFrame = true;
        c = p.items.addComp("comp nonDrop", 64, 48, 1, 4, 29.97);
        c.dropFrame = false;
    });
    attempt("comp guides", function () {
        var c = comp("guides");
        c.addGuide(0, 10.5);
        c.addGuide(1, 30);
        c.addGuide(1, 40);
    });
    function marker(change) {
        var m = new MarkerValue("comment");
        change(m);
        return m;
    }
    function markers(on) {
        on.setValueAtTime(0, marker(function (m) { m.chapter = "chapter"; m.url = "https://example.com"; m.frameTarget = "_top"; }));
        on.setValueAtTime(1, marker(function (m) { m.duration = 0.4; m.label = 6; }));
        on.setValueAtTime(2, marker(function (m) {
            m.cuePointName = "cue";
            m.eventCuePoint = false;
            m.setParameters({ one: "1", two: "zwei" });
        }));
        on.setValueAtTime(3, marker(function (m) { m.protectedRegion = true; m.duration = 0.5; }));
    }
    attempt("comp markers", function () { markers(comp("markers").markerProperty); });

    // The switches and columns of layers.
    var c = p.items.addComp("layers", 64, 48, 1, 4, 25), sound = movie("for layers");
    var small = p.items.addComp("small", 20, 20, 1, 4, 25);
    small.layers.addSolid([1, 1, 1], "in small", 20, 20, 1);
    small.layers.addText("t");
    function solid(name) { return c.layers.addSolid([1, 0, 0], "layer " + name, 40, 30, 1); }
    function clip(name) {
        var l = c.layers.add(sound);
        l.name = "clip " + name;
        return l;
    }
    function nested(name) {
        var l = c.layers.add(small);
        l.name = "nested " + name;
        return l;
    }
    each(solid, {
        "adjustmentLayer": true, "autoOrient path": AutoOrientType.ALONG_PATH, "comment": "a layer",
        "effectsActive": false, "enabled": false, "guideLayer": true, "label 4": 4, "motionBlur": true,
        "preserveTransparency": true, "quality draft": LayerQuality.DRAFT, "quality wireframe": LayerQuality.WIREFRAME,
        "samplingQuality": LayerSamplingQuality.BICUBIC, "shy": true, "threeDLayer": true, "startTime": 1,
        "inPoint": 0.4, "outPoint": 3.2, "blendingMode add": BlendingMode.ADD, "blendingMode dissolve": BlendingMode.DISSOLVE,
        "blendingMode dancing": BlendingMode.DANCING_DISSOLVE, "blendingMode luma": BlendingMode.LUMINOSITY
    });
    each(clip, {
        "audioEnabled": false, "frameBlendingType mix": FrameBlendingType.FRAME_MIX,
        "frameBlendingType motion": FrameBlendingType.PIXEL_MOTION, "stretch": 150, "stretch back": -100,
        "timeRemapEnabled": true, "enabled": false
    });
    each(nested, { "collapseTransformation": true, "timeRemapEnabled": true, "threeDLayer": true });
    attempt("auto orient", function () {
        var l = solid("autoOrient camera");
        l.threeDLayer = true;
        l.autoOrient = AutoOrientType.CAMERA_OR_POINT_OF_INTEREST;
        l = c.layers.addText("letters");
        l.name = "text threeDPerChar";
        l.threeDPerChar = true;
        l = c.layers.addText("letters");
        l.name = "text autoOrient characters";
        l.threeDPerChar = true;
        l.autoOrient = AutoOrientType.CHARACTERS_TOWARD_CAMERA;
    });
    attempt("mattes", function () {
        var types = [["alpha", TrackMatteType.ALPHA], ["alpha inverted", TrackMatteType.ALPHA_INVERTED],
            ["luma", TrackMatteType.LUMA], ["luma inverted", TrackMatteType.LUMA_INVERTED]];
        var matte = solid("the matte");
        for (var i = 0; i < types.length; i++) solid("trackMatte " + types[i][0]).setTrackMatte(matte, types[i][1]);
    });
    attempt("parent", function () { solid("child").parent = solid("parent"); });
    attempt("null", function () { c.layers.addNull().name = "null"; });
    attempt("shape", function () { c.layers.addShape().name = "shape"; });
    attempt("layer markers", function () { markers(solid("markers").property("ADBE Marker")); });
    attempt("masks", function () {
        var parade = solid("masks").property("ADBE Mask Parade"), path = new Shape();
        path.vertices = [[2, 2], [30, 2], [30, 20]];
        function mask(name, values) {
            var m = parade.addProperty("ADBE Mask Atom");
            m.property("ADBE Mask Shape").setValue(path);
            m = parade.property(parade.numProperties);
            m.name = name;
            for (var k in values) if (values.hasOwnProperty(k)) m[k] = values[k];
        }
        mask("color", { color: [0.1, 0.6, 0.9] });
        mask("inverted", { inverted: true });
        mask("linear", { maskFeatherFalloff: MaskFeatherFalloff.FFO_LINEAR });
        mask("subtract", { maskMode: MaskMode.SUBTRACT });
        mask("none", { maskMode: MaskMode.NONE });
        mask("blur on", { maskMotionBlur: MaskMotionBlur.ON });
        mask("blur off", { maskMotionBlur: MaskMotionBlur.OFF });
        mask("roto", { rotoBezier: true });
        mask("locked", { locked: true });
    });
    // Lights, cameras and a light's picture.
    var l3 = p.items.addComp("lights", 64, 48, 1, 4, 25);
    l3.renderer = "ADBE Calder";
    var kinds = [["parallel", LightType.PARALLEL], ["spot", LightType.SPOT], ["point", LightType.POINT],
        ["ambient", LightType.AMBIENT], ["environment", LightType.ENVIRONMENT]];
    for (i = 0; i < kinds.length; i++) {
        attempt("light " + kinds[i][0], function () { l3.layers.addLight(kinds[i][0], [32, 24]).lightType = kinds[i][1]; });
    }
    attempt("light source", function () {
        var picture = l3.layers.add(sequence("for the light"));
        l3.layer("environment").lightSource = picture;
    });
    attempt("environment layer", function () {
        var l = l3.layers.add(small);
        l.name = "environmentLayer";
        l.environmentLayer = true;
    });
    attempt("one node", function () {
        l3.layers.addCamera("one node", [32, 24]).autoOrient = AutoOrientType.NO_AUTO_ORIENT;
    });
    attempt("camera along path", function () {
        l3.layers.addCamera("along path", [32, 24]).autoOrient = AutoOrientType.ALONG_PATH;
    });
    // On its own: a comp with a solo layer or a locked one.
    attempt("solo", function () {
        var s = comp("solo and lock");
        s.layers.addSolid([1, 0, 0], "plain", 40, 30, 1);
        s.layers.addSolid([1, 0, 0], "solo", 40, 30, 1).solo = true;
        s.layers.addSolid([1, 0, 0], "locked", 40, 30, 1).locked = true;
    });
    p.save(new File(dir + "settings.aep"));
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    p = app.project;
    put(p, before);
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    return refused.length + " refused\n" + refused.join("\n");
})();

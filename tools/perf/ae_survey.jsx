// Builds the scenes of BAE's preview speed survey in After Effects, as
// crates/bae-ui-motion/src/tests/playback_survey.rs builds them in BAE (see
// tools/perf/scenes.md). Footage from tools/perf/make_footage.sh.
//
// Set before running (e.g. with `tools/ae/aectl eval` then `run`):
//   SURVEY_SCENE   "text" | "images" | "video" | "playback" | "precomp" | "adjustment"
//                  | "3d" | "shapes" | "blend" | "effects" | "mixed" | "empty"
//   SURVEY_VARIANT see scenes.md (e.g. "stroke", "animator", "mask+matte", "dof",
//                  "fast_box_blur" …)
//   SURVEY_RES     "1080" | "4k"
//   SURVEY_FOOTAGE footage folder (default /private/tmp/bae-perf)
// Leaves a new project with the comp "Survey" open. Returns the comp's layer count.

(function () {
    var scene = typeof SURVEY_SCENE !== "undefined" ? SURVEY_SCENE : "text";
    var variant = typeof SURVEY_VARIANT !== "undefined" ? SURVEY_VARIANT : "";
    var res = typeof SURVEY_RES !== "undefined" ? SURVEY_RES : "1080";
    var footage = typeof SURVEY_FOOTAGE !== "undefined" ? SURVEY_FOOTAGE : "/private/tmp/bae-perf";
    var W = res === "4k" ? 3840 : 1920, H = res === "4k" ? 2160 : 1080, K = W / 1920;

    if (app.project) app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    // A new project takes these from the last script's: Metal, 8 bpc, no colour management.
    var project = app.project;
    project.gpuAccelType = GpuAccelType.METAL;
    project.bitsPerChannel = 8;
    project.workingSpace = "";
    project.linearizeWorkingSpace = false;
    project.linearBlending = false;
    // Multi-Frame Rendering on, with the share of the CPU a fresh After Effects has.
    app.setMultiFrameRenderingConfig(true, 90);
    var comp = app.project.items.addComp("Survey", W, H, 1, 10, 60);
    // Active from the start: the Layer Styles menu commands act on its selection.
    comp.openInViewer();

    var WANDER = "value + [Math.sin(time*3 + index)*40, Math.cos(time*2 + index)*30]";
    function tr(layer) { return layer.property("ADBE Transform Group"); }
    function cell(i, n, w, h) {
        var cols = Math.ceil(Math.sqrt(n)), rows = Math.ceil(n / cols);
        return [(i % cols) * w / cols + w / cols / 2, Math.floor(i / cols) * h / rows + h / rows / 2];
    }
    // A shape layer with a rectangle of side min(w, h) / 3 (BAE's default for
    // a new rectangle), red fill, turning.
    function shape(c, i, pos) {
        var side = Math.round(Math.min(c.width, c.height) / 3);
        var l = c.layers.addShape();
        l.name = "R" + i;
        var g = l.property("ADBE Root Vectors Group").addProperty("ADBE Vector Group");
        var v = g.property("ADBE Vectors Group");
        v.addProperty("ADBE Vector Shape - Rect").property("ADBE Vector Rect Size").setValue([side, side]);
        v.addProperty("ADBE Vector Graphic - Fill").property("ADBE Vector Fill Color").setValue([0.85, 0.2, 0.2]);
        tr(l).property("ADBE Position").setValue(pos);
        tr(l).property("ADBE Rotate Z").expression = "time*120 + " + i;
        return l;
    }
    function importFile(name) {
        var f = new File(footage + "/" + name);
        if (!f.exists) throw new Error(f.fsName + " missing: run tools/perf/make_footage.sh");
        return app.project.importFile(new ImportOptions(f));
    }
    // An ellipse mask inside w x h, feathered 30 px.
    function ellipseMask(layer, w, h) {
        var m = layer.property("ADBE Mask Parade").addProperty("ADBE Mask Atom");
        var cx = w / 2, cy = h / 2, rx = w * 0.4, ry = h * 0.4, k = 0.5523;
        var s = new Shape();
        s.vertices = [[cx, cy - ry], [cx + rx, cy], [cx, cy + ry], [cx - rx, cy]];
        s.inTangents = [[-rx * k, 0], [0, -ry * k], [rx * k, 0], [0, ry * k]];
        s.outTangents = [[rx * k, 0], [0, ry * k], [-rx * k, 0], [0, -ry * k]];
        s.closed = true;
        m.property("ADBE Mask Shape").setValue(s);
        m.property("ADBE Mask Feather").setValue([30, 30]);
    }
    function addEffect(layer, matchName) {
        return layer.property("ADBE Effect Parade").addProperty(matchName);
    }

    var i, l, pos, still;
    if (scene === "text") {
        var size = 28 * K;
        for (i = 0; i < 100; i++) {
            l = comp.layers.addText("动效预览 Motion " + (i < 10 ? "0" : "") + i);
            var td = l.property("ADBE Text Properties").property("ADBE Text Document");
            var d = td.value;
            d.font = "ArialMT";
            d.fontSize = size;
            d.applyFill = true;
            d.fillColor = [1, 0.9, 0.3];
            d.applyStroke = true;
            d.strokeColor = [0.1, 0.1, 0.4];
            d.strokeWidth = 2 * K;
            td.setValue(d);
            tr(l).property("ADBE Position").setValue(cell(i, 100, W, H));
            tr(l).property("ADBE Rotate Z").expression = "time*60 + " + i;
            if (variant === "animator") {
                var an = l.property("ADBE Text Properties").property("ADBE Text Animators").addProperty("ADBE Text Animator");
                an.property("ADBE Text Animator Properties").addProperty("ADBE Text Rotation").setValue(40);
                var sel = an.property("ADBE Text Selectors").addProperty("ADBE Text Selector");
                sel.property("ADBE Text Percent End").setValue(30);
                sel.property("ADBE Text Percent Offset").expression = "(time*80) % 100";
            }
        }
    } else if (scene === "images") {
        var stills = [["still_square.png", 512, 512], ["still_medium.png", 800, 600],
            ["still_large.png", 1024, 768], ["still_wide.png", 1280, 720]];
        var items = [];
        for (i = 0; i < 4; i++) items.push(importFile(stills[i][0]));
        var layers = [];
        for (i = 0; i < 100; i++) {
            l = comp.layers.add(items[i % 4]);
            l.moveToEnd();
            tr(l).property("ADBE Position").setValue(cell(i, 100, W, H));
            tr(l).property("ADBE Scale").setValue([25 * K, 25 * K]);
            tr(l).property("ADBE Position").expression = WANDER;
            ellipseMask(l, stills[i % 4][1], stills[i % 4][2]);
            layers.push(l);
        }
        if (variant === "mask+matte") {
            for (i = 0; i + 1 < 100; i += 2) layers[i + 1].setTrackMatte(layers[i], TrackMatteType.ALPHA);
        }
    } else if (scene === "video") {
        var clips = [importFile("prores_1080.mov"), importFile("h264_1080.mp4")];
        for (i = 0; i < 20; i++) {
            l = comp.layers.add(clips[i % 2]);
            tr(l).property("ADBE Position").setValue(cell(i, 20, W, H));
            tr(l).property("ADBE Scale").setValue([25 * K, 25 * K]);
            tr(l).property("ADBE Position").expression = WANDER;
            tr(l).property("ADBE Opacity").expression = "60 + 40*Math.sin(time*2 + " + i + ")";
        }
    } else if (scene === "playback") {
        // One clip as large as the comp, a new picture on every frame.
        comp.layers.add(importFile((variant === "prores" ? "prores_" : "h264_") + H + "p60." +
            (variant === "prores" ? "mov" : "mp4")));
    } else if (scene === "shapes") {
        var count = parseInt(variant, 10);
        var small = 400 / Math.ceil(Math.sqrt(count));
        for (i = 0; i < count; i++) {
            l = shape(comp, i, cell(i, count, W, H));
            tr(l).property("ADBE Scale").setValue([small, small]);
        }
    } else if (scene === "precomp") {
        for (var p = 0; p < 10; p++) {
            var inner = app.project.items.addComp("Inner " + p, W / 2, H / 2, 1, 10, 60);
            for (i = 0; i < 20; i++) {
                pos = [(i % 5) * (W / 2) / 5 + (W / 2) / 10, Math.floor(i / 5) * (H / 2) / 4 + (H / 2) / 8];
                l = shape(inner, i, pos);
                tr(l).property("ADBE Scale").setValue([20, 20]);
            }
            l = comp.layers.add(inner);
            tr(l).property("ADBE Position").setValue(cell(p, 10, W, H));
            tr(l).property("ADBE Scale").expression =
                "[40 + 10*Math.sin(time*2 + " + p + "), 40 + 10*Math.sin(time*2 + " + p + ")]";
            tr(l).property("ADBE Rotate Z").expression = "time*45 + " + p;
            if (variant === "collapse") l.collapseTransformation = true;
        }
    } else if (scene === "adjustment") {
        for (i = 0; i < 50; i++) shape(comp, i, cell(i, 50, W, H));
        // Bottom to top: Levels, Curves, Hue/Saturation (BAE adds them in this order at the top).
        var fx = ["ADBE Easy Levels2", "ADBE CurvesCustom", "ADBE HUE SATURATION"];
        for (i = 0; i < 3; i++) {
            l = comp.layers.addSolid([1, 1, 1], "Adjustment " + (i + 1), W, H, 1, 10);
            l.adjustmentLayer = true;
            var e = addEffect(l, fx[i]);
            if (fx[i] === "ADBE Easy Levels2") {
                e.property("ADBE Easy Levels2-0004").setValue(0.8);   // Input White (0–1)
                e.property("ADBE Easy Levels2-0005").setValue(1.3);   // Gamma
            } else if (fx[i] === "ADBE HUE SATURATION") {
                e.property("ADBE HUE SATURATION-0005").setValue(40);  // Master Saturation
            }
            // Curves: an S curve on RGB (0,0) (0.25,0.15) (0.75,0.85) (1,1); set it in
            // the Effect Controls panel, the curve is not scriptable.
        }
    } else if (scene === "3d") {
        for (i = 0; i < 50; i++) {
            pos = cell(i, 50, W, H);
            l = comp.layers.addSolid([0.2 + (i % 5) * 0.15, 0.5, 0.9 - (i % 7) * 0.1],
                "S" + i, Math.round(200 * K), Math.round(200 * K), 1, 10);
            l.threeDLayer = true;
            tr(l).property("ADBE Position").setValue([pos[0], pos[1], (i % 10) * 150 * K - 600 * K]);
            tr(l).property("ADBE Rotate Y").expression = "time*40 + " + i;
        }
        var cam = comp.layers.addCamera("Camera", [W / 2, H / 2]);
        cam.property("ADBE Camera Options Group").property("ADBE Camera Zoom").setValue(1600 * K);
        if (variant === "dof") {
            var co = cam.property("ADBE Camera Options Group");
            co.property("ADBE Camera Depth of Field").setValue(1);
            co.property("ADBE Camera Aperture").setValue(60 * K);
            co.property("ADBE Camera Focus Distance").setValue(1600 * K);
            co.property("ADBE Camera Blur Level").setValue(100);
        }
        tr(cam).property("ADBE Position").expression =
            "value + [Math.sin(time*1.5)*300, Math.cos(time)*150, 0]";
        var light = comp.layers.addLight("Light", [W / 2, H / 2]);
        light.lightType = LightType.POINT;
    } else if (scene === "blend") {
        var modes = [BlendingMode.MULTIPLY, BlendingMode.SCREEN, BlendingMode.OVERLAY, BlendingMode.ADD,
            BlendingMode.DIFFERENCE, BlendingMode.SOFT_LIGHT, BlendingMode.HARD_LIGHT,
            BlendingMode.COLOR_DODGE, BlendingMode.DARKEN, BlendingMode.LIGHTEN];
        for (i = 0; i < 100; i++) {
            l = shape(comp, i, cell(i, 100, W, H));
            l.blendingMode = modes[i % 10];
            if (variant === "modes+styles" && i % 5 === 0) {
                // Layer ▸ Layer Styles ▸ Drop Shadow, Stroke (defaults).
                for (var c = 1; c <= comp.numLayers; c++) comp.layer(c).selected = false;
                l.selected = true;
                // Menu command ids (the names are localized): 9000 Drop Shadow, 9008 Stroke.
                // Looking one up brings the menu up to date; without that they do nothing.
                app.findMenuCommandId("Copy");
                app.executeCommand(9000);
                app.findMenuCommandId("Copy");
                app.executeCommand(9008);
                l.selected = false;
                var styles = l.property("ADBE Layer Styles");
                if (!styles.property("dropShadow/enabled").canSetEnabled || !styles.property("frameFX/enabled").canSetEnabled) {
                    throw new Error("the layer styles were not added");
                }
            }
        }
    } else if (scene === "effects") {
        var params = {
            "fast_box_blur": ["ADBE Box Blur2", [[1, 10]]],
            "levels": ["ADBE Easy Levels2", [[4, 0.8], [5, 1.3]]],
            "curves": ["ADBE CurvesCustom", []],
            "tint": ["ADBE Tint", []],
            "fractal_noise": ["ADBE Fractal Noise", []],
            "turbulent_displace": ["ADBE Turbulent Displace", []],
            "drop_shadow": ["ADBE Drop Shadow", []],
            "glow": ["ADBE Glo2", []],
            "sharpen": ["ADBE Sharpen", [[1, 50]]],
            "transform": ["ADBE Geometry2", [[2, [30, 20]]]]
        };
        for (i = 0; i < 10; i++) {
            l = shape(comp, i, cell(i, 10, W, H));
            var spec = params[variant];
            if (!spec) continue; // "none": shapes only
            var ef = addEffect(l, spec[0]);
            for (var j = 0; j < spec[1].length; j++) {
                var id = spec[1][j][0], v = spec[1][j][1];
                ef.property(spec[0] + "-000" + id).setValue(v);
            }
        }
    } else if (scene === "mixed") {
        for (i = 0; i < 10; i++) {
            pos = cell(i, 10, W, H);
            if (variant === "matte+blur") {
                // Photos, blurred more and less, inside a turning shape.
                l = comp.layers.add(i ? still : (still = importFile("still_wide.png")));
                tr(l).property("ADBE Position").setValue(pos);
                tr(l).property("ADBE Scale").setValue([50 * K, 50 * K]);
                l.setTrackMatte(shape(comp, i, pos), TrackMatteType.ALPHA);
            } else {
                l = shape(comp, i, pos);
                var angle = addEffect(l, "ADBE Drop Shadow").property("ADBE Drop Shadow-0003");
                angle.expression = "time*90 + " + i;
            }
            addEffect(l, "ADBE Gaussian Blur 2").property("ADBE Gaussian Blur 2-0001").expression =
                "20 + 10*Math.sin(time*2 + " + i + ")";
        }
    } else if (scene !== "empty") {
        throw new Error("unknown scene " + scene);
    }
    comp.openInViewer();
    return comp.numLayers;
})();

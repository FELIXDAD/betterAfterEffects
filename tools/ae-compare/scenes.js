// The scenes of the comparison, for BAE and for After Effects alike. ExtendScript, run by
// run.py in BAE, which saves them as .bae and as .aep. FOLDER is where the footage is.
/*global app, File, ImportOptions, BlendingMode, TrackMatteType, AutoOrientType, LightType, FOLDER */
(function () {
    var movie = app.project.importFile(new ImportOptions(new File(FOLDER + '/footage.mov'))),
        still = app.project.importFile(new ImportOptions(new File(FOLDER + '/still.png'))),
        HD = [1920, 1080], UHD = [3840, 2160], FPS = 30;

    // Values with this much less are found again in scenes.aep by run.py, which changes them a little for every
    // rendering: After Effects keeps what it drew on the disk, and would only have to copy it the next time.
    function nearly(value) {
        return value - 0.0123456789;
    }

    function comp(name, size, frames) {
        return app.project.items.addComp(name, size[0], size[1], 1, frames / FPS, FPS);
    }
    function set(layer, name, value) {
        layer.property('ADBE Transform Group').property(name).setValue(value);
    }
    function move(layer, name, from, to) {
        var p = layer.property('ADBE Transform Group').property(name);
        p.setValueAtTime(0, from);
        p.setValueAtTime(layer.containingComp.duration, to);
    }
    function effect(layer, name) {
        return layer.property('ADBE Effect Parade').addProperty(name);
    }
    function animate(p, comp, from, to) {
        p.setValueAtTime(0, from);
        p.setValueAtTime(comp.duration, to);
    }
    function shape(c, i, size) {
        var layer = c.layers.addShape(), group = layer.property('ADBE Root Vectors Group'), p;
        layer.name = 'shape ' + i;
        if (i % 2) {
            p = group.addProperty('ADBE Vector Shape - Ellipse');
            p.property('ADBE Vector Ellipse Size').setValue([size, size]);
        } else {
            p = group.addProperty('ADBE Vector Shape - Rect');
            p.property('ADBE Vector Rect Size').setValue([size * 1.5, size]);
            p.property('ADBE Vector Rect Roundness').setValue(size / 6);
        }
        p = group.addProperty('ADBE Vector Graphic - Fill');
        p.property('ADBE Vector Fill Color').setValue([(i % 5) / 5, (i % 7) / 7, (i % 3) / 3, 1]);
        p = group.addProperty('ADBE Vector Graphic - Stroke');
        p.property('ADBE Vector Stroke Color').setValue([1, 1, 1, 1]);
        p.property('ADBE Vector Stroke Width').setValue(4);
        return layer;
    }
    function text(c, words, size, at) {
        var layer = c.layers.addText(words), p = layer.property('ADBE Text Properties').property('ADBE Text Document'),
            d = p.value;
        d.resetCharStyle();
        d.font = 'ArialMT';
        d.fontSize = size;
        d.applyFill = true;
        d.fillColor = [1, 1, 1];
        p.setValue(d);
        set(layer, 'ADBE Position', at);
        return layer;
    }

    // 1. A 4K movie with colour corrections.
    (function () {
        var c = comp('video-4k', UHD, 60), l = c.layers.add(movie), fx = effect(l, 'ADBE Easy Levels2');
        fx.property('ADBE Easy Levels2-0003').setValue(0.05);
        fx.property('ADBE Easy Levels2-0004').setValue(0.92);
        fx.property('ADBE Easy Levels2-0005').setValue(nearly(1.15));
        fx = effect(l, 'ADBE Brightness & Contrast 2');
        fx.property(1).setValue(8);
        fx.property(2).setValue(15);
        fx = effect(l, 'ADBE HUE SATURATION');
        fx.property('ADBE HUE SATURATION-0004').setValue(12);
        fx.property('ADBE HUE SATURATION-0005').setValue(20);
    }());

    // 2. A 4K picture with a blur that grows and a drop shadow.
    (function () {
        var c = comp('blur-shadow-4k', UHD, 48), l, fx;
        c.layers.addSolid([0.85, 0.87, 0.9], 'back', UHD[0], UHD[1], 1);
        l = c.layers.add(still);
        move(l, 'ADBE Scale', [60, 60], [80, 80]);
        fx = effect(l, 'ADBE Gaussian Blur 2');
        animate(fx.property(1), c, nearly(2), nearly(60));
        fx = effect(l, 'ADBE Drop Shadow');
        fx.property(2).setValue(140);
        fx.property(4).setValue(60);
        fx.property(5).setValue(nearly(80));
    }());

    // 3. 50 shape layers and 10 texts.
    (function () {
        var c = comp('shapes-text', HD, 240), i, l;
        c.layers.addSolid([0.1, 0.1, 0.14], 'back', HD[0], HD[1], 1);
        for (i = 0; i < 50; i += 1) {
            l = shape(c, i, 60 + (i % 9) * 22);
            move(l, 'ADBE Position', [(i * 331) % HD[0], (i * 197) % HD[1]], [(i * 577 + 200) % HD[0], (i * 419 + 90) % HD[1]]);
            move(l, 'ADBE Rotate Z', 0, (i % 7) * 30 - 90);
            set(l, 'ADBE Opacity', 80);
        }
        for (i = 0; i < 10; i += 1) {
            l = text(c, 'Line ' + (i + 1) + ' of ten', 48 + i * 6, [120, 110 + i * 96]);
            move(l, 'ADBE Position', [120, 110 + i * 96], [320 + i * 60, 110 + i * 96]);
        }
    }());

    // 4. 100 layers with blending modes.
    (function () {
        var c = comp('blend-100', HD, 90), modes = [BlendingMode.MULTIPLY, BlendingMode.SCREEN, BlendingMode.OVERLAY,
            BlendingMode.ADD, BlendingMode.SOFT_LIGHT, BlendingMode.DARKEN, BlendingMode.LIGHTEN, BlendingMode.NORMAL], i, l;
        c.layers.addSolid([0.4, 0.45, 0.5], 'back', HD[0], HD[1], 1);
        for (i = 0; i < 100; i += 1) {
            l = c.layers.add(still);
            set(l, 'ADBE Scale', [14 + i % 10, 14 + i % 10]);
            move(l, 'ADBE Position', [(i * 271) % HD[0], (i * 163) % HD[1]], [(i * 443 + 150) % HD[0], (i * 317 + 80) % HD[1]]);
            set(l, 'ADBE Opacity', 40 + (i % 5) * 10);
            l.blendingMode = modes[i % modes.length];
        }
    }());

    // 5. Track mattes, one of them blurred.
    (function () {
        var c = comp('matte-blur', HD, 240), i, l, m, fx;
        c.layers.addSolid([0.15, 0.18, 0.25], 'back', HD[0], HD[1], 1);
        for (i = 0; i < 4; i += 1) {
            l = c.layers.add(movie);
            set(l, 'ADBE Scale', [50, 50]);
            m = shape(c, i, 420);
            move(m, 'ADBE Position', [300 + 420 * i, 250 + 180 * (i % 3)], [1500 - 380 * i, 800 - 160 * (i % 3)]);
            fx = effect(m, 'ADBE Gaussian Blur 2');
            fx.property(1).setValue(nearly(8 + 12 * i));
            l.trackMatteType = i % 2 ? TrackMatteType.LUMA : TrackMatteType.ALPHA;
        }
    }());

    // 6. A pre-comp in a pre-comp in a pre-comp in a pre-comp.
    (function () {
        var inner = still, level, c, i, l, frames = 240;
        for (level = 0; level < 4; level += 1) {
            c = comp(level === 3 ? 'nested' : 'nested ' + (level + 1), HD, frames);
            c.layers.addSolid([0.1 + 0.08 * level, 0.12, 0.3 - 0.05 * level], 'back', HD[0], HD[1], 1);
            for (i = 0; i < 4; i += 1) {
                l = c.layers.add(inner);
                set(l, 'ADBE Scale', level ? [46, 46] : [24, 24]);
                set(l, 'ADBE Position', [480 + 960 * (i % 2), 270 + 540 * Math.floor(i / 2)]);
                move(l, 'ADBE Rotate Z', 0, (i % 2 ? -1 : 1) * (12 + 6 * level));
                set(l, 'ADBE Opacity', 90);
            }
            inner = c;
        }
    }());

    // 7. 3D layers, a camera that moves and two lights.
    (function () {
        var c = comp('scene-3d', HD, 150), i, l, cam, light;
        c.renderer = 'ADBE Advanced 3d';
        for (i = 0; i < 24; i += 1) {
            l = c.layers.add(still);
            l.threeDLayer = true;
            set(l, 'ADBE Scale', [16, 16, 16]);
            set(l, 'ADBE Position', [200 + 300 * (i % 6), 200 + 230 * Math.floor(i / 6), ((i * 37) % 9) * 110 - 400]);
            move(l, 'ADBE Rotate Y', -30 + 5 * i, 30 - 3 * i);
        }
        light = c.layers.addLight('key', [960, 540]);
        light.lightType = LightType.POINT;
        set(light, 'ADBE Position', [700, 250, -1300]);
        light.property('ADBE Light Options Group').property('ADBE Light Intensity').setValue(90);
        light = c.layers.addLight('fill', [960, 540]);
        light.lightType = LightType.AMBIENT;
        light.property('ADBE Light Options Group').property('ADBE Light Intensity').setValue(35);
        cam = c.layers.addCamera('camera', [960, 540]);
        cam.autoOrient = AutoOrientType.CAMERA_OR_POINT_OF_INTEREST;
        set(cam, 'ADBE Anchor Point', [960, 540, 0]);
        move(cam, 'ADBE Position', [500, 300, -2300], [1400, 760, -1900]);
    }());

    // 8. A third-party plug-in, the same one in both.
    (function () {
        var c = comp('s-glow', HD, 120), l = c.layers.add(movie), fx;
        set(l, 'ADBE Scale', [50, 50]);
        if (l.property('ADBE Effect Parade').canAddProperty('S_Glow')) {
            fx = effect(l, 'S_Glow');
            animate(fx.property('S_Glow-0050'), c, nearly(1), nearly(2));
        }
    }());

    // Every layer that is drawn.
    (function () {
        var i, k, c, l, p;
        for (i = 1; i <= app.project.numItems; i += 1) {
            c = app.project.item(i);
            for (k = 1; c instanceof CompItem && k <= c.numLayers; k += 1) {
                l = c.layer(k);
                if (!(l instanceof CameraLayer || l instanceof LightLayer)) {
                    p = l.property('ADBE Transform Group').property('ADBE Opacity');
                    p.setValue(nearly(p.value));
                }
            }
        }
    }());
    return app.project.numItems;
}());

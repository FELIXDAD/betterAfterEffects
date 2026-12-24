// The material of the scenes, made by BAE itself: a comp rendered once as a movie and once as
// a still. ExtendScript, run by run.py.
(function () {
    var W = 3840, H = 2160, FPS = 30, SECONDS = 8, i, t, layer, p, group;
    var comp = app.project.items.addComp('footage', W, H, 1, SECONDS, FPS);
    comp.layers.addSolid([0.1, 0.12, 0.2], 'back', W, H, 1, SECONDS);
    var ramp = comp.layer(1).property('ADBE Effect Parade').addProperty('ADBE Ramp');
    ramp.property(1).setValue([0, 0]);
    ramp.property(2).setValue([0.95, 0.55, 0.2, 1]);
    ramp.property(3).setValue([W, H]);
    ramp.property(4).setValue([0.08, 0.2, 0.55, 1]);
    // Rows of bars, dots and rings that move at speeds of their own: edges, plain areas and
    // fine detail, and nothing that repeats from one frame to the next.
    for (i = 0; i < 60; i += 1) {
        layer = comp.layers.addShape();
        layer.name = 'shape ' + i;
        group = layer.property('ADBE Root Vectors Group');
        if (i % 3 === 0) {
            p = group.addProperty('ADBE Vector Shape - Rect');
            p.property('ADBE Vector Rect Size').setValue([120 + 13 * i, 24 + (i % 7) * 18]);
        } else {
            p = group.addProperty('ADBE Vector Shape - Ellipse');
            p.property('ADBE Vector Ellipse Size').setValue([60 + 9 * i, 60 + 9 * i]);
        }
        if (i % 3 === 2) {
            p = group.addProperty('ADBE Vector Graphic - Stroke');
            p.property('ADBE Vector Stroke Color').setValue([(i % 5) / 5, (i % 7) / 7, 1, 1]);
            p.property('ADBE Vector Stroke Width').setValue(3 + (i % 4) * 5);
        } else {
            p = group.addProperty('ADBE Vector Graphic - Fill');
            p.property('ADBE Vector Fill Color').setValue([(i % 11) / 11, (i % 6) / 6, (i % 4) / 4, 1]);
        }
        t = layer.property('ADBE Transform Group');
        t.property('ADBE Position').setValueAtTime(0, [(i * 731) % W, (i * 397) % H]);
        t.property('ADBE Position').setValueAtTime(SECONDS, [(i * 1291 + 700) % W, (i * 863 + 300) % H]);
        t.property('ADBE Rotate Z').setValueAtTime(0, 0);
        t.property('ADBE Rotate Z').setValueAtTime(SECONDS, 40 * ((i % 5) - 2));
        t.property('ADBE Opacity').setValue(55 + (i % 4) * 15);
    }
    return comp.numLayers;
}());

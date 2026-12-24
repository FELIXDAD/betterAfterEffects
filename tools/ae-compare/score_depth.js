// A flight past 46 pictures that hang in space, with a camera that shakes: the clip of the tracking tests. Rendered once as a
// movie by score.py. ExtendScript, for BAE. FOLDER is where still.png is.
/*global app, File, ImportOptions, AutoOrientType, FOLDER */
(function () {
    var still = app.project.importFile(new ImportOptions(new File(FOLDER + '/still.png'))), c = app.project.items.addComp('depth', 1920, 1080, 1, 100 / 30, 30), i, k, l, cam, p, a, o;
    c.renderer = 'ADBE Advanced 3d'; c.layers.addSolid([0.45, 0.5, 0.55], 'back', 1920, 1080, 1);
    for (i = 0; i < 46; i += 1) { 
        l = c.layers.add(still); l.threeDLayer = true; p = l.property('ADBE Transform Group'); k = 7 + (i * 5) % 9;
        p.property('ADBE Scale').setValue([k, k, k]); p.property('ADBE Position').setValue([-700 + (i * 487) % 3300, -500 + (i * 331) % 2100, -500 + (i * 617) % 3600]);
        p.property('ADBE Rotate Y').setValue((i * 23) % 70 - 35); p.property('ADBE Rotate X').setValue((i * 17) % 50 - 25);
    }
    cam = c.layers.addCamera('camera', [960, 540]); cam.autoOrient = AutoOrientType.NO_AUTO_ORIENT; cam.property('ADBE Camera Options Group').property('ADBE Camera Zoom').setValue(1700);
    p = cam.property('ADBE Transform Group').property('ADBE Position'); o = cam.property('ADBE Transform Group').property('ADBE Rotate Z');
    for (k = 0; k <= 100; k += 1) { 
        a = k / 30;
        p.setValueAtTime(a, [500 + 9 * k + 13 * Math.sin(k * 1.7) + 7 * Math.sin(k * 0.61), 480 + 1.2 * k + 11 * Math.sin(k * 1.31 + 1) + 6 * Math.cos(k * 0.47), -2300 + 5 * k]);
        o.setValueAtTime(a, 0.5 * Math.sin(k * 0.9) + 0.3 * Math.sin(k * 0.37));
    }
    return c.numLayers;
}());

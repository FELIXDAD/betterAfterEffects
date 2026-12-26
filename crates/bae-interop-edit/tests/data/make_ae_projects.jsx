// The projects the .prproj files here were made of: run it in After Effects
// (tools/ae/aectl run), then File > Export > Export Adobe Premiere Project
// with each of the two saved projects open. (No Premiere is needed for that.)
//
// The footage, made with ffmpeg in FOLDER:
//   ffmpeg -f lavfi -i testsrc2=s=1280x720:r=25:d=4 -f lavfi -i sine=f=440:r=48000:d=4 -c:v prores_ks -profile:v 0 -c:a pcm_s16le -ac 2 clip_a.mov
//   ffmpeg -f lavfi -i gradients=s=1920x1080:r=25:d=6:c0=red:c1=blue:speed=0.02 -c:v prores_ks -profile:v 0 clip_b.mov
//   ffmpeg -f lavfi -i testsrc=s=1920x1080:r=30000/1001:d=4 -c:v prores_ks -profile:v 0 clip_ntsc.mov
//   ffmpeg -f lavfi -i gradients=s=800x600:c0=green:c1=yellow -frames:v 1 still.png
//   ffmpeg -f lavfi -i sine=f=880:r=48000:d=5 -ac 2 tone.wav
//
// Then the footage's folder was written as /footage in the files.
var FOLDER = "/private/tmp/bae-timeline/";

// ae_main.prproj
(function () {
  var M = FOLDER;
  app.newProject();
  var p = app.project;
  function imp(n) { return p.importFile(new ImportOptions(new File(M + n))); }
  var a = imp("clip_a.mov"), b = imp("clip_b.mov"), n = imp("clip_ntsc.mov"), s = imp("still.png"), w = imp("tone.wav");
  var inner = p.items.addComp("Inner", 1280, 720, 1, 4, 25);
  var i1 = inner.layers.add(a); i1.name = "inner a";
  i1.property("ADBE Transform Group").property("ADBE Opacity").setValue(50);
  var c = p.items.addComp("Main", 1920, 1080, 1, 10, 25);
  // V1: plain clip, trimmed.
  var l1 = c.layers.add(b); l1.name = "plain trimmed"; l1.startTime = -1; l1.inPoint = 0; l1.outPoint = 3;
  // V2: keys.
  var l2 = c.layers.add(a); l2.name = "keyed"; l2.startTime = 2; l2.inPoint = 2.4; l2.outPoint = 5.6;
  var t = l2.property("ADBE Transform Group");
  var pos = t.property("ADBE Position");
  pos.setValuesAtTimes([2.4, 3, 4, 5], [[960, 540], [1200, 300], [700, 800], [960, 540]]);
  pos.setSpatialTangentsAtKey(2, [-100, 0, 0], [150, 60, 0]);
  pos.setTemporalEaseAtKey(2, [new KeyframeEase(0, 60)], [new KeyframeEase(0, 75)]);
  pos.setInterpolationTypeAtKey(3, KeyframeInterpolationType.LINEAR, KeyframeInterpolationType.HOLD);
  var sc = t.property("ADBE Scale");
  sc.setValuesAtTimes([2.4, 4.4], [[100, 100], [150, 150]]);
  sc.setTemporalEaseAtKey(1, [new KeyframeEase(0, 33.33), new KeyframeEase(0, 33.33), new KeyframeEase(0, 33.33)]);
  t.property("ADBE Rotate Z").setValuesAtTimes([2.4, 5], [0, 400]);
  t.property("ADBE Anchor Point").setValue([600, 350]);
  t.property("ADBE Opacity").setValuesAtTimes([2.4, 3, 5.6], [0, 100, 40]);
  var bl = l2.property("ADBE Effect Parade").addProperty("ADBE Gaussian Blur 2");
  bl.property(1).setValuesAtTimes([2.4, 4], [0, 30]);
  l2.property("ADBE Audio Group").property("ADBE Audio Levels").setValuesAtTimes([2.4, 5], [[-20, -20], [0, 0]]);
  // V3: speed 200 %, non uniform scale, blend mode.
  var l3 = c.layers.add(n); l3.name = "double speed"; l3.stretch = 50; l3.startTime = 1; l3.blendingMode = BlendingMode.SCREEN;
  l3.property("ADBE Transform Group").property("ADBE Scale").setValue([50, 80]);
  // V4: still, half speed does not matter.
  var l4 = c.layers.add(s); l4.name = "still"; l4.inPoint = 6; l4.outPoint = 8; l4.property("ADBE Transform Group").property("ADBE Position").setValue([400, 300]);
  // V5: nested, hidden.
  var l5 = c.layers.add(inner); l5.name = "nested"; l5.startTime = 6; l5.enabled = false;
  // V6: reversed.
  var l6 = c.layers.add(a); l6.name = "reversed"; l6.stretch = -100; l6.startTime = 9; 
  // V7: time remap.
  var l7 = c.layers.add(a); l7.name = "remapped"; l7.startTime = 0; l7.timeRemapEnabled = true;
  var tr = l7.property("ADBE Time Remapping"); tr.setValueAtTime(1, 2); tr.setValueAtTime(4, 3); l7.outPoint = 5; l7.audioEnabled = false;
  // solid and its colour, tint, levels.
  var l8 = c.layers.addSolid([0.2, 0.4, 0.6], "Blue Solid", 1920, 1080, 1, 2); l8.startTime = 8;
  l8.property("ADBE Effect Parade").addProperty("ADBE Tint").property(3).setValue(60);
  var l9 = c.layers.add(w); l9.name = "music"; l9.startTime = 0.5; l9.property("ADBE Audio Group").property("ADBE Audio Levels").setValue([-6, -6]);
  var l10 = c.layers.addText("Hello"); l10.name = "title"; l10.outPoint = 2;
  var m = new MarkerValue("comp marker"); m.duration = 1; c.markerProperty.setValueAtTime(2, m);
  l1.property("ADBE Marker").setValueAtTime(1, new MarkerValue("layer marker"));
  c.openInViewer();
  var f = new File(FOLDER + "ae_main.aep");
  p.save(f);
  return p.numItems;
})();

// ae_kinds.prproj
(function () {
  var M = FOLDER, log = [];
  function go(n, f) { try { f(); } catch (e) { log.push(n + ": " + e.message); } }
  app.newProject();
  var p = app.project;
  function imp(n) { return p.importFile(new ImportOptions(new File(M + n))); }
  var a = imp("clip_a.mov"), b = imp("clip_b.mov"), n = imp("clip_ntsc.mov"), s = imp("still.png"), w = imp("tone.wav");
  function T(l, m) { return l.property("ADBE Transform Group").property(m); }
  // A: every blending mode, a second each.
  var cb = p.items.addComp("Blend", 640, 360, 1, 60, 25), i = 0;
  for (var k in BlendingMode) go("blend " + k, function () {
    var l = cb.layers.addSolid([i / 60, 0.5, 0.5], "bm " + k, 640, 360, 1, 1);
    l.blendingMode = BlendingMode[k]; l.startTime = i; i++;
  });
  // B: keys on stretched and reversed layers.
  var cs = p.items.addComp("SpeedKeys", 1280, 720, 1, 20, 25);
  function op(l, t, v) { T(l, "ADBE Opacity").setValuesAtTimes(t, v); }
  var x = cs.layers.add(b); x.stretch = 50; x.startTime = 1; x.inPoint = 1.4; x.outPoint = 3; op(x, [1.4, 2, 3], [10, 60, 90]);
  x = cs.layers.add(b); x.stretch = 200; x.startTime = 2; x.inPoint = 4; x.outPoint = 8; op(x, [4, 6, 8], [11, 61, 91]);
  x = cs.layers.add(b); x.stretch = -100; x.startTime = 12; log.push("rev " + x.startTime + " " + x.inPoint + " " + x.outPoint); op(x, [7, 8, 10], [12, 62, 92]);
  x = cs.layers.add(b); x.stretch = -50; x.startTime = 19; log.push("rev50 " + x.startTime + " " + x.inPoint + " " + x.outPoint); op(x, [16.4, 17, 18], [13, 63, 93]);
  x = cs.layers.add(w); x.stretch = 50; x.startTime = 3; x.property("ADBE Audio Group").property("ADBE Audio Levels").setValue([-10, -4]);
  // C: effects, one solid each.
  var fx = ["ADBE Easy Levels2", "ADBE Pro Levels2", "ADBE Box Blur2", "ADBE Drop Shadow", "ADBE Fill", "ADBE Ramp", "ADBE HUE SATURATION", "ADBE CurvesCustom", "ADBE Lumetri", "ADBE Geometry2", "ADBE Invert", "ADBE Noise2", "ADBE Mirror", "ADBE Corner Pin", "ADBE Linear Wipe", "ADBE Radial Wipe", "ADBE Tile", "ADBE Mosaic", "ADBE Brightness & Contrast 2", "ADBE Exposure2", "ADBE Glo2", "ADBE Motion Blur", "ADBE Radial Blur", "ADBE Turbulent Displace", "ADBE Fractal Noise", "ADBE Bulge", "ADBE Set Matte3", "ADBE Luma Key", "ADBE Color Balance 2", "ADBE Black&White", "ADBE Tint", "ADBE Offset", "ADBE Spherize", "ADBE Wave Warp", "ADBE Roughen Edges", "ADBE Strobe", "ADBE Echo", "ADBE Posterize Time", "ADBE Timewarp", "ADBE Leave Color", "ADBE Change To Color", "ADBE Cell Pattern", "ADBE Grid", "ADBE 4ColorGradient", "ADBE Lens Flare", "ADBE Lightning 2", "ADBE Circle", "ADBE Checkerboard", "ADBE Eyedropper Fill", "ADBE Stereo Mixer", "CC Sphere", "ADBE Unsharp Mask2", "ADBE Sharpen", "ADBE Venetian Blinds", "ADBE Block Dissolve", "ADBE Gradient Wipe", "ADBE Camera Lens Blur", "ADBE Channel Blur", "ADBE Compound Blur", "ADBE Alpha Levels3", "ADBE Threshold2", "ADBE Posterize", "ADBE Photo Filter", "ADBE Find Edges", "ADBE Emboss", "ADBE Texturize", "ADBE Brush Strokes", "ADBE Color Emboss", "ADBE Twirl", "ADBE Polar Coordinates", "ADBE Basic 3D", "ADBE SubspaceStabilizer", "ADBE Rolling Shutter", "ADBE Ultra Key"];
  var cf = p.items.addComp("Effects", 640, 360, 1, 100, 25); i = 0;
  for (var j = 0; j < fx.length; j++) go("fx " + fx[j], function () {
    var l = cf.layers.addSolid([0.5, i / 100, 0.5], "fx " + fx[j], 640, 360, 1, 1);
    try { var e = l.property("ADBE Effect Parade").addProperty(fx[j]); } catch (err) { l.remove(); throw err; }
    l.startTime = i; i++;
  });
  // D: other kinds of layers.
  var cd = p.items.addComp("Kinds", 1280, 720, 1, 20, 25);
  go("adj", function () { var l = cd.layers.addSolid([1, 1, 1], "adjustment", 1280, 720, 1, 2); l.adjustmentLayer = true; l.property("ADBE Effect Parade").addProperty("ADBE Gaussian Blur 2").property(1).setValue(12); });
  go("null", function () { var l = cd.layers.addNull(2); l.name = "null"; l.startTime = 2; });
  go("text", function () { var l = cd.layers.addText("Hi"); l.startTime = 4; l.outPoint = 6; });
  go("shape", function () { var l = cd.layers.addShape(); l.name = "shape"; l.startTime = 6; l.outPoint = 8; });
  go("mask", function () { var l = cd.layers.addSolid([1, 0, 0], "masked", 1280, 720, 1, 2); l.startTime = 8; var m = l.property("ADBE Mask Parade").addProperty("ADBE Mask Atom"); var sh = new Shape(); sh.vertices = [[100, 100], [600, 100], [600, 500], [100, 500]]; sh.closed = true; m.property("ADBE Mask Shape").setValue(sh); m.property("ADBE Mask Feather").setValue([20, 20]); });
  go("remap", function () { var l = cd.layers.add(a); l.startTime = 10; l.timeRemapEnabled = true; var r = l.property("ADBE Time Remapping"); r.setValueAtTime(11, 2); r.setValueAtTime(13, 3); });
  go("freeze", function () { var l = cd.layers.add(a); l.startTime = 15; l.timeRemapEnabled = true; var r = l.property("ADBE Time Remapping"); while (r.numKeys > 1) r.removeKey(2); r.setInterpolationTypeAtKey(1, KeyframeInterpolationType.HOLD); });
  // E: rates, start time, pixel aspect.
  var ce = p.items.addComp("NTSC", 1920, 1080, 1, 10, 29.97); ce.displayStartTime = 3600;
  x = ce.layers.add(n); x.startTime = 1.001; x.stretch = 100; op(x, [1.001, 2.002], [0, 100]);
  ce.markerProperty.setValueAtTime(1.001, new MarkerValue("ntsc"));
  var cp = p.items.addComp("PAR", 720, 576, 1.0940170940170941, 4, 25); cp.layers.add(s);
  p.items.addComp("Film", 1920, 1080, 1, 4, 23.976).layers.add(n);
  // F: eases.
  var cz = p.items.addComp("Eases", 1000, 500, 1, 10, 25);
  x = cz.layers.add(a);
  var o = T(x, "ADBE Opacity"); o.setValuesAtTimes([0, 1, 2, 3, 4], [0, 100, 20, 80, 50]);
  o.setTemporalEaseAtKey(1, [new KeyframeEase(0, 40)], [new KeyframeEase(0, 40)]);
  o.setInterpolationTypeAtKey(1, KeyframeInterpolationType.BEZIER, KeyframeInterpolationType.BEZIER);
  o.setInterpolationTypeAtKey(2, KeyframeInterpolationType.BEZIER, KeyframeInterpolationType.BEZIER); o.setTemporalEaseAtKey(2, [new KeyframeEase(20, 50)], [new KeyframeEase(-30, 70)]);
  o.setInterpolationTypeAtKey(3, KeyframeInterpolationType.HOLD, KeyframeInterpolationType.HOLD);
  o.setInterpolationTypeAtKey(4, KeyframeInterpolationType.LINEAR, KeyframeInterpolationType.BEZIER); o.setTemporalEaseAtKey(4, [new KeyframeEase(0, 10)], [new KeyframeEase(0, 90)]);
  var ps = T(x, "ADBE Position"); ps.setValuesAtTimes([0, 1, 2], [[500, 250], [800, 100], [200, 400]]);
  ps.setInterpolationTypeAtKey(1, KeyframeInterpolationType.BEZIER, KeyframeInterpolationType.BEZIER); ps.setTemporalEaseAtKey(1, [new KeyframeEase(0, 33.3333)], [new KeyframeEase(0, 33.3333)]);
  ps.setInterpolationTypeAtKey(2, KeyframeInterpolationType.BEZIER, KeyframeInterpolationType.BEZIER); ps.setTemporalEaseAtKey(2, [new KeyframeEase(300, 50)], [new KeyframeEase(400, 25)]);
  ps.setSpatialTangentsAtKey(1, [0, 0, 0], [0, 0, 0]); ps.setSpatialTangentsAtKey(2, [0, 0, 0], [0, 0, 0]); ps.setSpatialTangentsAtKey(3, [0, 0, 0], [0, 0, 0]);
  var sc = T(x, "ADBE Scale"); sc.setValuesAtTimes([0, 2], [[100, 100], [50, 150]]);
  sc.setInterpolationTypeAtKey(1, KeyframeInterpolationType.BEZIER, KeyframeInterpolationType.BEZIER);
  sc.setTemporalEaseAtKey(1, [new KeyframeEase(0, 60), new KeyframeEase(0, 60), new KeyframeEase(0, 60)], [new KeyframeEase(0, 60), new KeyframeEase(0, 80), new KeyframeEase(0, 60)]);
  p.save(new File(FOLDER + "ae_kinds.aep"));
  return log.join(" | ");
})();

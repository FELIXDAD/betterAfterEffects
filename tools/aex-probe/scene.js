// The scenes the probe is asked in: the same script builds them in After Effects
// and in BAE. Each is one comp named "c<number>"; the probe's "Case" says the
// number. Add yours at the end with the next free number; plain ES3.
var PROBE = "BAE Probe", LEGACY = "BAE Probe Legacy", W = 320, H = 180, scenes = [];
function comp(name, w, h, seconds, fps) { return app.project.items.addComp(name, w || W, h || H, 1, seconds || 4, fps || 25); }
function solid(c, name, w, h, color) { return c.layers.addSolid(color || [1, 0.6, 0.2], name, w || W, h || H, 1); }
// The probe on `layer`, as scene `n`.
function probe(layer, n, name) {
  var fx = layer.property("ADBE Effect Parade").addProperty(name || PROBE);
  fx.property("Case").setValue(n);
  // Other groups in the same AE: not the pictures it kept of the last one.
  if (typeof SALT !== "undefined" && SALT) fx.property("Salt").setValue(SALT);
  return fx;
}
// A scene: its comp, with something below, and the times it is drawn at.
function scene(n, times, build) {
  var c = comp("c" + n), below = solid(c, "below", 160, 90, [0.1, 0.3, 0.6]);
  build(c, n, below);
  scenes.push({ name: "c" + n, times: times || [0.4] });
}

scene(1, [0, 0.4, 1], function (c, n) { probe(solid(c, "plain"), n); });
scene(2, null, function (c, n) {
  var l = solid(c, "big", 500, 300);
  l.property("ADBE Transform Group").property("ADBE Scale").setValue([50, 80, 100]);
  l.property("ADBE Transform Group").property("ADBE Rotate Z").setValue(20);
  probe(l, n);
});
scene(3, null, function (c, n) { probe(c.layers.addText("Probe"), n); });
scene(4, null, function (c, n) {
  var l = c.layers.addShape(), g = l.property("ADBE Root Vectors Group").addProperty("ADBE Vector Group"), v = g.property("ADBE Vectors Group");
  v.addProperty("ADBE Vector Shape - Rect").property("ADBE Vector Rect Size").setValue([120, 70]);
  v.addProperty("ADBE Vector Graphic - Fill").property("ADBE Vector Fill Color").setValue([0.2, 0.8, 0.4, 1]);
  probe(l, n);
});
scene(5, null, function (c, n) {
  var inner = comp("inner" + n, 200, 100); solid(inner, "in", 80, 40);
  probe(c.layers.add(inner), n);
});
scene(6, null, function (c, n) { var l = solid(c, "adjust"); l.adjustmentLayer = true; probe(l, n); });
scene(7, null, function (c, n) {
  var l = solid(c, "three", 200, 100); l.threeDLayer = true;
  l.property("ADBE Transform Group").property("ADBE Rotate Y").setValue(30);
  c.layers.addCamera("camera", [160, 90]); probe(l, n);
});
scene(8, null, function (c, n) {
  var l = solid(c, "masked"), i, m, s;
  for (i = 0; i < 2; i += 1) {
    m = l.property("ADBE Mask Parade").addProperty("ADBE Mask Atom"); s = new Shape();
    s.vertices = [[20 + 100 * i, 20], [120 + 100 * i, 20], [70 + 100 * i, 120]]; s.closed = true;
    m.property("ADBE Mask Shape").setValue(s);
  }
  probe(l, n);
});
scene(9, null, function (c, n, below) {
  var l = solid(c, "child", 100, 60), t = solid(c, "matte", 90, 90, [1, 1, 1]);
  l.parent = below; l.blendingMode = BlendingMode.MULTIPLY; l.trackMatteType = TrackMatteType.ALPHA;
  probe(l, n);
});
scene(10, [1.2], function (c, n) { var l = solid(c, "stretched"); l.stretch = 200; l.startTime = 1; probe(l, n); });
scene(11, [0, 0.4], function (c, n) {
  var fx = probe(solid(c, "animated"), n);
  fx.property("Point").setValueAtTime(0, [40, 60]); fx.property("Point").setValueAtTime(1, [280, 130]);
  fx.property("Float").expression = "time * 10";
});
scene(12, null, function (c, n) { var l = solid(c, "blurred"); c.motionBlur = true; l.motionBlur = true; c.shutterAngle = 200; c.shutterPhase = -45; probe(l, n); });
scene(13, null, function (c, n) { probe(solid(c, "half"), n); c.resolutionFactor = [2, 2]; });
scene(14, null, function (c, n) {
  var l = solid(c, "chain"); l.property("ADBE Effect Parade").addProperty("ADBE Gaussian Blur 2").property(1).setValue(8);
  probe(l, n); l.property("ADBE Effect Parade").addProperty("ADBE Invert");
});
scene(15, null, function (c, n) {
  var inner = comp("inner" + n, 200, 100), l; solid(inner, "in", 80, 40);
  l = c.layers.add(inner); l.collapseTransformation = true; probe(l, n);
});
scene(16, [0, 0.4], function (c, n) { probe(solid(c, "legacy"), n, LEGACY); });
scene(17, null, function (c, n, below) { var fx = probe(solid(c, "layer param", 200, 120), n); fx.property("Layer").setValue(below.index); });
// Arbitrary data with two keyframes: who makes what is between them. (No script can
// set such data: while the file is there, the probe's copies hold its number.)
function dataKey(d, time, value) {
  var f = typeof DATA === "undefined" ? null : new File(DATA);
  try { if (f) { f.open("w"); f.write(String(value)); f.close(); } } catch (e) {}
  d.addKey(time);
  if (f) f.remove();
}
scene(18, [0, 0.4, 1, 1.6], function (c, n) {
  var fx = probe(solid(c, "data keys"), n), d = fx.property("Data");
  try { dataKey(d, 0, 10); dataKey(d, 1, 20); } catch (e) { fx.property("Float").setValue(-1); }
});
// The same with eases: slow at both ends; and with a speed, over half a second and two.
scene(19, [0.25, 0.5, 0.75], function (c, n) {
  var d = probe(solid(c, "data eased"), n).property("Data"), e = [new KeyframeEase(0, 33.3333)];
  dataKey(d, 0, 10); dataKey(d, 1, 20); d.setTemporalEaseAtKey(1, e, e); d.setTemporalEaseAtKey(2, e, e);
});
scene(20, [0.1, 0.25, 1, 2], function (c, n) {
  var d = probe(solid(c, "data speeds"), n).property("Data"), a = [new KeyframeEase(1, 50)], b = [new KeyframeEase(2, 25)];
  dataKey(d, 0, 10); dataKey(d, 0.5, 20); dataKey(d, 2.5, 60);
  d.setTemporalEaseAtKey(1, a, b); d.setTemporalEaseAtKey(2, a, b); d.setTemporalEaseAtKey(3, a, b);
});
// 40 on: what a frame says of quality, pixel shape, resolution, time and place.
scene(40, null, function (c, n) { var l = solid(c, "draft"); l.quality = LayerQuality.DRAFT; probe(l, n); });
(function () {
  function wide(n, comp_par, layer_par) {
    var c = app.project.items.addComp("c" + n, W, H, comp_par, 4, 25), l = c.layers.addSolid([1, 0.6, 0.2], "wide", 200, 120, layer_par);
    probe(l, n); scenes.push({ name: "c" + n, times: [0.4] });
  }
  wide(41, 2, 2); wide(42, 1, 2); wide(43, 2, 1); wide(44, 1.0940170940171, 1.0940170940171);
}());
scene(45, null, function (c, n) { probe(solid(c, "third"), n); c.resolutionFactor = [3, 3]; });
scene(46, null, function (c, n) { probe(solid(c, "uneven", 201, 121), n); c.resolutionFactor = [2, 4]; });
scene(47, [0.4], function (c, n) { var l = solid(c, "backwards"); l.stretch = -100; l.startTime = 3; probe(l, n); });
scene(48, [0.4], function (c, n) { var l = solid(c, "quicker"); l.stretch = 50; l.startTime = 0; probe(l, n); });
scene(49, [0.4, 1], function (c, n) {
  var inner = comp("inner" + n, 200, 100, 2, 10), l; solid(inner, "in", 80, 40);
  l = c.layers.add(inner); l.timeRemapEnabled = true; probe(l, n);
});
scene(50, [0.4], function (c, n) { var inner = comp("inner" + n, 200, 100, 2, 10); solid(inner, "in", 80, 40); probe(c.layers.add(inner), n); });
scene(51, [0.4], function (c, n) { var l = solid(c, "trimmed"); l.inPoint = 0.2; l.outPoint = 2; probe(l, n); });
scene(52, [0.4], function (c, n) { var l = solid(c, "outside", 200, 120); l.property("ADBE Transform Group").property("ADBE Position").setValue([10, 170]); probe(l, n); });
(function () {
  var rates = [23.976, 29.97, 60, 12.5], i, c, l;
  for (i = 0; i < 4; i += 1) {
    c = comp("c" + (53 + i), 64, 40, 4, rates[i]); l = solid(c, "rate", 64, 40); probe(l, 53 + i);
    scenes.push({ name: "c" + (53 + i), times: [0.5] });
  }
}());
scene(57, null, function (c, n) { var l = solid(c, "legacy draft", 200, 120); l.quality = LayerQuality.DRAFT; l.property("ADBE Transform Group").property("ADBE Position").setValue([10, 170]); probe(l, n, LEGACY); });
scene(58, null, function (c, n) { probe(solid(c, "legacy half", 201, 121), n, LEGACY); c.resolutionFactor = [2, 2]; });
// 60 on: effects without SmartFX: what they are told, a larger picture, a smaller one, none (groups/frames.rs).
function moved(l, x, y) { l.property("ADBE Transform Group").property("ADBE Position").setValue([x, y]); return l; }
scene(60, null, function (c, n) { probe(moved(solid(c, "legacy, half outside", 200, 100), 20, 30), n, LEGACY); });
scene(61, null, function (c, n) { probe(solid(c, "larger", 100, 60), n, LEGACY); });
scene(62, null, function (c, n) { probe(moved(solid(c, "larger, half outside", 200, 100), 20, 30), n, LEGACY); });
scene(63, null, function (c, n) { probe(solid(c, "larger, half", 100, 60), n, LEGACY); c.resolutionFactor = [2, 2]; });
scene(64, null, function (c, n) { probe(c.layers.addText("Larger"), n, LEGACY); });
scene(65, null, function (c, n) {
  var l = solid(c, "larger after a blur", 100, 60); l.property("ADBE Effect Parade").addProperty("ADBE Gaussian Blur 2").property(1).setValue(8);
  probe(l, n, LEGACY);
});
scene(66, null, function (c, n) { probe(solid(c, "smaller", 100, 60), n, LEGACY); });
scene(67, null, function (c, n) { probe(solid(c, "nothing", 100, 60), n, LEGACY); });
(function () {
  var rates = [6, 10, 12, 15, 24, 30, 48, 50, 59.94, 100, 120, 14.985, 99], i, c, l;
  for (i = 0; i < rates.length; i += 1) {
    c = comp("c" + (70 + i), 64, 40, 4, rates[i]); l = solid(c, "rate", 64, 40); probe(l, 70 + i);
    scenes.push({ name: "c" + (70 + i), times: [0.5] });
  }
}());
scene(83, [0.5], function (c, n) { c.duration = 7300; probe(solid(c, "long", 64, 40), n); });
scene(84, [0.5], function (c, n) { var l = solid(c, "a bit slower", 64, 40); l.stretch = 120; l.startTime = 0; probe(l, n); });
scene(85, [0.5], function (c, n) { var l = solid(c, "backwards slower", 64, 40); l.stretch = -200; l.startTime = 3; probe(l, n); });
// 100 on: the area asked for in 3D and before a blur, masks without SmartFX, layers beside their time (groups/frames.rs).
function deep(n, w, h, lw, lh, turn, x) {
  var c = app.project.items.addComp("c" + n, w, h, 1, 4, 25), l = c.layers.addSolid([1, 0.6, 0.2], "deep", lw, lh, 1);
  l.threeDLayer = true; l.property("ADBE Transform Group").property("ADBE Rotate Y").setValue(turn);
  if (x !== undefined) l.property("ADBE Transform Group").property("ADBE Position").setValue([x, h / 2, 0]);
  probe(l, n); scenes.push({ name: "c" + n, times: [0.4] });
}
deep(100, 640, 360, 400, 300, 30); deep(101, 320, 180, 200, 100, 0); deep(102, 320, 180, 200, 100, 0, 400); deep(103, 320, 180, 60, 300, 80);
scene(104, null, function (c, n) {
  var l = solid(c, "before a blur", 200, 100); probe(l, n);
  l.property("ADBE Effect Parade").addProperty("ADBE Gaussian Blur 2").property(1).setValue(20);
});
scene(105, null, function (c, n) {
  var l = solid(c, "legacy, masked", 200, 100), m = l.property("ADBE Mask Parade").addProperty("ADBE Mask Atom"), s = new Shape();
  s.vertices = [[20, 30], [120, 30], [120, 80], [20, 80]]; s.closed = true; m.property("ADBE Mask Shape").setValue(s); probe(l, n, LEGACY);
});
scene(106, [0.4, 1.6], function (c, n) { var l = solid(c, "a while", 200, 100); l.inPoint = 0.2; l.outPoint = 0.48; if (n) probe(l, n); });
scene(107, [0.4], function (c, n) {
  var inner = comp("inner" + n, 200, 100, 0.6), l; solid(inner, "in", 80, 40); l = c.layers.add(inner); probe(l, n);
});
// 110 on: the switches of a comp and of its layers, cameras, masks of every kind (groups/aegp.rs).
scene(110, null, function (c, n) { c.hideShyLayers = true; probe(solid(c, "shy hidden", 64, 40), n); });
scene(111, null, function (c, n) { c.frameBlending = true; probe(solid(c, "frames blended", 64, 40), n); });
scene(112, null, function (c, n) { c.preserveNestedResolution = true; probe(solid(c, "own resolution", 64, 40), n); });
scene(113, null, function (c, n) { c.preserveNestedFrameRate = true; probe(solid(c, "own rate", 64, 40), n); });
scene(114, [1.2], function (c, n) {
  c.displayStartTime = 2; c.workAreaStart = 1; c.workAreaDuration = 2; c.motionBlur = true; c.shutterAngle = 90; c.shutterPhase = 30;
  probe(solid(c, "started later", 64, 40), n);
});
scene(115, null, function (c, n) {
  var a = solid(c, "locked guide", 64, 40), b = solid(c, "solo shy blur", 64, 40), d = solid(c, "draft adjust", 64, 40);
  probe(b, n); a.guideLayer = true; a.locked = true; b.shy = true; b.solo = true; b.motionBlur = true; d.adjustmentLayer = true; d.quality = LayerQuality.DRAFT; d.effectsActive = false;
});
scene(116, null, function (c, n) {
  var l = solid(c, "deep", 200, 100), k; l.threeDLayer = true; l.property("ADBE Transform Group").property("ADBE Position").setValue([200, 60, 80]);
  k = c.layers.addCamera("camera", [160, 90]); k.property("ADBE Transform Group").property("ADBE Position").setValue([100, 50, -300]); probe(l, n);
  k.autoOrient = AutoOrientType.NO_AUTO_ORIENT; k.property("ADBE Transform Group").property("ADBE Rotate Y").setValue(10);
});
scene(117, null, function (c, n) {
  var l = solid(c, "masks", 200, 100), i, m, s, modes = [MaskMode.ADD, MaskMode.SUBTRACT, MaskMode.INTERSECT];
  for (i = 0; i < 3; i += 1) {
    m = l.property("ADBE Mask Parade").addProperty("ADBE Mask Atom"); s = new Shape();
    s.vertices = [[20 + 20 * i, 10], [120 + 20 * i, 10], [120 + 20 * i, 80], [20 + 20 * i, 80]]; s.closed = true;
    m.property("ADBE Mask Shape").setValue(s); m.maskMode = modes[i];
  }
  probe(l, n);
});
scene(118, null, function (c, n) {
  var l = solid(c, "soft mask", 200, 100), m = l.property("ADBE Mask Parade").addProperty("ADBE Mask Atom"), s = new Shape();
  s.vertices = [[50, 30], [120, 30], [120, 60], [50, 60]]; s.closed = true;
  m.property("ADBE Mask Shape").setValue(s); m.property("ADBE Mask Feather").setValue([10, 6]); m.property("ADBE Mask Offset").setValue(4); probe(l, n);
});
scene(119, null, function (c, n) {
  var l = solid(c, "turned", 200, 100), t = l.property("ADBE Transform Group"), p = solid(c, "parent", 40, 40);
  p.property("ADBE Transform Group").property("ADBE Rotate Z").setValue(30); l.parent = p; t.property("ADBE Scale").setValue([50, 80]); t.property("ADBE Anchor Point").setValue([20, 30]); probe(l, n);
});
scene(120, null, function (c, n) {
  var l = solid(c, "masks of other kinds", 200, 100), i, m, s, modes = [MaskMode.NONE, MaskMode.ADD, MaskMode.ADD];
  for (i = 0; i < 3; i += 1) {
    m = l.property("ADBE Mask Parade").addProperty("ADBE Mask Atom"); s = new Shape();
    s.vertices = [[60 + 20 * i, 30], [100 + 20 * i, 50], [60 + 20 * i, 70]]; s.closed = i < 2; s.outTangents = [[40, -30], [0, 0], [0, 0]];
    m.property("ADBE Mask Shape").setValue(s); m.maskMode = modes[i]; if (i === 1) m.inverted = true;
  }
  probe(l, n);
});
scene(121, null, function (c, n) {
  var l = solid(c, "lit", 64, 40), t; l.threeDLayer = true; t = c.layers.addLight("light", [60, 20]); if (t) probe(l, n);
});
// 180 on: what a layer sounds like (groups/audio.rs).
(function () {
  if (typeof WAVE === "undefined") return;
  function heard(n, times, change) {
    scene(n, times, function (c, n) {
      var l = solid(c, "listens", 64, 40), fx = probe(l, n), s = c.layers.add(app.project.importFile(new ImportOptions(new File(WAVE))));
      s.moveToEnd(); change(s, l); fx.property("Layer").setValue(s.index);
    });
  }
  heard(180, [0, 0.4, 1], function () {});
  heard(181, [0.4, 1], function (s) { s.startTime = 0.5; s.inPoint = 0.7; });
  heard(182, [0.4], function (s) { s.stretch = 200; s.startTime = 0; });
  heard(183, [0.4], function (s) { var g = s.property("ADBE Audio Group"); if (g) g.property("ADBE Audio Levels").setValue([-6, 0]); });
  heard(184, [0.4], function (s) { s.audioEnabled = false; });
  heard(185, [1], function (s, l) { l.startTime = 0.5; });
  heard(186, [0.4], function (s) { s.timeRemapEnabled = true; s.property("ADBE Time Remapping").setValueAtTime(0, 1); s.property("ADBE Time Remapping").setValueAtTime(3, 2); });
  heard(187, [0.4], function (s) { s.stretch = 50; s.startTime = 0; });
  heard(188, [0.4], function (s) { s.stretch = -100; s.startTime = 3; });
  // A comp as the sound: a wave that starts late and is turned down, another that is muted, a third beside them.
  function inner(name, make) { var k = app.project.items.addComp(name, 64, 40, 1, 3, 25); make(k); return k; }
  function wave(k, change) { var l = k.layers.add(app.project.importFile(new ImportOptions(new File(WAVE)))); if (change) change(l); return l; }
  function heardComp(n, times, make, change) {
    scene(n, times, function (c, n) {
      var l = solid(c, "listens", 64, 40), fx = probe(l, n), s = c.layers.add(inner("sounds" + n, make));
      s.moveToEnd(); if (change) change(s, l); fx.property("Layer").setValue(s.index);
    });
  }
  heardComp(189, [0, 0.4], function (k) { wave(k, function (l) { l.startTime = 0.25; }); });
  heardComp(193, [0.4], function (k) { wave(k, function (l) { var g = l.property("ADBE Audio Group"); if (g) g.property("ADBE Audio Levels").setValue([-6, -6]); }); });
  heardComp(194, [0.4], function (k) { wave(k, function (l) { l.audioEnabled = false; }); });
  heardComp(195, [0.4], function (k) { wave(k); wave(k, function (l) { l.startTime = 0.1; }); });
  heardComp(196, [0.4], function (k) { wave(k); }, function (s) { s.startTime = 0.2; s.audioEnabled = false; });
  heardComp(197, [0.4], function (k) { wave(k, function (l) { l.outPoint = 0.45; }); });
}());
// 190 on: layers whose own data moves (groups/older.rs, keys).
function moves(n, change) {
  scene(n, [0, 0.4, 1], function (c, n) {
    var l = solid(c, "moves", 64, 40), t = l.property("ADBE Transform Group"), b = solid(c, "turns", 64, 40), u = b.property("ADBE Transform Group"), i, p;
    p = t.property("ADBE Position"); p.setValueAtTime(0.2, [10, 20]); p.setValueAtTime(0.8, [110, 60]); p.setValueAtTime(1.4, [30, 90]);
    p.setInterpolationTypeAtKey(1, KeyframeInterpolationType.LINEAR); p.setInterpolationTypeAtKey(2, KeyframeInterpolationType.BEZIER, KeyframeInterpolationType.HOLD);
    p = t.property("ADBE Opacity"); p.setValueAtTime(0, 0); p.setValueAtTime(1, 100); p.setInterpolationTypeAtKey(1, KeyframeInterpolationType.HOLD);
    p = t.property("ADBE Scale"); p.setValueAtTime(0, [50, 80]); p.setValueAtTime(1.2, [100, 40]);
    u.property("ADBE Rotate Z").expression = "time * 90"; p = u.property("ADBE Position"); p.setValueAtTime(0, [0, 0]); p.setValueAtTime(1, [50, 20]); p.expression = "value + [5, 7]";
    if (l.property("ADBE Marker")) for (i = 0; i < 3; i += 1) l.property("ADBE Marker").setValueAtTime(0.3 + 0.5 * i, new MarkerValue("m" + i));
    change(l, b); probe(l, n);
  });
}
moves(190, function () {});
moves(191, function (l) { l.startTime = 0.3; });
moves(192, function (l, b) { l.stretch = 200; l.startTime = 0; b.stretch = 50; b.startTime = 0; });
// The pixel functions, once and last (in the 32-bit project).
scene(86, [0], function (c, n) { probe(solid(c, "functions", 64, 40), n); });
// 130 on: the first frame of layers that are trimmed, or start late: what there is of them a frame before it.
// (The pre-comp is red up to 0.9 s, then green.)
function trimmedComp(c, n, name) {
  var inner = comp("inner" + n, 200, 100, 2), red, l;
  solid(inner, "green", 200, 100, [0, 1, 0]); red = solid(inner, "red", 200, 100, [1, 0, 0]); red.outPoint = 0.9;
  l = c.layers.add(inner); l.inPoint = 0.4; l.outPoint = 1.5; probe(l, n, name); return l;
}
scene(130, [0.4, 1.48], function (c, n) { trimmedComp(c, n); });
scene(131, [0.4, 1.48], function (c, n) { trimmedComp(c, n, LEGACY); });
scene(132, [1], function (c, n) { trimmedComp(c, n).startTime = 1; c.layer(1).inPoint = 1; });
scene(133, [0.4], function (c, n) { var l = c.layers.addText("MMMM"); l.inPoint = 0.4; l.outPoint = 1; probe(l, n); });
scene(134, [0.4], function (c, n) {
  var l = c.layers.addShape(), g = l.property("ADBE Root Vectors Group").addProperty("ADBE Vector Group"), v = g.property("ADBE Vectors Group");
  v.addProperty("ADBE Vector Shape - Rect").property("ADBE Vector Rect Size").setValue([120, 70]);
  v.addProperty("ADBE Vector Graphic - Fill"); l.inPoint = 0.4; l.outPoint = 1; probe(l, n);
});
scene(135, [0.4], function (c, n) { var l = solid(c, "trimmed", 200, 100); l.inPoint = 0.4; l.outPoint = 1; probe(l, n, LEGACY); });
// 136 on: a path drawn into a world, at half resolution, on a layer of another size, and a parameter that chooses the second path (groups/masks.rs).
function twoPaths(l) {
  var i, m, s;
  for (i = 0; i < 2; i += 1) {
    m = l.property("ADBE Mask Parade").addProperty("ADBE Mask Atom"); s = new Shape();
    s.vertices = [[20 + 40 * i, 20], [120, 30 + 10 * i], [70, 120]]; s.inTangents = [[0, 0], [-20, -30], [0, 0]]; s.closed = true;
    m.property("ADBE Mask Shape").setValue(s);
  }
  return l;
}
scene(136, null, function (c, n) { var fx = probe(twoPaths(solid(c, "paths, half")), n); c.resolutionFactor = [2, 2]; fx.property("Path").setValue(2); });
scene(137, null, function (c, n) { var fx = probe(twoPaths(solid(c, "paths, half outside", 200, 140)), n); c.layer(1).property("ADBE Transform Group").property("ADBE Position").setValue([20, 30]); fx.property("Path").setValue(1); });
scene(138, null, function (c, n) {
  var l = solid(c, "path crossing itself"), m = l.property("ADBE Mask Parade").addProperty("ADBE Mask Atom"), s = new Shape();
  s.vertices = [[80, 10], [115, 115], [22, 50], [138, 50], [45, 115]]; s.closed = true; m.property("ADBE Mask Shape").setValue(s); probe(l, n);
});
// 150 on: how much of a shape or text a plug-in gets that reaches out of the comp.
function rect(c, w, h, x, y) {
  var l = c.layers.addShape(), v = l.property("ADBE Root Vectors Group").addProperty("ADBE Vector Group").property("ADBE Vectors Group");
  v.addProperty("ADBE Vector Shape - Rect").property("ADBE Vector Rect Size").setValue([w, h]);
  v.addProperty("ADBE Vector Graphic - Fill").property("ADBE Vector Fill Color").setValue([0.2, 0.8, 0.4, 1]);
  return moved(l, x === undefined ? 160 : x, y === undefined ? 90 : y);
}
scene(150, null, function (c, n) { probe(rect(c, 120, 70, 290, 150.5), n); });
scene(151, null, function (c, n) { probe(rect(c, 4000, 3000), n); });
scene(152, null, function (c, n) { var l = rect(c, 400, 250); l.property("ADBE Transform Group").property("ADBE Scale").setValue([3000, 3000, 100]); probe(l, n); });
scene(153, null, function (c, n) { probe(rect(c, 120, 70, 500, 90), n); });
scene(154, null, function (c, n) { var l = rect(c, 120, 70); l.threeDLayer = true; l.property("ADBE Transform Group").property("ADBE Rotate Y").setValue(30); probe(l, n); });
scene(155, null, function (c, n) {
  var l = rect(c, 120, 70), p = l.property("ADBE Transform Group").property("ADBE Position");
  p.setValueAtTime(0, [60, 90]); p.setValueAtTime(1, [260, 90]); c.motionBlur = true; l.motionBlur = true; probe(l, n);
});
scene(156, null, function (c, n) { probe(rect(c, 120, 70, 290, 150.5), n); c.resolutionFactor = [2, 2]; });
// 160 on: what is asked for of a layer that shows through a track matte.
function matted(c, l, n, m, type) { l.moveToEnd(); m.moveToBeginning(); l.moveAfter(m); l.trackMatteType = type || TrackMatteType.ALPHA; probe(l, n); }
function spot(c, w, h, x, y) { return moved(solid(c, "matte", w, h, [1, 1, 1]), x, y); }
scene(160, null, function (c, n) { matted(c, solid(c, "all"), n, spot(c, 60, 40, 60, 50)); });
scene(161, null, function (c, n) { matted(c, rect(c, 200, 120), n, spot(c, 60, 40, 100, 80)); });
scene(162, null, function (c, n) { matted(c, solid(c, "luma"), n, spot(c, 60, 40, 60, 50), TrackMatteType.LUMA); });
scene(163, null, function (c, n) { matted(c, solid(c, "inverted"), n, spot(c, 60, 40, 60, 50), TrackMatteType.ALPHA_INVERTED); });
scene(164, null, function (c, n) { var m = spot(c, 60, 40, 160, 90); m.property("ADBE Transform Group").property("ADBE Rotate Z").setValue(30); matted(c, solid(c, "turned matte"), n, m); });
scene(165, null, function (c, n) { matted(c, solid(c, "half outside"), n, spot(c, 100, 60, 300, 90)); });
scene(166, null, function (c, n) { var l = solid(c, "turned", 200, 120); l.property("ADBE Transform Group").property("ADBE Rotate Z").setValue(30); matted(c, l, n, spot(c, 60, 40, 160, 90)); });
scene(167, null, function (c, n) { matted(c, solid(c, "through a shape"), n, rect(c, 80, 50, 100, 60)); });
scene(168, null, function (c, n) { var m = spot(c, 60, 40, 100, 80); m.property("ADBE Effect Parade").addProperty("ADBE Gaussian Blur 2").property(1).setValue(10); matted(c, solid(c, "soft matte"), n, m); });
// 139: one checkout id for two areas (groups/frames.rs).
scene(139, null, function (c, n) { probe(solid(c, "an id twice"), n); });
// 200–206: layers and cameras that move, for where they are at other times (group places).
function goes(p, a, b) { p.setValueAtTime(0, a); p.setValueAtTime(1.6, b); return p; }
function turn(l) { return l.property("ADBE Transform Group"); }
scene(200, [0, 0.4, 0.8, 1.08, 1.6], function (c, n) { var l = solid(c, "goes", 60, 40); goes(turn(l).property("ADBE Position"), [30, 30], [130, 70]); goes(turn(l).property("ADBE Rotate Z"), 0, 120); goes(turn(l).property("ADBE Scale"), [100, 100], [40, 160]); probe(l, n); });
scene(201, [0, 0.4, 0.8, 1.08, 1.6], function (c, n) { var l = solid(c, "child", 60, 40), p = solid(c, "parent", 40, 40); l.threeDLayer = true; p.threeDLayer = true; goes(turn(p).property("ADBE Rotate Y"), 0, 90); goes(turn(p).property("ADBE Position"), [80, 45, 0], [40, 60, 90]); l.parent = p; goes(turn(l).property("ADBE Orientation"), [0, 0, 0], [40, 0, 80]); probe(l, n); });
scene(202, [0, 0.4, 0.8, 1.08, 1.6], function (c, n) { var l = solid(c, "seen", 60, 40), k; l.threeDLayer = true; k = c.layers.addCamera("camera", [80, 45]); goes(turn(k).property("ADBE Position"), [80, 45, -300], [0, -40, -260]); var o = k.property("ADBE Camera Options Group"); goes(turn(k).property("ADBE Point of Interest") || turn(k).property("ADBE Anchor Point"), [80, 45, 0], [120, 60, 30]); if (o) goes(o.property("ADBE Camera Zoom"), 200, 500); probe(l, n); });
scene(203, [0, 0.4, 0.8, 1.08, 1.6], function (c, n) { var l = solid(c, "seen by one of two", 60, 40), a, b; l.threeDLayer = true; b = c.layers.addCamera("second", [80, 45]); turn(b).property("ADBE Position").setValue([10, 20, -300]); a = c.layers.addCamera("first", [80, 45]); turn(a).property("ADBE Position").setValue([60, 30, -200]); a.outPoint = 0.6; probe(l, n); });
scene(204, [0, 0.4, 0.8, 1.08, 1.6], function (c, n) { var l = solid(c, "along its path", 60, 40), p = turn(l).property("ADBE Position"); p.setValueAtTime(0, [20, 20]); p.setValueAtTime(0.8, [120, 30]); p.setValueAtTime(1.6, [140, 80]); l.autoOrient = AutoOrientType.ALONG_PATH; probe(l, n); });
scene(205, [0, 0.4, 0.8, 1.08, 1.6], function (c, n) { var l = solid(c, "driven", 60, 40); turn(l).property("ADBE Position").expression = "[40 + 50 * time, 45]"; probe(l, n); });
scene(206, [0, 0.4, 0.8, 1.08, 1.6], function (c, n) { var l = solid(c, "late and slow", 60, 40), p = solid(c, "flat parent", 40, 40); goes(turn(p).property("ADBE Rotate Z"), 0, 60); l.parent = p; goes(turn(l).property("ADBE Position"), [0, 0], [40, 10]); l.startTime = 0.2; l.stretch = 150; probe(l, n); });


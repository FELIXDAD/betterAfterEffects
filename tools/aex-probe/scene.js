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

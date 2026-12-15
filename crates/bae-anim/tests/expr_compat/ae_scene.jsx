// Evaluates every case of cases.tsv in After Effects and writes ae-<engine>.tsv
// (id<TAB>result<TAB>expression error). run_ae.sh prepends DIR (where the case
// files are) and ENGINE ("javascript-1.0" or "extendscript"). The scene is the
// one tests/expr_compat.rs builds in BAE; keep them in step.
app.beginSuppressDialogs();
var log = [];
// Cases that crash After Effects (ae_crash.txt, one id per line): not evaluated.
var SKIP = {};
function readText(name) {
  var f = new File(DIR + "/" + name);
  f.encoding = "UTF-8";
  f.open("r");
  var s = f.read();
  f.close();
  return s;
}
function clean(s) {
  return String(s).replace(/\r\n|\r|\n/g, " / ").replace(/\t/g, " ");
}
function transform(layer, match) {
  return layer.property("ADBE Transform Group").property(match);
}
function linearKeys(prop) {
  for (var k = 1; k <= prop.numKeys; k++) {
    prop.setInterpolationTypeAtKey(k, KeyframeInterpolationType.LINEAR, KeyframeInterpolationType.LINEAR);
    if (prop.isSpatial) {
      prop.setSpatialAutoBezierAtKey(k, false);
      prop.setSpatialContinuousAtKey(k, false);
      prop.setSpatialTangentsAtKey(k, [0, 0, 0], [0, 0, 0]);
    }
  }
}
function effect(layer, match, value) {
  var fx = layer.property("ADBE Effect Parade").addProperty(match);
  fx.property(1).setValue(value);
  return fx;
}
try {
  if (app.project) { app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES); }
  app.newProject();
  app.project.expressionEngine = ENGINE;
  app.project.bitsPerChannel = 8;
  var other = app.project.items.addComp("Other", 640, 360, 1, 5, 24);
  var comp = app.project.items.addComp("Main", 1920, 1080, 1, 10, 30);
  comp.bgColor = [0.1, 0.2, 0.3];
  comp.markerProperty.setValueAtTime(1, new MarkerValue("c1"));

  // Layers bottom first (AE adds each new layer on top).
  // Kinetic: text animators and selectors (text.animator(…)).
  var kin = comp.layers.addText("Kinetic");
  kin.name = "Kinetic";
  var animators = kin.property("ADBE Text Properties").property("ADBE Text Animators");
  var a1 = animators.addProperty("ADBE Text Animator");
  a1.name = "A1";
  var ap = a1.property("ADBE Text Animator Properties");
  function animProp(match, v) { ap.addProperty(match); ap.property(match).setValue(v); }
  animProp("ADBE Text Anchor Point 3D", [1, 2, 0]);
  animProp("ADBE Text Position 3D", [10, 20, 0]);
  animProp("ADBE Text Scale 3D", [120, 80, 100]);
  animProp("ADBE Text Skew", 10);
  animProp("ADBE Text Skew Axis", 45);
  animProp("ADBE Text Rotation", 30);
  animProp("ADBE Text Opacity", 50);
  animProp("ADBE Text Fill Color", [0, 1, 0]);
  animProp("ADBE Text Fill Hue", 90);
  animProp("ADBE Text Stroke Width", 3);
  animProp("ADBE Text Tracking Amount", 5);
  animProp("ADBE Text Line Anchor", 50);
  animProp("ADBE Text Line Spacing", [4, 5]);
  animProp("ADBE Text Character Offset", 2);
  animProp("ADBE Text Blur", [6, 7]);
  var sels = a1.property("ADBE Text Selectors");
  var r1 = sels.addProperty("ADBE Text Selector");
  r1.name = "R1";
  r1.property("ADBE Text Percent Start").setValue(10);
  r1.property("ADBE Text Percent End").setValue(80);
  r1.property("ADBE Text Percent Offset").setValue(5);
  var adv = r1.property("ADBE Text Range Advanced");
  adv.property("ADBE Text Range Type2").setValue(3);
  adv.property("ADBE Text Selector Mode").setValue(2);
  adv.property("ADBE Text Selector Max Amount").setValue(70);
  adv.property("ADBE Text Range Shape").setValue(2);
  adv.property("ADBE Text Levels Max Ease").setValue(20);
  adv.property("ADBE Text Levels Min Ease").setValue(30);
  adv.property("ADBE Text Randomize Order").setValue(1);
  adv.property("ADBE Text Random Seed").setValue(7);
  var w1 = sels.addProperty("ADBE Text Wiggly Selector");
  w1.name = "W1";
  var wiggly = { "Max Amount": 60, "Min Amount": -40, "Wiggles/Second": 3, "Correlation": 25,
    "Temporal Phase": 15, "Spatial Phase": 35, "Lock Dimensions": 1, "Random Seed": 9 };
  for (var wi = 1; wi <= w1.numProperties; wi++) {
    var wp = w1.property(wi);
    log.push("wiggly " + wp.name + " = " + wp.matchName);
    if (wiggly.hasOwnProperty(wp.name)) wp.setValue(wiggly[wp.name]);
  }
  var e1 = sels.addProperty("ADBE Text Expressible Selector");
  e1.name = "E1";
  for (var ei = 1; ei <= e1.numProperties; ei++) {
    log.push("expression selector " + e1.property(ei).name + " = " + e1.property(ei).matchName);
  }
  var a2 = animators.addProperty("ADBE Text Animator");
  a2.name = "A2";
  a2.property("ADBE Text Animator Properties").addProperty("ADBE Text Opacity");
  a2.property("ADBE Text Animator Properties").property("ADBE Text Opacity").setValue(25);
  var light = comp.layers.addLight("Light 1", [960, 540]);
  light.lightType = LightType.SPOT;
  transform(light, "ADBE Position").setValue([1060, 440, -500]);
  transform(light, "ADBE Anchor Point").setValue([960, 540, 0]);
  var lo = light.property("ADBE Light Options Group");
  lo.property("ADBE Light Intensity").setValue(100);
  lo.property("ADBE Light Color").setValue([1, 1, 1, 1]);
  lo.property("ADBE Light Cone Angle").setValue(90);
  lo.property("ADBE Light Cone Feather 2").setValue(50);
  lo.property("ADBE Light Shadow Darkness").setValue(100);
  lo.property("ADBE Light Shadow Diffusion").setValue(0);

  var cam = comp.layers.addCamera("Cam", [960, 540]);
  transform(cam, "ADBE Position").setValue([960, 540, -1000]);
  transform(cam, "ADBE Anchor Point").setValue([960, 540, 0]);
  var co = cam.property("ADBE Camera Options Group");
  co.property("ADBE Camera Zoom").setValue(800);
  co.property("ADBE Camera Focus Distance").setValue(1000);
  co.property("ADBE Camera Aperture").setValue(20);

  var late = comp.layers.addSolid([0, 1, 0], "Late", 100, 100, 1, 10);
  late.startTime = 1;
  late.inPoint = 2;
  late.outPoint = 8;

  var anim = comp.layers.addSolid([1, 0, 0], "Anim", 200, 100, 1, 10);
  var pos = transform(anim, "ADBE Position");
  pos.setValueAtTime(0, [100, 200]);
  pos.setValueAtTime(1, [300, 400]);
  pos.setValueAtTime(2, [500, 200]);
  linearKeys(pos);
  var rot = transform(anim, "ADBE Rotate Z");
  rot.setValueAtTime(0, 0);
  rot.setValueAtTime(1, 90);
  rot.setValueAtTime(2, 45);
  linearKeys(rot);
  transform(anim, "ADBE Opacity").setValue(80);
  effect(anim, "ADBE Slider Control", 42);
  effect(anim, "ADBE Point Control", [10, 20]);
  effect(anim, "ADBE Color Control", [1, 0.5, 0.25, 1]);
  effect(anim, "ADBE Checkbox Control", 1);
  effect(anim, "ADBE Angle Control", 45);
  effect(anim, "ADBE Gaussian Blur 2", 5);
  var mask = anim.property("ADBE Mask Parade").addProperty("ADBE Mask Atom");
  mask.name = "Mask 1";
  var shape = new Shape();
  shape.vertices = [[0, 0], [100, 0], [100, 50], [0, 50]];
  shape.closed = true;
  mask.property("ADBE Mask Shape").setValue(shape);
  var markers = anim.property("ADBE Marker");
  markers.setValueAtTime(0.5, new MarkerValue("m1"));
  var m2 = new MarkerValue("m2");
  m2.duration = 0.5;
  markers.setValueAtTime(1.5, m2);

  var parent = comp.layers.addNull();
  parent.name = "Parent";
  transform(parent, "ADBE Anchor Point").setValue([0, 0]);
  transform(parent, "ADBE Position").setValue([960, 540]);
  transform(parent, "ADBE Rotate Z").setValue(30);
  transform(parent, "ADBE Scale").setValue([50, 50]);

  var child = comp.layers.addSolid([0, 0, 1], "Child", 100, 100, 1, 10);
  child.setParentWithJump(parent);
  transform(child, "ADBE Position").setValue([100, 0]);

  var txt = comp.layers.addText("Hello World");
  txt.name = "Txt";
  var tdp = txt.property("ADBE Text Properties").property("ADBE Text Document");
  var td = tdp.value;
  td.resetCharStyle();
  td.font = "ArialMT";
  td.fontSize = 50;
  td.applyFill = true;
  td.fillColor = [1, 0, 0];
  td.applyStroke = false;
  tdp.setValue(td);

  var probe = comp.layers.addText("x");
  probe.name = "Probe";
  var st = probe.property("ADBE Text Properties").property("ADBE Text Document");

  var crashes = readText("ae_crash.txt").split("\n");
  for (var c = 0; c < crashes.length; c++) if (crashes[c] !== "") SKIP[crashes[c]] = true;
  var wrapper = readText("wrapper.js");
  var lines = readText("cases.tsv").split("\n");
  // Results are appended case by case: when a case crashes AE, the ones before
  // it are kept and progress.txt names it.
  var outFile = new File(DIR + "/ae-" + (ENGINE === "extendscript" ? "extendscript" : "javascript") + ".tsv");
  outFile.encoding = "UTF-8";
  outFile.lineFeed = "Unix";
  outFile.open("w");
  outFile.write("# AE " + app.version + ", engine " + app.project.expressionEngine + "\n");
  outFile.close();
  function emit(line) {
    outFile.open("a");
    outFile.write(line + "\n");
    outFile.close();
  }
  var count = 0;
  for (var i = 0; i < lines.length; i++) {
    var line = lines[i];
    if (line === "" || line.charAt(0) === "#") continue;
    var parts = line.split("\t");
    var id = parts[0], t = parseFloat(parts[1]), expr = parts.slice(2).join("\t");
    var raw = id.charAt(0) === "!";
    var src = raw ? expr : wrapper.replace("/*EXPR*/", expr);
    var result, error = "";
    var progress = new File(DIR + "/progress.txt");
    progress.open("w");
    progress.write(id);
    progress.close();
    count++;
    if (SKIP[id]) {
      emit(id + "\tAE CRASH\t");
      continue;
    }
    try {
      st.expression = src;
      st.expressionEnabled = true;
      result = st.valueAtTime(t, false).text;
      error = st.expressionError;
    } catch (e) {
      result = "JSX: " + e.toString();
    }
    emit(id + "\t" + clean(result) + "\t" + clean(error));
  }
  st.expression = "";
  log.push("cases=" + count);
} catch (e) {
  log.push("JSXERR " + e.toString() + " line " + e.line);
}
app.endSuppressDialogs(false);
log.join("\n");

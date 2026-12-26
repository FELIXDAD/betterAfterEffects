// Cameras, lights, materials, shadows, depth of field, parents and pre-comps in 3D, each in a comp of its own (the frame
// at 0, in the middle of its keyframes). Run by `ae_pictures.rs`; the last line gives it the comps.
var all = [], inv = bae.commands.invoke;
function scene(name, make) {
  var c = app.project.items.addComp("BAE " + name, 320, 180, 1, 2, 25); make(c); all.push(c._p); return c;
}
function solid(c, color, w, h, at, more) {
  var l = c.layers.addSolid(color, "S" + c.numLayers, w, h, 1); l.threeDLayer = true; l.position.setValue(at);
  for (var k in more || {}) l.transform[k].setValue(more[k]); return l;
}
function room(c) {
  solid(c, [.8, .8, .8], 300, 170, [160, 90, 120]); solid(c, [.7, .75, .8], 300, 240, [160, 170, 0], {
  xRotation: 90
});
  solid(c, [1, .35, .2], 60, 60, [100, 90, 20], {
  yRotation: 30 }); solid(c, [.2, .5, 1], 50, 70, [210, 100, -30], { yRotation: -25, rotation: 15
});
}
function camera(c, at, poi) {
  var l = c.layers.addCamera("Cam", [160, 90]); l.position.setValue(at || [240, 30, -380]);
  if (poi) l.pointOfInterest.setValue(poi); return l;
}
function light(c, type, at, poi) {
  var l = c.layers.addLight("Light", [160, 90]); l.lightType = LightType[type];
  l.position.setValue(at || [250, 20, -200]); if (poi) l.pointOfInterest.setValue(poi); return l;
}
function set(l, name, v) {
  var type = { number: "float", boolean: "bool", string: "enum" }[typeof v];
  inv("attr.set", { path: l._p, attr: name, value: type ? { type: type, value: v } : v });
}
function key(l, name, keys) {
  inv("attr.set_animated", { path: l._p, attr: name, animated: true, time: keys[0][0] * 705600000 });
  for (var i = 0; i < keys.length; i++) {
    var at = { path: l._p, attr: name, time: keys[i][0] * 705600000, value: { type: "float", value: keys[i][1] } };
    inv("attr.set_at", at);
  }
}
function shadows(c) {
  for (var i = 1; i <= c.numLayers; i++) {
    if (c.layer(i).threeDLayer) set(c.layer(i), "material:casts_shadows", { type: "int", value: 1 });
  }
}

var plain = scene("camera two-node", function (c) { room(c); camera(c); });
scene("camera one-node", function (c) {
  room(c); var l = camera(c, [120, 60, -300]); l.autoOrient = AutoOrientType.NO_AUTO_ORIENT;
  l.transform.yRotation.setValue(9); l.transform.xRotation.setValue(-6); l.transform.rotation.setValue(12);
  l.orientation.setValue([3, 4, 5]);
});
scene("camera along path", function (c) {
  room(c); var l = camera(c); l.autoOrient = AutoOrientType.ALONG_PATH;
  l.position.setValueAtTime(-0.6, [60, 60, -420]); l.position.setValueAtTime(0.9, [230, 80, -100]);
});
scene("camera keys", function (c) {
  room(c); var l = camera(c); l.position.setValueAtTime(-0.6, [20, 60, -420]);
  l.position.setValueAtTime(0.9, [330, 0, -250]); l.pointOfInterest.setValueAtTime(-0.6, [100, 90, 0]);
  l.pointOfInterest.setValueAtTime(0.4, [200, 100, 0]); key(l, "camera:zoom", [[-0.6, 300], [0.4, 520]]);
});
scene("camera in parent", function (c) {
  room(c); var n = c.layers.addNull(); n.threeDLayer = true; n.position.setValue([160, 90, 0]);
  n.transform.yRotation.setValue(35); n.transform.xRotation.setValue(-10);
  var l = camera(c, [0, 0, -400], [0, 0, 0]); inv("layer.set_parent", { layers: [l._p], parent: n._p });
  l.position.setValue([0, 0, -400]); l.pointOfInterest.setValue([0, 0, 0]);
});
scene("camera separate", function (c) {
  room(c); var l = camera(c); l.transform.position.dimensionsSeparated = true;
  l.transform.xPosition.setValueAtTime(-0.6, 0); l.transform.xPosition.setValueAtTime(0.4, 200);
});
scene("two cameras", function (c) { room(c); camera(c, [0, 0, -300]); camera(c, [280, 150, -300]); });
scene("spot", function (c) {
  room(c); camera(c); var l = light(c, "SPOT"); l.coneAngle.setValue(50); l.coneFeather.setValue(30);
});
scene("parallel", function (c) { room(c); camera(c); light(c, "PARALLEL"); });
scene("point", function (c) { room(c); camera(c); light(c, "POINT", [150, 60, -90]); });
scene("ambient and point", function (c) {
  room(c); light(c, "AMBIENT").intensity.setValue(35); light(c, "POINT").intensity.setValue(70);
});
scene("falloff smooth", function (c) {
  room(c); var l = light(c, "POINT", [150, 60, -90]); l.falloff.setValue(2); l.radius.setValue(80);
  l.falloffDistance.setValue(150);
});
scene("falloff inverse", function (c) {
  room(c); var l = light(c, "SPOT", [220, 20, -160]); l.falloff.setValue(3); l.radius.setValue(120);
});
scene("coloured lights", function (c) {
  room(c); light(c, "POINT", [40, 40, -120]).color.setValue([1, .3, .2]);
  light(c, "PARALLEL", [300, 0, -200]).color.setValue([.2, .5, 1]); var l = light(c, "SPOT", [160, 0, -250]);
  l.color.setValue([.4, 1, .4]); l.intensity.setValue(60);
});
scene("light in parent", function (c) {
  room(c); var n = c.layers.addNull(); n.threeDLayer = true; n.position.setValue([160, 90, 0]);
  n.transform.yRotation.setValue(-40); var l = light(c, "SPOT");
  inv("layer.set_parent", { layers: [l._p], parent: n._p }); l.position.setValue([0, -40, -250]);
  l.pointOfInterest.setValue([0, 0, 0]);
});
scene("light keys", function (c) {
  room(c); var l = light(c, "SPOT"); l.position.setValueAtTime(-0.6, [20, 20, -200]);
  l.position.setValueAtTime(0.9, [330, 20, -200]); l.intensity.setValueAtTime(-0.6, 40);
  l.intensity.setValueAtTime(0.4, 140);
});
scene("negative light", function (c) {
  room(c); light(c, "AMBIENT"); light(c, "POINT", [150, 60, -90]).intensity.setValue(-60);
});
scene("material", function (c) {
  room(c); camera(c); light(c, "POINT", [200, 40, -160]); var l = c.layer(c.numLayers - 2);
  set(l, "material:ambient", 20); set(l, "material:diffuse", 80); set(l, "material:specular_intensity", 100);
  set(l, "material:specular_shininess", 40); set(l, "material:metal", 20); l = c.layer(c.numLayers);
  set(l, "material:specular_intensity", 90); set(l, "material:specular_shininess", 10);
  set(l, "material:metal", 60);
});
scene("lights not accepted", function (c) {
  room(c); light(c, "SPOT"); set(c.layer(c.numLayers - 2), "material:accepts_lights", false);
});
scene("spot shadow", function (c) {
  room(c); camera(c); var l = light(c, "SPOT", [260, 0, -260]); l.castsShadows.setValue(1);
  l.shadowDarkness.setValue(80); shadows(c);
});
scene("parallel shadow", function (c) {
  room(c); var l = light(c, "PARALLEL", [260, 0, -260]); l.castsShadows.setValue(1); shadows(c);
});
scene("point shadow", function (c) {
  room(c); var l = light(c, "POINT", [170, 60, -200]); l.castsShadows.setValue(1); l.shadowDiffusion.setValue(20);
  shadows(c);
});
scene("shadow only", function (c) {
  room(c); var l = light(c, "SPOT", [260, 0, -260]); l.castsShadows.setValue(1); shadows(c);
  set(c.layer(c.numLayers - 2), "material:casts_shadows", { type: "int", value: 2 });
  set(c.layer(c.numLayers - 1), "material:accepts_shadows", { type: "int", value: 0 });
});
scene("transmission", function (c) {
  room(c); var l = light(c, "SPOT", [260, 0, -260]); l.castsShadows.setValue(1); shadows(c);
  set(c.layer(c.numLayers - 2), "material:light_transmission", 100);
});
scene("depth of field", function (c) {
  room(c); var l = camera(c, [160, 60, -300], [160, 90, 0]); set(l, "camera:depth_of_field", true);
  set(l, "camera:focus_distance", 290); set(l, "camera:aperture", 60); set(l, "camera:blur_level", 150);
});
scene("depth of field far", function (c) {
  room(c); var l = camera(c); set(l, "camera:depth_of_field", true); set(l, "camera:focus_distance", 520);
  set(l, "camera:aperture", 90);
});
scene("child of 3D", function (c) {
  room(c); var n = c.layers.addNull(); n.threeDLayer = true; n.position.setValue([160, 90, -60]);
  n.transform.yRotation.setValue(40); n.scale.setValue([120, 80, 150]);
  var l = solid(c, [1, 1, .2], 60, 40, [0, 0, 0]); inv("layer.set_parent", { layers: [l._p], parent: n._p });
  l.position.setValue([30, 0, -40]); l.transform.xRotation.setValue(25);
  var k = solid(c, [1, .2, 1], 30, 30, [0, 0, 0]); inv("layer.set_parent", { layers: [k._p], parent: l._p });
  k.position.setValue([60, 40, -30]); k.transform.rotation.setValue(45);
});
scene("2D child of 3D", function (c) {
  room(c); var n = c.layers.addNull(); n.threeDLayer = true; n.position.setValue([160, 90, -60]);
  n.transform.yRotation.setValue(50); n.transform.rotation.setValue(20);
  var l = c.layers.addSolid([1, 1, .2], "flat", 60, 40, 1);
  inv("layer.set_parent", { layers: [l._p], parent: n._p }); l.position.setValue([40, 20]);
});
scene("turned every way", function (c) {
  var l = solid(c, [1, .5, .2], 160, 100, [170, 80, 40]); l.anchorPoint.setValue([40, 70, 25]);
  l.orientation.setValue([20, 30, 40]); l.transform.xRotation.setValue(15); l.transform.yRotation.setValue(-35);
  l.transform.rotation.setValue(25); l.scale.setValue([90, -110, 60]); camera(c);
});
var inner = scene("inside", room);
var once = scene("collapsed pre-comp", function (c) {
  var l = c.layers.add(inner); l.threeDLayer = true; l.collapseTransformation = true;
  l.transform.yRotation.setValue(25); l.position.setValue([150, 90, 60]); light(c, "SPOT"); camera(c);
});
scene("collapsed twice", function (c) {
  var l = c.layers.add(once); l.threeDLayer = true; l.collapseTransformation = true;
  l.transform.xRotation.setValue(20); solid(c, [1, 1, 1], 40, 40, [160, 60, -80]); camera(c, [60, 40, -350]);
});
scene("3D pre-comp", function (c) {
  var l = c.layers.add(inner); l.threeDLayer = true; l.transform.yRotation.setValue(35); light(c, "PARALLEL");
  camera(c);
});
scene("2D pre-comp with camera", function (c) { c.layers.add(plain).scale.setValue([80, 80]); });
scene("layers cross", function (c) {
  solid(c, [1, .3, .2], 180, 100, [160, 90, 0], { yRotation: 50 });
  solid(c, [.2, .5, 1], 180, 100, [160, 90, 0], { yRotation: -40 });
  solid(c, [.3, 1, .3], 180, 60, [160, 90, 0], { xRotation: 60 });
});
scene("2D between", function (c) {
  solid(c, [1, .3, .2], 120, 100, [120, 90, 0], { yRotation: 30 });
  var l = c.layers.addSolid([.9, .9, .2], "flat", 80, 60, 1); l.position.setValue([170, 90]);
  solid(c, [.2, .5, 1], 120, 100, [200, 90, 80], { yRotation: -30 }); camera(c);
});
scene("towards camera", function (c) {
  room(c); c.layer(2).autoOrient = AutoOrientType.CAMERA_OR_POINT_OF_INTEREST; camera(c, [320, 0, -250]);
});
scene("motion blur", function (c) {
  room(c); c.motionBlur = true; for (var i = 1; i <= 4; i++) c.layer(i).motionBlur = true; var l = camera(c);
  l.position.setValueAtTime(-0.6, [0, 60, -300]); l.position.setValueAtTime(0.4, [320, 60, -300]);
});
scene("shape and text", function (c) {
  room(c); var t = c.layers.addText("Ab"); t.threeDLayer = true; t.position.setValue([120, 110, -60]);
  t.transform.yRotation.setValue(25);
  var s = inv("shape.add", { comp: c._p, name: "Dot", kind: "ellipse", size: [70, 70],
    fill: { color: [0.1, 0.9, 0.6, 1] } });
  set({ _p: s.layer }, "three_d", true); light(c, "SPOT"); camera(c);
});
scene("transparent 3D", function (c) {
  room(c); c.layer(1).opacity.setValue(50); c.layer(2).opacity.setValue(40);
  light(c, "POINT").castsShadows.setValue(1); shadows(c); camera(c);
});
all.join("|");

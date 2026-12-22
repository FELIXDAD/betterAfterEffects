// Builds meshes.aep: AE 26's parametric mesh layers (Layer > New > 3D Shape).
// Scripts cannot create them, so the menu's items are run by their number
// (AE 26.2.1 on macOS, Chinese; `app.findMenuCommandId` with the item's name
// in AE's language). Run with tools/ae/aectl.
//
// Comp `Defaults`: the six shapes as the menu makes them. Comp `Changed`: the
// six again, every option of theirs and of their material changed, with
// keyframes and an expression.
(function () {
  var MENU = ["立方体", "球体", "平面", "环面", "锥形", "圆柱体"];
  var NAMES = ["Cube", "Sphere", "Plane", "Torus", "Cone", "Cylinder"];
  var BEVEL = { Cube: "ADBE CubeBevelOptionsSGrp", Cone: "ADBE ConeBevelBevelSGrp", Cylinder: "ADBE CylinderBevelOptionsSGrp" };
  var note = [];
  app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
  app.newProject();

  function shapes(name) {
    var comp = app.project.items.addComp(name, 400, 300, 1, 2, 25);
    comp.openInViewer();
    app.activeViewer.setActive();
    for (var i = 0; i < MENU.length; i++) {
      var n = comp.numLayers;
      app.executeCommand(app.findMenuCommandId(MENU[i]));
      if (comp.numLayers !== n + 1) throw new Error("no " + NAMES[i]);
      comp.layer(1).name = NAMES[i];
    }
    return comp;
  }

  function change(group, base) {
    for (var i = 1; i <= group.numProperties; i++) {
      // A few of the material's are hidden (its texture's, without one).
      try { set(group.property(i), i, base); } catch (e) { note.push(group.property(i).matchName + ": " + e.message); }
    }
  }
  function set(p, i, base) {
    if (p.propertyValueType === PropertyValueType.COLOR) p.setValue([0.2 + 0.1 * i / 10, 0.4, 0.6, 1]);
    else if (p.propertyValueType !== PropertyValueType.OneD) p.setValue([10 + i, 20 + i]);
    else if (/Caps?Strm$|Invert/.test(p.matchName)) p.setValue(p.value === 1 ? 0 : 1);
    else p.setValue(base + 2 * i);
  }

  shapes("Defaults");
  var comp = shapes("Changed");
  for (var i = 0; i < NAMES.length; i++) {
    var layer = comp.layer(NAMES[i]);
    layer.property("ADBE Transform Group").property("ADBE Position").setValue([50 + 60 * i, 150, 10 * i]);
    var mesh = layer.property("ADBE " + NAMES[i] + "MeshOptionsSGrp");
    change(mesh, 30 + i);
    if (BEVEL[NAMES[i]]) change(layer.property(BEVEL[NAMES[i]]), 3);
    change(layer.property("ADBE3D Para Mat Parade").property(1), 40);
    var first = mesh.property(1);
    first.setValueAtTime(0, 50);
    first.setValueAtTime(1, 80 + i);
    mesh.property(2).expression = "value + 1";
  }
  comp.layer("Cube").property("ADBE3D Para Mat Parade").property(1).property("ADBE3D Roughness").setValueAtTime(0.5, 12);
  comp.layer("Cube").property("ADBE3D Para Mat Parade").property(1).property("ADBE3D Roughness").setValueAtTime(1.5, 72);
  // Casts Shadows as AE makes it: on or off, not the same every time.
  comp.layer("Plane").property("ADBE Compositing Options Group").property("ADBE Accepts Shadows").setValue(0);

  var folder = new Folder(Folder.temp.fsName + "/bae-aep-fixtures");
  folder.create();
  app.project.save(new File(folder.fsName + "/meshes.aep"));
  app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
  app.newProject();
  return note.join("\n");
})();

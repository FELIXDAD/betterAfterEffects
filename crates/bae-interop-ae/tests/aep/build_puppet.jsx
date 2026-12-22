// Run twice with `tools/ae/aectl run crates/bae-interop-ae/tests/aep/build_puppet.jsx`
// (AE 26). Scripts cannot make a puppet mesh, so the first run makes the
// project and selects the Puppet Position Pin tool: click the layer at (20, 50),
// (100, 50) and (180, 50) of its 200 x 100 pixels, in this order. The second
// run makes the other layers from it; then gzip -9 -n
// <Folder.temp>/bae-aep-fixtures/puppet.aep into this folder.
// Test project: a layer whose color says where each pixel comes from (red x,
// green y), its middle pin moved down from 0 s to 1 s as a Position, a Bend
// and an Advanced pin (Rotation 40, Scale 150 at 1 s; Mesh Rotation
// Refinement 8), and folded over with an Overlap pin that puts the upper part
// behind.
(function () {
    var out = new Folder(Folder.temp.fsName + "/bae-aep-fixtures"), i, l, comp;
    out.create();
    for (i = 1; i <= app.project.numItems; i += 1) if (app.project.item(i).name === "Puppet") comp = app.project.item(i);
    if (!comp) {
        app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
        app.newProject();
        app.project.bitsPerChannel = 32;
        var src = app.project.items.addComp("Source", 200, 100, 1, 4, 25), e;
        for (i = 0; i < 2; i += 1) {
            l = src.layers.addSolid([0, 0, 0], i ? "y" : "x", 200, 100, 1, 4);
            e = l.property("ADBE Effect Parade").addProperty("ADBE Ramp");
            e.property(1).setValue([0, 0]);
            e.property(2).setValue([0, 0, 0, 1]);
            e.property(3).setValue(i ? [0, 100] : [200, 0]);
            e.property(4).setValue(i ? [0, 1, 0, 1] : [1, 0, 0, 1]);
            if (i) l.blendingMode = BlendingMode.ADD;
        }
        comp = app.project.items.addComp("Puppet", 400, 300, 1, 4, 25);
        comp.layers.add(src).name = "position";
        comp.openInViewer();
        comp.layer(1).selected = true;
        app.project.toolType = ToolType.Tool_Pin;
        return "click the pins, then run again";
    }
    function effect(layer) { return layer.property("ADBE Effect Parade").property("ADBE FreePin3"); }
    function pins(layer, group) { return effect(layer).property("ADBE FreePin3 ARAP Group").property("ADBE FreePin3 Mesh Group").property(1).property("ADBE FreePin3 " + group); }
    function move(layer, i, to) { pins(layer, "PosPins").property(i).property("ADBE FreePin3 PosPin Position").setValueAtTime(1, to); }
    l = comp.layer("position");
    move(l, 2, [100, 90]);
    var kinds = [["bend", 3], ["advanced", 4]], pin;
    for (i = 0; i < 2; i += 1) {
        l = comp.layer("position").duplicate();
        l.name = kinds[i][0];
        pin = pins(l, "PosPins").property(2);
        pin.property("ADBE FreePin3 PosPin Type").setValue(kinds[i][1]);
        pin.property("ADBE FreePin3 PosPin Rotation").setValueAtTime(1, 40);
        pin.property("ADBE FreePin3 PosPin Scale").setValueAtTime(1, 150);
        effect(l).property("ADBE FreePin3 Auto Rotate Pins").setValue(8);
    }
    l = comp.layer("position").duplicate();
    l.name = "overlap";
    effect(l).property("ADBE FreePin3 Auto Rotate Pins").setValue(8);
    move(l, 1, [30, 85]);
    move(l, 2, [110, 5]);
    pins(l, "HghtPins").addProperty("ADBE FreePin3 HghtPin Atom");
    pin = pins(l, "HghtPins").property(1);
    pin.property("ADBE FreePin3 HghtPin Position").setValue([170, 50]);
    pin.property("ADBE FreePin3 HghtPin InFront").setValue(-80);
    pin.property("ADBE FreePin3 HghtPin Extent").setValue(30);
    app.project.save(new File(out.fsName + "/puppet.aep"));
    return comp.numLayers + " layers";
}());

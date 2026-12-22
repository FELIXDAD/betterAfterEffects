// Run with `tools/ae/aectl run crates/bae-interop-ae/tests/aep/build_t46.jsx`
// (AE 26), then gzip -9 -n <Folder.temp>/bae-aep-fixtures/t46.aep into this
// folder. The script's value is each Essential Property of "set" as AE reads
// it back.
// Test project T46 for the .aep reader: every kind of property a comp can
// publish by script, and replaceable media.
//   "Kinds" (400x300): solids "bg" (expression controls, Gradient Ramp) and
//     "pic" (200x100), text "title", shape layer "shape" (group "Box": a
//     rectangle and a fill). It publishes 16 properties, last added first.
//   "Slot" (200x100): the comp "Red" (100x50) as layer "clip", published as
//     media.
//   "Main": "Kinds" as "set", every property given another value (Fill Color
//     keyed at 0 s and 2 s, Box Scale by an expression), and as "plain" with
//     none; "Slot" as "blue", showing the comp "Blue" (60x60) instead, and as
//     "red".
(function () {
    var out = new Folder(Folder.temp.fsName + "/bae-aep-fixtures");
    out.create();
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    var file = new File(out.fsName + "/t46.aep");
    var items = app.project.items;
    app.project.save(file);
    var T = "ADBE Transform Group", FX = "ADBE Effect Parade", ROOT = "ADBE Root Vectors Group";

    var kinds = items.addComp("Kinds", 400, 300, 1, 4, 24);
    var bg = kinds.layers.addSolid([0.2, 0.3, 0.8], "bg", 400, 300, 1);
    var pic = kinds.layers.addSolid([0.8, 0.3, 0.2], "pic", 200, 100, 1);
    var title = kinds.layers.addText("Hello");
    title.name = "title";
    var shape = kinds.layers.addShape();
    shape.name = "shape";
    shape.property(ROOT).addProperty("ADBE Vector Group").name = "Box";
    function box() { return shape.property(ROOT).property(1); }
    box().property("ADBE Vectors Group").addProperty("ADBE Vector Shape - Rect");
    box().property("ADBE Vectors Group").addProperty("ADBE Vector Graphic - Fill");
    var controls = ["Slider", "Checkbox", "Color", "Point", "Angle"];
    for (var i = 0; i < controls.length; i++) bg.property(FX).addProperty("ADBE " + controls[i] + " Control");
    bg.property(FX).addProperty("ADBE Ramp");
    function publish(comp, property, name) { property.addToMotionGraphicsTemplateAs(comp, name); }
    publish(kinds, bg.property(T).property("ADBE Opacity"), "Opacity");
    publish(kinds, pic.property(T).property("ADBE Scale"), "Scale");
    publish(kinds, pic.property(T).property("ADBE Rotate Z"), "Rotation");
    publish(kinds, pic.property(T).property("ADBE Position"), "Position");
    publish(kinds, pic.property(T).property("ADBE Anchor Point"), "Anchor");
    for (var i = 0; i < controls.length; i++) publish(kinds, bg.property(FX).property(i + 1).property(1), controls[i]);
    publish(kinds, bg.property(FX).property(6).property(1), "Ramp Start");
    publish(kinds, bg.property(FX).property(6).property(5), "Ramp Shape");
    publish(kinds, title.property("ADBE Text Properties").property("ADBE Text Document"), "Text");
    publish(kinds, box().property("ADBE Vectors Group").property(1).property("ADBE Vector Rect Size"), "Rect Size");
    publish(kinds, box().property("ADBE Vectors Group").property(2).property("ADBE Vector Fill Color"), "Fill Color");
    publish(kinds, box().property("ADBE Vector Transform Group").property("ADBE Vector Scale"), "Box Scale");
    kinds.motionGraphicsTemplateName = "All Kinds";

    var red = items.addComp("Red", 100, 50, 1, 4, 24);
    red.layers.addSolid([1, 0, 0], "red", 100, 50, 1);
    var blue = items.addComp("Blue", 60, 60, 1, 4, 24);
    blue.layers.addSolid([0, 0, 1], "blue", 60, 60, 1);
    var slot = items.addComp("Slot", 200, 100, 1, 4, 24);
    var clip = slot.layers.add(red);
    clip.name = "clip";
    clip.addToMotionGraphicsTemplateAs(slot, "Clip");

    var main = items.addComp("Main", 400, 300, 1, 4, 24);
    function instance(comp, name) {
        var l = main.layers.add(comp);
        l.name = name;
        return l;
    }
    var set = instance(kinds, "set");
    instance(kinds, "plain");
    var other = instance(slot, "blue");
    instance(slot, "red");
    function essential(layer, name) {
        var all = layer.essentialProperty;
        for (var i = 1; i <= all.numProperties; i++) if (all.property(i).name == name) return all.property(i);
        return null;
    }
    var values = {
        "Opacity": 40, "Scale": [50, 60], "Rotation": 30, "Position": [100, 50], "Anchor": [10, 20],
        "Slider": 12.5, "Checkbox": 1, "Color": [0.25, 0.5, 0.75, 1], "Point": [11, 22], "Angle": 77,
        "Ramp Start": [33, 44], "Ramp Shape": 2, "Rect Size": [55, 66]
    };
    for (var name in values) essential(set, name).setValue(values[name]);
    essential(set, "Text").setValue(new TextDocument("World"));
    essential(set, "Fill Color").setValueAtTime(0, [0, 1, 1, 1]);
    essential(set, "Fill Color").setValueAtTime(2, [1, 1, 0, 1]);
    essential(set, "Box Scale").expression = "[150, 50]";
    essential(other, "Clip").setAlternateSource(blue);
    app.project.save(file);
    var notes = [];
    for (var i = 1; i <= set.essentialProperty.numProperties; i++) {
        var p = set.essentialProperty.property(i);
        notes.push(p.name + " " + p.matchName + " " + (p.value.text === undefined ? p.value.toString() : p.value.text));
    }
    return notes.join("; ");
})();

// Run with `tools/ae/aectl run crates/bae-interop-ae/tests/aep/build_t35.jsx`
// (AE 26), then gzip -9 -n <Folder.temp>/bae-aep-fixtures/t35.aep into
// this folder.
// Test project T35 for the .aep reader: effects that draw along a mask.
// AE does not write a mask parameter that picks the effect's default mask
// (Stroke's Path: the first). Comp "Masks" (200x200), one layer per case:
//   "open": a solid with an open mask (mode None), Stroke at its default;
//   "ellipse": a solid with a closed ellipse (Add), Stroke at its default;
//   "text": a text layer with an open mask at negative coordinates (None),
//     Stroke at its default;
//   "second", "first", "none": a solid with masks "A" and "B", Stroke's
//     Path set to mask 2, mask 1 (its default) and None;
//   "bare": a solid without masks, Stroke;
//   "later": a solid, Stroke, then a mask;
//   "wave", "wave one": Audio Waveform (its Path defaults to mask 2) on a
//     solid with masks "A" and "B", and with "A" only;
//   "smear": Smear (Source Mask defaults to mask 2, Boundary Mask to 1) on
//     masks "A" and "B", Elasticity 2;
//   "scribble", "vegas", "radio": Scribble, Vegas, Radio Waves on a solid
//     with mask "A".
// Stroke is white, Brush Size 5. The return value lists each layer's mask
// parameters as AE reads them (mask index, 0: None).
(function () {
    var out = new Folder(Folder.temp.fsName + "/bae-aep-fixtures");
    out.create();
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    var proj = app.project;
    var comp = proj.items.addComp("Masks", 200, 200, 1, 2, 24);
    function shape(points, closed) {
        var s = new Shape();
        s.vertices = points;
        s.closed = closed;
        return s;
    }
    function addMask(layer, name, points, closed, mode) {
        var m = layer.property("ADBE Mask Parade").addProperty("ADBE Mask Atom");
        m.name = name;
        m.property("ADBE Mask Shape").setValue(shape(points, closed));
        m.maskMode = mode;
        return m;
    }
    function solid(name) {
        return comp.layers.addSolid([0, 0, 0], name, 200, 200, 1);
    }
    function effect(layer, mn) {
        return layer.property("ADBE Effect Parade").addProperty(mn);
    }
    function stroke(layer) {
        var fx = effect(layer, "ADBE Stroke");
        fx.property("ADBE Stroke-0002").setValue([1, 1, 1]);
        fx.property("ADBE Stroke-0003").setValue(5);
        return fx;
    }
    function two(layer) {
        addMask(layer, "A", [[20, 20], [80, 20], [80, 80], [20, 80]], true, MaskMode.ADD);
        addMask(layer, "B", [[120, 120], [180, 120], [180, 180], [120, 180]], true, MaskMode.ADD);
    }
    var line = [[20, 100], [100, 40], [180, 100]];

    addMask(solid("open"), "Line", line, false, MaskMode.NONE);
    stroke(comp.layer("open"));

    var ellipse = solid("ellipse");
    var e = ellipse.property("ADBE Mask Parade").addProperty("ADBE Mask Atom");
    e.name = "Ellipse";
    var k = 0.5523 * 60;
    var round = new Shape();
    round.vertices = [[100, 40], [160, 100], [100, 160], [40, 100]];
    round.inTangents = [[-k, 0], [0, -k], [k, 0], [0, k]];
    round.outTangents = [[k, 0], [0, k], [-k, 0], [0, -k]];
    round.closed = true;
    e.property("ADBE Mask Shape").setValue(round);
    stroke(ellipse);

    var text = comp.layers.addText("PATH");
    text.name = "text";
    addMask(text, "Line", [[-60, 20], [0, -30], [60, 20]], false, MaskMode.NONE);
    stroke(text);

    var paths = {second: 2, first: 1, none: 0};
    for (var name in paths) {
        var l = solid(name);
        two(l);
        stroke(l).property("ADBE Stroke-0001").setValue(paths[name]);
    }

    stroke(solid("bare"));

    var later = solid("later");
    stroke(later);
    addMask(later, "A", line, false, MaskMode.NONE);

    two(solid("wave"));
    effect(comp.layer("wave"), "ADBE AudWave");
    addMask(solid("wave one"), "A", line, false, MaskMode.NONE);
    effect(comp.layer("wave one"), "ADBE AudWave");

    two(solid("smear"));
    // Not its first item: AE writes Elasticity even there, BAE's .aep takes
    // it for the default and leaves it out.
    effect(comp.layer("smear"), "ADBE SCHMEAR").property("ADBE SCHMEAR-0007").setValue(2);

    var single = {scribble: "ADBE Scribble Fill", vegas: "APC Vegas", radio: "APC Radio Waves"};
    for (var name in single) {
        var l = solid(name);
        addMask(l, "A", [[20, 20], [80, 20], [80, 80], [20, 80]], true, MaskMode.ADD);
        effect(l, single[name]);
    }

    var notes = [];
    for (var i = 1; i <= comp.numLayers; i++) {
        var layer = comp.layer(i);
        var fx = layer.property("ADBE Effect Parade").property(1);
        var values = [];
        for (var j = 1; j <= fx.numProperties; j++) {
            var p = fx.property(j);
            if (p.propertyValueType == PropertyValueType.MASK_INDEX) {
                values.push(p.matchName + "=" + p.value);
            }
        }
        notes.push(layer.name + ": " + values.join(", "));
    }
    proj.save(new File(out.fsName + "/t35.aep"));
    return notes.join("; ");
})();

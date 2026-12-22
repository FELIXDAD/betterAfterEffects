// Run with `tools/ae/aectl run crates/bae-interop-ae/tests/aep/build_t36.jsx`
// (AE 26), then gzip -9 -n <Folder.temp>/bae-aep-fixtures/t36.aep into
// this folder.
// Test project T36 for the .aep reader: effect parameters left at their
// default, which AE does not write. Comp "Defaults" (800x500):
//   "controls": a solid (600x400) with masks "A" and "B" (None) and one of
//     each expression control, Displacement Map, Set Matte with its layer
//     set to None, Set Channels, Audio Waveform; nothing else is set.
//   "reader": a solid whose transform reads the controls by expressions
//     (each parameter by its match name).
// The return value lists the parameters as AE reads them (a layer or mask
// by its index, 0: None) and the values of the reader's transform.
(function () {
    var out = new Folder(Folder.temp.fsName + "/bae-aep-fixtures");
    out.create();
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    var proj = app.project;
    var comp = proj.items.addComp("Defaults", 800, 500, 1, 1, 24);
    var controls = comp.layers.addSolid([0.5, 0.5, 0.5], "controls", 600, 400, 1);
    var masks = ["A", "B"];
    for (var i = 0; i < 2; i++) {
        var m = controls.property("ADBE Mask Parade").addProperty("ADBE Mask Atom");
        m.name = masks[i];
        var s = new Shape();
        s.vertices = [[20 + 300 * i, 20], [120 + 300 * i, 20], [120 + 300 * i, 120]];
        s.closed = true;
        m.property("ADBE Mask Shape").setValue(s);
        m.maskMode = MaskMode.NONE;
    }
    var effects = [
        ["ADBE Slider Control", "slider"], ["ADBE Point Control", "point"], ["ADBE Point3D Control", "point3d"],
        ["ADBE Angle Control", "angle"], ["ADBE Checkbox Control", "checkbox"], ["ADBE Color Control", "color"],
        ["ADBE Layer Control", "layer"], ["ADBE Displacement Map", "displace"], ["ADBE Set Matte3", "matte"],
        ["ADBE Set Channels", "channels"], ["ADBE AudWave", "wave"]
    ];
    function parade() {
        return controls.property("ADBE Effect Parade");
    }
    for (i = 0; i < effects.length; i++) {
        parade().addProperty(effects[i][0]).name = effects[i][1];
    }
    parade().property("matte").property("ADBE Set Matte3-0001").setValue(0);

    var reader = comp.layers.addSolid([1, 0, 0], "reader", 100, 100, 1);
    var t = reader.property("ADBE Transform Group");
    function read(name, param) {
        return 'thisComp.layer("controls").effect("' + name + '")("' + param + '-0001")';
    }
    t.property("ADBE Position").expression = read("point", "ADBE Point Control");
    t.property("ADBE Anchor Point").expression = "p = " + read("point3d", "ADBE Point3D Control") + "; [p[0] / 10, p[1] / 10]";
    t.property("ADBE Rotate Z").expression = read("angle", "ADBE Angle Control") + " + 10";
    t.property("ADBE Opacity").expression = read("slider", "ADBE Slider Control") + " + 20 * " + read("checkbox", "ADBE Checkbox Control") + " + 30";
    t.property("ADBE Scale").expression = "c = " + read("color", "ADBE Color Control") + "; [50 + 50 * c[0], 50 + 50 * c[1]]";

    function text(v) {
        return v instanceof Array ? v.join(" ") : String(v);
    }
    var notes = [];
    for (i = 1; i <= parade().numProperties; i++) {
        var fx = parade().property(i);
        for (var j = 1; j <= fx.numProperties; j++) {
            var p = fx.property(j);
            if (p.propertyType === PropertyType.PROPERTY && p.propertyValueType !== PropertyValueType.NO_VALUE && p.matchName.indexOf("-0") > 0) {
                notes.push(p.matchName + " = " + text(p.value));
            }
        }
    }
    var read_back = ["ADBE Position", "ADBE Anchor Point", "ADBE Rotate Z", "ADBE Opacity", "ADBE Scale"];
    for (i = 0; i < read_back.length; i++) {
        var q = t.property(read_back[i]);
        notes.push(q.matchName + " = " + text(q.value) + (q.expressionError ? " " + q.expressionError : ""));
    }
    proj.save(new File(out.fsName + "/t36.aep"));
    return notes.join("; ");
})();

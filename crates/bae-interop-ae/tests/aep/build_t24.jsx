// Run with `tools/ae/aectl run crates/bae-interop-ae/tests/aep/build_t24.jsx`
// (AE 26), then gzip -9 -n t24.aep into this folder.
// Test project T24 for writing AE's own effects: 33 built-in effects drawn
// from every category of the Effect menu, each on a solid of its own, with
// two to five parameters set away from their defaults (integer, fixed and
// float sliders, angles, checkboxes, popups, colors, points, a 3D point, a
// layer, parameters inside groups). Some are keyed or have an expression;
// one layer's expressions refer to effects by the names AE shows (in AE's
// own language) and by a name the user gave. A layer has two instances of
// the same effect.
(function () {
    var out = new Folder(Folder.temp.fsName + "/bae-aep-fixtures");
    out.create();
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    var comp = app.project.items.addComp("Effects", 640, 360, 1, 4, 30);
    var matte = comp.layers.addSolid([1, 1, 1], "matte", 640, 360, 1, 4);
    // [effect, [[parameter, value]...]]; "LAYER" is the matte layer.
    var effects = [
        ["ADBE Box Blur2", [["ADBE Box Blur2-0001", 46.99], ["ADBE Box Blur2-0002", 2], ["ADBE Box Blur2-0003", 2]]],
        ["ADBE Motion Blur", [["ADBE Motion Blur-0001", 33], ["ADBE Motion Blur-0002", 7.4]]],
        ["CC Radial Fast Blur", [["CC Radial Fast Blur-0001", [123, 77]], ["CC Radial Fast Blur-0002", 37.0], ["CC Radial Fast Blur-0003", 2]]],
        ["ADBE Minimax", [["ADBE Minimax-0001", 1], ["ADBE Minimax-0002", 47], ["ADBE Minimax-0005", 1]]],
        ["ADBE Shift Channels", [["ADBE Shift Channels-0001", 2]]],
        ["ADBE Tint", [["ADBE Tint-0001", [0.2, 0.5, 0.8, 1]], ["ADBE Tint-0003", 37.0]]],
        ["ADBE Brightness & Contrast 2", [["ADBE Brightness & Contrast 2-0001", -39.0], ["ADBE Brightness & Contrast 2-0003", 1]]],
        ["ADBE Change To Color", [["ADBE Change To Color-0001", [0.2, 0.5, 0.8, 1]], ["ADBE Change To Color-0003", 2], ["ADBE Change To Color-0005", 0.37]]],
        ["ADBE Color Balance (HLS)", [["ADBE Color Balance (HLS)-0001", 33], ["ADBE Color Balance (HLS)-0002", -26.0]]],
        ["ADBE Turbulent Displace", [["ADBE Turbulent Displace-0001", 2], ["ADBE Turbulent Displace-0002", 37.0], ["ADBE Turbulent Displace-0004", [123, 77]], ["ADBE Turbulent Displace-0010", 7]]],
        ["ADBE Bulge", [["ADBE Bulge-0001", 92.5], ["ADBE Bulge-0003", [123, 77]], ["ADBE Bulge-0006", 2]]],
        ["ADBE Mirror", [["ADBE Mirror-0001", [123, 77]], ["ADBE Mirror-0002", 33]]],
        ["ADBE Displacement Map", [["ADBE Displacement Map-0001", "LAYER"], ["ADBE Displacement Map-0002", 2], ["ADBE Displacement Map-0003", -26.0]]],
        ["ADBE Point3D Control", [["ADBE Point3D Control-0001", [50, 60, 70]]]],
        ["ADBE 4ColorGradient", [["ADBE 4ColorGradient-0001", [123, 77]], ["ADBE 4ColorGradient-0002", [0.2, 0.5, 0.8, 1]], ["ADBE 4ColorGradient-0009", 191.3]]],
        ["ADBE Ramp", [["ADBE Ramp-0001", [123, 77]], ["ADBE Ramp-0002", [0.2, 0.5, 0.8, 1]], ["ADBE Ramp-0005", 2]]],
        ["ADBE Circle", [["ADBE Circle-0001", [123, 77]], ["ADBE Circle-0002", 222.0], ["ADBE Circle-0003", 2]]],
        ["ADBE Linear Color Key2", [["ADBE Linear Color Key2-0002", 2], ["ADBE Linear Color Key2-0003", [0.2, 0.5, 0.8, 1]], ["ADBE Linear Color Key2-0005", 37.0]]],
        ["ADBE Simple Choker", [["ADBE Simple Choker-0001", 2], ["ADBE Simple Choker-0002", -2.6]]],
        ["ADBE Fractal Noise", [["ADBE Fractal Noise-0001", 2], ["ADBE Fractal Noise-0003", 1], ["ADBE Fractal Noise-0004", 148.0], ["ADBE Fractal Noise-0008", 45], ["ADBE Fractal Noise-0009", 0], ["ADBE Fractal Noise-0011", 150], ["ADBE Fractal Noise-0026", 3]]],
        ["ADBE Noise2", [["ADBE Noise2-0001", 37.0], ["ADBE Noise2-0002", 0]]],
        ["ADBE Drop Shadow", [["ADBE Drop Shadow-0001", [0.2, 0.5, 0.8, 1]], ["ADBE Drop Shadow-0002", 94.35], ["ADBE Drop Shadow-0003", 33]]],
        ["ADBE Bevel Alpha", [["ADBE Bevel Alpha-0001", 3.7], ["ADBE Bevel Alpha-0002", 33], ["ADBE Bevel Alpha-0003", [0.2, 0.5, 0.8, 1]]]],
        ["ADBE Radial Shadow", [["ADBE Radial Shadow-0001", [0.2, 0.5, 0.8, 1]], ["ADBE Radial Shadow-0002", 0.37], ["ADBE Radial Shadow-0003", [123, 77]]]],
        ["ADBE Glo2", [["ADBE Glo2-0001", 1], ["ADBE Glo2-0002", 94.35], ["ADBE Glo2-0010", 33]]],
        ["ADBE Mosaic", [["ADBE Mosaic-0001", 75], ["ADBE Mosaic-0003", 1]]],
        ["ADBE Posterize", [["ADBE Posterize-0001", 13.1]]],
        ["ADBE Echo", [["ADBE Echo-0001", -1.3], ["ADBE Echo-0002", 4], ["ADBE Echo-0005", 2]]],
        ["ADBE Linear Wipe", [["ADBE Linear Wipe-0001", 37.0], ["ADBE Linear Wipe-0002", 33]]],
        ["ADBE Radial Wipe", [["ADBE Radial Wipe-0001", 37.0], ["ADBE Radial Wipe-0002", 33], ["ADBE Radial Wipe-0003", [123, 77]]]],
        ["ADBE Timecode", [["ADBE Timecode-0002", 2], ["ADBE Timecode-0003", 370.63], ["ADBE Timecode-0008", 1]]],
        ["ADBE GROW BOUNDS", [["ADBE GROW BOUNDS-0001", 37.0]]],
        ["ADBE Aud BT", [["ADBE Aud BT-0001", -26.0]]]
    ];
    // A parameter by its matchName, inside parameter groups too.
    function param(group, mn) {
        for (var i = 1; i <= group.numProperties; i++) {
            var p = group.property(i);
            if (p.matchName === mn) return p;
            if (p.propertyType !== PropertyType.PROPERTY) {
                var q = param(p, mn);
                if (q) return q;
            }
        }
        return null;
    }
    var fx = {};
    for (var i = 0; i < effects.length; i++) {
        var layer = comp.layers.addSolid([0.4, 0.5, 0.6], "fx " + (i + 1), 640, 360, 1, 4);
        var effect = layer.property("ADBE Effect Parade").addProperty(effects[i][0]);
        fx[effects[i][0]] = effect;
        var values = effects[i][1];
        for (var j = 0; j < values.length; j++) {
            var v = values[j][1] === "LAYER" ? matte.index : values[j][1];
            param(effect, values[j][0]).setValue(v);
        }
    }
    // Keys and expressions.
    var evolution = param(fx["ADBE Fractal Noise"], "ADBE Fractal Noise-0023");
    evolution.setValueAtTime(0, 0);
    evolution.setValueAtTime(2, 270);
    var radius = param(fx["ADBE Glo2"], "ADBE Glo2-0003");
    radius.setValueAtTime(1, 20);
    radius.setValueAtTime(3, 60);
    param(fx["ADBE Turbulent Displace"], "ADBE Turbulent Displace-0002").expression = "37 + time * 10";
    // A renamed instance, and a second instance of an effect on one layer.
    fx["ADBE Drop Shadow"].name = "Shadow A";
    var twice = fx["ADBE Mosaic"].propertyGroup(1).addProperty("ADBE Mosaic");
    param(twice, "ADBE Mosaic-0002").setValue(12);
    // Expressions naming effects as AE shows them (the UI's language) and
    // by the name the user gave.
    var user = comp.layers.addSolid([0.2, 0.2, 0.2], "uses names", 640, 360, 1, 4);
    var noise = fx["ADBE Fractal Noise"];
    var tr = user.property("ADBE Transform Group");
    tr.property("ADBE Opacity").expression =
        'thisComp.layer("' + noise.propertyGroup(2).name + '").effect("' + noise.name + '")("' +
        param(noise, "ADBE Fractal Noise-0004").name + '") / 2';
    tr.property("ADBE Rotate Z").expression =
        'thisComp.layer("' + fx["ADBE Drop Shadow"].propertyGroup(2).name + '").effect("Shadow A")(3)';
    app.project.save(new File(out.fsName + "/t24.aep"));
    return out.fsName;
})();

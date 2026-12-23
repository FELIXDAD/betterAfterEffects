// Gunzip t27.aep into <Folder.temp>/bae-aep-fixtures, run with
// `tools/ae/aectl run crates/bae-interop-ae/tests/aep/build_essential_styles.jsx`
// (AE 26), then gzip -9 -n <that folder>/essential_styles.aep into this folder.
// The script's value is each property's kind and what "set" gives it.
// Test project for the .aep reader: "Styles" of t27 publishes a property of
// every kind a layer style has (a gradient cannot be), last added first; in
// "Main" it is the layer "set", every property given another value (Shadow
// Distance keyed at 0 s and 1 s), and "plain" with none.
(function () {
    var dir = Folder.temp.fsName + "/bae-aep-fixtures/", log = [], i;
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.open(new File(dir + "t27.aep"));
    var styles = null;
    for (i = 1; i <= app.project.numItems; i++) if (app.project.item(i).name === "Styles") styles = app.project.item(i);
    function publish(layer, group, property, name) {
        var g = styles.layer(layer).property("ADBE Layer Styles");
        for (var k = 0; k < group.length; k++) g = g.property(group[k]);
        g.property(property).addToMotionGraphicsTemplateAs(styles, name);
    }
    var SHADOW = ["dropShadow/enabled"], GRADIENT = ["gradientFill/enabled"], OPTIONS = "ADBE Blend Options Group";
    publish("drop shadow", SHADOW, "dropShadow/mode2", "Shadow Mode");
    publish("drop shadow", SHADOW, "dropShadow/color", "Shadow Color");
    publish("drop shadow", SHADOW, "dropShadow/opacity", "Shadow Opacity");
    publish("drop shadow", SHADOW, "dropShadow/distance", "Shadow Distance");
    publish("drop shadow", SHADOW, "dropShadow/localLightingAngle", "Shadow Angle");
    publish("drop shadow", SHADOW, "dropShadow/layerConceals", "Knocks Out");
    publish("gradients", GRADIENT, "gradientFill/offset", "Gradient Offset");
    publish("gradients", GRADIENT, "gradientFill/scale", "Gradient Scale");
    publish("blending", [OPTIONS], "ADBE Global Angle2", "Global Angle");
    publish("blending", [OPTIONS, "ADBE Adv Blend Group"], "ADBE Layer Fill Opacity2", "Fill Opacity");
    publish("blending", [OPTIONS, "ADBE Adv Blend Group"], "ADBE R Channel Blend", "Red");
    styles.motionGraphicsTemplateName = "Style Controls";
    var main = app.project.items.addComp("Main", 320, 180, 1, 2, 30);
    main.layers.add(styles).name = "plain";
    var set = main.layers.add(styles);
    set.name = "set";
    var values = {
        "Shadow Mode": 7, "Shadow Color": [0.9, 0.1, 0.3, 1], "Shadow Opacity": 33, "Shadow Angle": 12,
        "Knocks Out": 1, "Gradient Offset": [25, 40], "Gradient Scale": 120, "Global Angle": 77,
        "Fill Opacity": 55, "Red": 1
    };
    var all = set.essentialProperty;
    for (i = 1; i <= all.numProperties; i++) {
        var p = all.property(i);
        if (p.name === "Shadow Distance") {
            p.setValueAtTime(0, 3);
            p.setValueAtTime(1, 30);
        } else {
            p.setValue(values[p.name]);
        }
        log.push(p.name + " " + p.matchName + " " + p.propertyValueType + " " + String(p.value));
    }
    app.project.save(new File(dir + "essential_styles.aep"));
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    return log.join("\n");
})();

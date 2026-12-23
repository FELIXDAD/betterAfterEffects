// Run in an empty AE project. Each PNG uses the composition's native sampling.
(function () {
    if (app.project.numItems || app.project.file) throw Error("Start with a new, empty project.");
    var out = new Folder(Folder.temp.fullName + "/bae-shadow-coverage-" + new Date().getTime());
    if (!out.create()) throw Error("Could not create " + out.fsName);
    var base = app.project.items.addComp("TextOff", 641, 359, 1, 2, 30);
    var parent = base.layers.addShape();
    parent.name = "Parent";
    parent.transform.anchorPoint.setValue([-108.25, -55.5]);
    parent.transform.position.setValue([50.25, 127.75]);
    parent.transform.opacity.setValue(35);
    var layer = base.layers.addText("HM");
    layer.parent = parent;
    layer.transform.position.setValue([-101.5, -3.5]);
    parent.transform.scale.setValueAtTime(0, [0, 0]);
    parent.transform.scale.setValueAtTime(17 / 30, [200, 200]);
    var text = layer.text.sourceText;
    var doc = text.value;
    doc.font = "Arial-BoldMT";
    doc.fontSize = 114;
    doc.horizontalScale = 0.7822;
    doc.tracking = 75;
    doc.fillColor = [1, 1, 1];
    text.setValue(doc);
    var shadow = layer.effect.addProperty("ADBE Drop Shadow");
    shadow.property("ADBE Drop Shadow-0001").setValue([0, 0, 0, 1]);
    shadow.property("ADBE Drop Shadow-0002").setValue(255);
    shadow.property("ADBE Drop Shadow-0003").setValue(135);
    shadow.property("ADBE Drop Shadow-0004").setValue(21);
    shadow.property("ADBE Drop Shadow-0005").setValue(0);
    var states = ["Off", "On", "Only", "BlackOff", "BlackOn", "WhiteOff", "WhiteOn"];
    for (var i = 0; i < states.length; i++) {
        var comp = i === 0 ? base : base.duplicate();
        var state = states[i];
        comp.name = "Text" + state;
        var effect = comp.layer(1).effect(1);
        effect.enabled = state === "Only" || /On$/.test(state);
        effect.property("ADBE Drop Shadow-0006").setValue(state === "Only" ? 1 : 0);
        if (/^(Black|White)/.test(state)) {
            var value = /^Black/.test(state) ? 0 : 1;
            comp.layers.addSolid([value, value, value], "Backing", comp.width, comp.height, 1).moveToEnd();
        }
        comp.time = 45 / comp.frameRate;
        for (var step = 1; step <= 4; step++) {
            comp.resolutionFactor = [step, step];
            comp.saveFrameToPng(comp.time, new File(out.fullName + "/" + comp.name + "-" + step + ".png"));
        }
        comp.resolutionFactor = [1, 1];
    }
    app.project.save(new File(out.fullName + "/shadow-coverage.aep"));
    return out.fsName;
})();

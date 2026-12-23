// File > Scripts > Run Script File in an empty AE project. The AEP and native
// alpha PNGs are written to a new directory beneath the system temp folder.
(function () {
    if (app.project.numItems || app.project.file) throw Error("Start with a new, empty project.");
    var out = new Folder(Folder.temp.fullName + "/bae-text-extent-" + new Date().getTime());
    if (!out.create()) throw Error("Could not create " + out.fsName);
    var base = app.project.items.addComp("Clean", 641, 359, 1, 2, 30);
    var parent = base.layers.addShape();
    parent.name = "Animated parent";
    var t = parent.property("ADBE Transform Group");
    t.property("ADBE Anchor Point").setValue([-108.25, -55.5]);
    t.property("ADBE Position").setValue([50.25, 127.75]);
    t.property("ADBE Scale").setValueAtTime(0, [100, 100]);
    t.property("ADBE Scale").setValueAtTime(16/30, [200, 200]);
    var layer = base.layers.addText("HM");
    layer.parent = parent;
    layer.property("ADBE Transform Group").property("ADBE Position").setValue([-101.5, -3.5]);
    var text = layer.property("ADBE Text Properties").property("ADBE Text Document");
    var doc = text.value;
    doc.font = "Arial-BoldMT";
    doc.fontSize = 114;
    doc.fillColor = [1, 1, 1];
    doc.horizontalScale = 0.7822;
    doc.tracking = 75;
    text.setValue(doc);
    var fx = layer.property("ADBE Effect Parade");
    var shadow = fx.addProperty("ADBE Drop Shadow");
    shadow.property("ADBE Drop Shadow-0002").setValue(255);
    shadow.property("ADBE Drop Shadow-0004").setValue(7);
    var transform = fx.addProperty("ADBE Geometry2");
    var opacity = transform.property("ADBE Geometry2-0008");
    opacity.setValueAtTime(0, 0);
    opacity.setValueAtTime(11/30, 100);
    var names = ["Clean", "Shadow", "Transform", "Both", "Pivot", "DefaultPivot"];
    var steps = [1, 2, 3, 4];
    for (var i = 0; i < names.length; i++) {
        var comp = i === 0 ? base : base.duplicate();
        comp.name = names[i];
        var effects = comp.layer(1).property("ADBE Effect Parade");
        effects.property(1).enabled = i === 1 || i >= 3;
        effects.property(2).enabled = i >= 2;
        if (i >= 4) {
            // Authored Transform points and rotation distinguish composition
            // coordinates from layer coordinates on the magnified parent.
            var geom = effects.property(2);
            if (i === 4) {
                geom.property("ADBE Geometry2-0001").setValue([130.5, 131.25]);
                geom.property("ADBE Geometry2-0002").setValue([150.5, 139.25]);
            }
            geom.property("ADBE Geometry2-0003").setValue(112);
            geom.property("ADBE Geometry2-0007").setValue(6);
        }
        comp.time = 45 / comp.frameRate;
        var viewer = comp.openInViewer();
        viewer.views[viewer.activeViewIndex].options.zoom = 1;
        for (var j = 0; j < steps.length; j++) {
            var n = steps[j];
            comp.resolutionFactor = [n, n];
            comp.saveFrameToPng(comp.time, new File(out.fullName + "/" + comp.name + "-" + n + ".png"));
        }
        comp.resolutionFactor = [1, 1];
    }
    app.project.save(new File(out.fullName + "/text-extent.aep"));
    return out.fsName;
})();

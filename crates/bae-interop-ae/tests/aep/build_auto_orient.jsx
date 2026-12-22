// Run with `tools/ae/aectl run crates/bae-interop-ae/tests/aep/build_auto_orient.jsx`
// (AE 26), then gzip -9 -n <Folder.temp>/bae-aep-fixtures/auto_orient.aep into
// this folder.
// Test project: Auto-Orient towards the camera (a 3D solid under a turned 3D
// null and one without a parent, seen by a camera), and along a path that an
// expression draws.
(function () {
    var out = new Folder(Folder.temp.fsName + "/bae-aep-fixtures"), comp, l, p, m;
    out.create();
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    comp = app.project.items.addComp("Auto-Orient", 800, 600, 1, 4, 25);
    function solid(name) {
        var s = comp.layers.addSolid([1, 0.5, 0], name, 200, 100, 1, 4);
        s.name = name;
        return s;
    }
    l = solid("facing");
    l.threeDLayer = true;
    l.position.setValue([500, 400, 200]);
    l.property("ADBE Transform Group").property("ADBE Rotate Z").setValue(20);
    l.autoOrient = AutoOrientType.CAMERA_OR_POINT_OF_INTEREST;
    p = comp.layers.addNull(4);
    p.name = "turned";
    p.threeDLayer = true;
    p.position.setValue([300, 200, 50]);
    p.orientation.setValue([10, 0, 50]);
    p.scale.setValue([150, 150, 150]);
    l = solid("child");
    l.threeDLayer = true;
    l.autoOrient = AutoOrientType.CAMERA_OR_POINT_OF_INTEREST;
    l.setParentWithJump(p);
    l.position.setValue([50, 40, 20]);
    l = solid("written");
    l.position.expression = "[400 + 200 * Math.cos(time * 2), 300 + 100 * Math.sin(time * 2)]";
    l.autoOrient = AutoOrientType.ALONG_PATH;
    m = comp.layers.addCamera("camera", [400, 300]);
    m.position.setValue([700, 100, -800]);
    // Where their corners are at 0.4 s.
    var text = comp.layers.addText("x"), doc = text.property("ADBE Text Properties").property("ADBE Text Document"), lines = [], names = ["facing", "child", "written"], i;
    for (i = 0; i < names.length; i += 1) {
        doc.expression = 'l = thisComp.layer("' + names[i] + '"); l.toWorld([0, 0, 0]).join(",") + " ; " + l.toWorld([200, 0, 0]).join(",") + " ; " + l.toWorld([0, 100, 0]).join(",")';
        lines.push(names[i] + ": " + doc.valueAtTime(0.4, false).text);
    }
    text.remove();
    app.project.save(new File(out.fsName + "/auto_orient.aep"));
    return lines.join("\n") + "\n" + out.fsName;
}());

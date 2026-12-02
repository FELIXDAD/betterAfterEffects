// Run with `tools/ae/aectl run crates/bae-interop-ae/tests/aep/build_t12.jsx`
// (AE 26). It saves the project as .aep and exports it with
// bridges/ae/bae-export.jsx, the ground truth for tests/aep.rs.
// Test project T12 for the .aep reader: text on a path (the path is one of
// the layer's masks) with every path option.
(function () {
    // Output goes to the system temp folder; gzip -9 tN.aep and
    // tN.bae-interchange.json from there into this folder.
    var here = new File($.fileName).parent;
    var out = new Folder(Folder.temp.fsName + "/bae-aep-fixtures");
    out.create();
    var dir = out.fsName + "/";
    var repo = here.parent.parent.parent.parent;
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    var proj = app.project;
    var comp = proj.items.addComp("Path text", 1280, 720, 1, 4, 30);
    var shape = function (verts) {
        var s = new Shape();
        s.vertices = verts;
        s.closed = false;
        return s;
    };
    var make = function (name) {
        var l = comp.layers.addText("Text on a path");
        l.name = name;
        var masks = l.property("ADBE Mask Parade");
        var m1 = masks.addProperty("ADBE Mask Atom");
        m1.property("ADBE Mask Shape").setValue(shape([[-300, 0], [300, 0]]));
        var m2 = masks.addProperty("ADBE Mask Atom");
        m2.name = "Arc";
        m2.property("ADBE Mask Shape").setValue(shape([[-300, 100], [0, -100], [300, 100]]));
        return l;
    };
    var a = make("on arc");
    var po = a.property("ADBE Text Properties").property("ADBE Text Path Options");
    po.property("ADBE Text Path").setValue(2);
    po.property("ADBE Text Reverse Path").setValue(1);
    po.property("ADBE Text Perpendicular To Path").setValue(0);
    po.property("ADBE Text Force Align Path").setValue(1);
    po.property("ADBE Text First Margin").setValue(25);
    po.property("ADBE Text Last Margin").setValueAtTime(0, -10);
    po.property("ADBE Text Last Margin").setValueAtTime(2, 40);
    var b = make("on line");
    b.property("ADBE Text Properties").property("ADBE Text Path Options").property("ADBE Text Path").setValue(1);
    make("no path");
    // Masks removed and the path on a later one: is it the mask's id or its
    // position? (Mask ids stay; positions move.)
    var c = make("after removal");
    var cm = c.property("ADBE Mask Parade");
    var m3 = cm.addProperty("ADBE Mask Atom");
    m3.name = "Third";
    m3.property("ADBE Mask Shape").setValue(shape([[-200, 50], [200, -50]]));
    cm.property(1).remove();
    c.property("ADBE Text Properties").property("ADBE Text Path Options").property("ADBE Text Path").setValue(2);
    proj.save(new File(dir + "t12.aep"));
    BAE_EXPORT_OPTIONS = {outputPath: dir + "t12.bae-interchange.json", pretty: true};
    $.evalFile(repo.fsName + "/bridges/ae/bae-export.jsx");
    return dir + " done";
})();

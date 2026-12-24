// Liquify's Distortion Mesh: liquify.aep, a layer a frame on a checkerboard. What no script can set (the mesh, which is
// pushed with the pointer) is put in by build_liquify.py; After Effects then saves it again (tools/ae/aep_resave).
var names = ["still", "pushed", "half", "keyed"];
var c = app.project.items.addComp("Liquify", 160, 120, 1, names.length / 25, 25);
for (var i = names.length - 1; i >= 0; i--) {
    var l = c.layers.addSolid([0.2, 0.3, 0.6], names[i], 150, 110, 1), fx = l.property("ADBE Effect Parade");
    l.inPoint = i / 25; l.outPoint = (i + 1) / 25;
    var b = fx.addProperty("ADBE Checkerboard");
    var e = fx.addProperty("ADBE LIQUIFY");
    if (names[i] === "half") e.property("ADBE LIQUIFY-0016").setValue(50);
    if (names[i] === "keyed") { e.property("ADBE LIQUIFY-0014").addKey(0); e.property("ADBE LIQUIFY-0014").addKey(4 / 25); }
}
app.project.save(new File(Folder.temp.fsName + "/liquify_source.aep"));

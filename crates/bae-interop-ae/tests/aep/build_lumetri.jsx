// Lumetri Color: lumetri.aep, a layer for each kind of data. What no script can set (curves, wheels, the key) is put
// in by build_lumetri.py; After Effects then saves it again (tools/ae/aep_resave).
var names = ["neutral", "red and master curve", "hue curves", "luma and sat curves", "wheels", "split toning", "key", "correction", "other corrections", "input LUT", "look", "own LUT", "own look", "space", "keyed exposure"];
var c = app.project.items.addComp("Lumetri", 160, 90, 1, names.length / 25, 25);
for (var i = names.length - 1; i >= 0; i--) {
    var l = c.layers.addSolid([0.8, 0.45, 0.2], names[i], 160, 90, 1);
    l.inPoint = i / 25; l.outPoint = (i + 1) / 25;
    var e = l.property("ADBE Effect Parade").addProperty("ADBE Lumetri");
    if (names[i] === "key" || names[i] === "correction" || names[i] === "other corrections") e.property("ADBE Lumetri-0070").setValue([0.8, 0.45, 0.2, 1]);
    if (names[i] === "input LUT") e.property("ADBE Lumetri-0005").setValue(5);
    if (names[i] === "look") { e.property("ADBE Lumetri-0025").setValue(9); e.property("ADBE Lumetri-0026").setValue(60); }
    if (names[i] === "space") e.property("ADBE Lumetri-0130").setValue(4);
    if (names[i] === "keyed exposure") { e.property("ADBE Lumetri-0011").setValueAtTime(0, 0); e.property("ADBE Lumetri-0011").setValueAtTime(0.4, 2); }
}
app.project.save(new File(Folder.temp.fsName + "/lumetri_source.aep"));

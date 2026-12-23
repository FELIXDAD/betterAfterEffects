// Builds t39.aep (AE 26.2.1, macOS): a text layer's Anchor Point Grouping and
// Grouping Alignment. Run through tools/ae (`aectl run`). Comp "main",
// 600x300, 2 s, 25 fps, layers from the top:
//   "expr": All; the alignment an expression [value[0], time * 50]; Per-character 3D.
//   "keys": Word; the alignment from [0, -50] at 0 s to [100, 50] at 1 s.
//   "line": Line, [25, -75]. "plain": neither set (AE leaves them out).
// Each turns its characters by an animator. Returns the alignment of each at
// 0 s and 0.6 s.
(function () {
    var out = new Folder(Folder.temp.fsName + "/bae-t39");
    if (!out.exists) out.create();
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    var comp = app.project.items.addComp("main", 600, 300, 1, 2, 25);
    var notes = [];
    function text(name, grouping, alignment) {
        var layer = comp.layers.addText("HI HHH");
        layer.name = name;
        layer.property("ADBE Transform Group").property("ADBE Position").setValue([200, 150]);
        var group = layer.property("ADBE Text Properties");
        var animator = group.property("ADBE Text Animators").addProperty("ADBE Text Animator");
        animator.property("ADBE Text Animator Properties").addProperty("ADBE Text Rotation").setValue(30);
        var options = group.property("ADBE Text More Options");
        if (grouping) options.property("ADBE Text Anchor Point Option").setValue(grouping);
        if (alignment) options.property("ADBE Text Anchor Point Align").setValue(alignment);
        return options.property("ADBE Text Anchor Point Align");
    }
    var all = [text("plain"), text("line", 3, [25, -75]), text("keys", 2), text("expr", 4, [10, 0])];
    all[2].setValueAtTime(0, [0, -50]);
    all[2].setValueAtTime(1, [100, 50]);
    all[3].expression = "[value[0], time * 50]";
    comp.layer("expr").threeDPerChar = true;
    for (var i = 0; i < all.length; i++) {
        notes.push(String(all[i].valueAtTime(0, false)) + " > " + String(all[i].valueAtTime(0.6, false)));
    }
    app.project.save(new File(out.fsName + "/t39.aep"));
    return out.fsName + " " + notes.join("; ");
})();

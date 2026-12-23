// Run with `tools/ae/aectl run crates/bae-interop-ae/tests/aep/build_eyes.jsx`
// (AE 26), then gzip -9 -n <Folder.temp>/bae-aep-fixtures/eyes.aep into this
// folder. The script's value is the number of eyes turned off.
// Test project: a shape layer with one of every shape item, a text layer with
// two animators and three selectors: in the first comp the eye of every
// second one is off, in the second comp those of the others.
(function () {
    var out = new Folder(Folder.temp.fsName + "/bae-aep-fixtures"), count = 0, i, half;
    out.create();
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    var items = ["Shape - Rect", "Shape - Ellipse", "Shape - Star", "Shape - Group", "Graphic - Fill", "Graphic - Stroke", "Graphic - G-Fill", "Graphic - G-Stroke", "Filter - Merge", "Filter - Offset", "Filter - PB", "Filter - Repeater", "Filter - RC", "Filter - Trim", "Filter - Twist", "Filter - Roughen", "Filter - Wiggler", "Filter - Zigzag"];
    function off(group, first) {
        for (var k = 1; k <= group.numProperties; k += 1) {
            if (k % 2 === first) {
                group.property(k).enabled = false;
                count += 1;
            }
        }
    }
    for (half = 0; half < 2; half += 1) {
        var comp = app.project.items.addComp("Eyes " + (half + 1), 200, 100, 1, 1, 24);
        var shape = comp.layers.addShape(), root = "ADBE Root Vectors Group";
        shape.property(root).addProperty("ADBE Vector Group");
        for (i = 0; i < items.length; i += 1) shape.property(root).property(1).property("ADBE Vectors Group").addProperty("ADBE Vector " + items[i]);
        shape.property(root).addProperty("ADBE Vector Group");
        off(shape.property(root).property(1).property("ADBE Vectors Group"), half);
        off(shape.property(root), half);
        var text = comp.layers.addText("Hello"), animators = function () { return text.property("ADBE Text Properties").property("ADBE Text Animators"); };
        animators().addProperty("ADBE Text Animator").property("ADBE Text Animator Properties").addProperty("ADBE Text Opacity").setValue(50);
        animators().property(1).property("ADBE Text Selectors").addProperty("ADBE Text Selector");
        animators().property(1).property("ADBE Text Selectors").addProperty("ADBE Text Wiggly Selector");
        animators().property(1).property("ADBE Text Selectors").addProperty("ADBE Text Expressible Selector");
        animators().addProperty("ADBE Text Animator");
        off(animators().property(1).property("ADBE Text Selectors"), half);
        off(animators(), half);
    }
    app.project.save(new File(out.fsName + "/eyes.aep"));
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    return count;
})();

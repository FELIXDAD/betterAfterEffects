// Cartoon as After Effects draws it, read as numbers with sampleImage in a project of
// 32 bits per channel: cartoon.txt, for tests/cartoon.rs.
//
//   tools/ae/ae_script --seconds 100 crates/bae-effects/tests/ae/cartoon.jsx
//
// prints the lines of cartoon.txt: the settings, where the 60 pixels begin, whether they
// go down, and their red, green and alpha.
(function () {
    var W = 96, H = 64;
    var project = app.project;
    project.bitsPerChannel = 32;
    project.linearizeWorkingSpace = false;
    var picture = project.items.addComp("picture", W, H, 1, 1, 25);
    function block(x, y, w, h, color) {
        var transform = picture.layers.addSolid(color, "block", w, h, 1).property("ADBE Transform Group");
        transform.property("ADBE Anchor Point").setValue([0, 0]);
        transform.property("ADBE Position").setValue([x, y]);
    }
    // Four colours, some fine steps between two that are alike, and nothing at the right.
    var colors = [[0.7, 0.3, 0.1], [0.1, 0.5, 0.9], [0.8, 0.8, 0.15], [0.15, 0.1, 0.9]];
    for (var i = 0; i < 3; i++) {
        for (var j = 0; j < 4; j++) block(i * 24, j * 16, 24, 16, colors[(i + j) % 4]);
    }
    for (i = 0; i < 24; i++) block(24 + i, 24, 1, 12, [0.4 + i * 0.004, 0.4 - i * 0.002, 0.5]);
    block(72, 8, 12, 48, [0.75, 0.75, 0.2]);
    var out = project.items.addComp("out", W, H, 1, 1, 25);
    // What the numbers of the settings are: 1 Render, 2 and 3 Detail Radius and Threshold,
    // 5 and 6 Shading Steps and Smoothness, 9 to 12 Threshold, Width, Softness and Opacity
    // of the edge, 15 to 17 its Enhancement, Black Level and Contrast.
    var settings = [
        {}, {1: 1}, {1: 2}, {1: 2, 9: 3, 10: 1}, {1: 2, 10: 4, 11: 85}, {1: 2, 12: 40, 16: 0.5, 17: 0.3},
        {1: 2, 16: -0.4, 17: 0.1, 11: 90}, {2: 3, 3: 40}, {2: 20, 3: 25}, {1: 1, 2: 12, 3: 60, 5: 5, 6: 50},
        {1: 1, 5: 4, 6: 62}, {1: 1, 5: 20, 6: 30}, {15: 25}, {15: -20}, {1: 1, 15: 50, 6: 90}, {1: 2, 15: 12, 10: 0.7}
    ];
    for (var s = 0; s < settings.length; s++) {
        var drawn = project.items.addComp("drawn" + s, W, H, 1, 1, 25);
        var effect = drawn.layers.add(picture).property("ADBE Effect Parade").addProperty("ADBE Cartoonify");
        var words = [];
        for (var id in settings[s]) {
            effect.property(Number(id)).setValue(settings[s][id]);
            words.push(id + "=" + settings[s][id]);
        }
        var layer = out.layers.add(drawn);
        layer.name = "drawn" + s;
        var lines = [[4, 20, 0], [30, 30, 0], [34, 2, 1], [70, 2, 1]];
        for (var n = 0; n < lines.length; n++) {
            var line = lines[n], text = out.layers.addText("x");
            var source = text.property("ADBE Text Properties").property("ADBE Text Document");
            source.expression = "var l = thisComp.layer('drawn" + s + "'), r = [];" +
                "for (var i = 0; i < 60; i++) {" +
                "var c = l.sampleImage([" + line[0] + (line[2] ? "" : " + i") + "," + line[1] + (line[2] ? " + i" : "") + "], [0.5, 0.5], true, 0);" +
                "r.push(c[0].toPrecision(6) + ',' + c[1].toPrecision(6) + ',' + c[3].toPrecision(5)); } r.join(' ')";
            say((words.join(" ") || "default") + " @" + line.join(" ") + " | " + source.value.text);
            text.remove();
        }
        layer.remove();
    }
})();

// Every blending mode over pairs of colours in projects of 16 and 32 bits per
// channel, read as numbers with sampleImage: blend_depths.txt (see depths.rs).
//
//   cargo run -p bae-render --example ae_compare -- prepare     # the pairs
//   tools/ae/ae_script --seconds 100 crates/bae-render/tests/ae/blend_depths.jsx
//
// then copy the file it names over blend_depths.txt.
(function () {
    var dir = "/private/tmp/bae-04-ae/assets/", out = new File("/private/tmp/bae-04-ae/blend_depths.txt");
    var modes = ["darken", "multiply", "color_burn", "classic_color_burn", "linear_burn", "darker_color", "add", "lighten", "screen", "color_dodge", "classic_color_dodge", "linear_dodge", "lighter_color", "overlay", "soft_light", "hard_light", "linear_light", "vivid_light", "pin_light", "hard_mix", "difference", "classic_difference", "exclusion", "subtract", "divide", "hue", "saturation", "color", "luminosity", "stencil_alpha", "stencil_luma", "silhouette_alpha", "silhouette_luma", "alpha_add", "luminescent_premul", "normal"];
    var together = ["darker_color", "lighter_color", "hue", "saturation", "color", "luminosity", "stencil_luma", "silhouette_luma"];
    var counts = { a: 70, b: 81, c: 72 };
    app.project.linearBlending = false;
    try { app.project.linearizeWorkingSpace = false; } catch (e) {}
    out.encoding = "UTF-8";
    out.lineFeed = "Unix";
    out.open("w");
    out.writeln("# After Effects " + app.version + ": set, bits per channel, mode, colours (a grey: one number; without alpha: 1).");
    function footage(name) {
        var item = app.project.importFile(new ImportOptions(new File(dir + name + ".exr")));
        item.mainSource.alphaMode = AlphaMode.PREMULTIPLIED;
        item.mainSource.premulColor = [0, 0, 0];
        return item;
    }
    function read(set, bits, name, item) {
        var comp = app.project.items.addComp("read", item.width, item.height, 1, 1, 30), text, all, i, k, v;
        comp.layers.add(item).name = "image";
        text = comp.layers.addText("x");
        text.sourceText.expression = 'var l = thisComp.layer("image"), o = []; for (var i = 0; i < ' + counts[set] + '; i++) o.push(l.sampleImage([(i % 9) * 4 + 2, Math.floor(i / 9) * 4 + 2], [.5, .5], true, 0).join(" ")); o.join(",")';
        all = text.sourceText.value.text.split(",");
        for (i = 0; i < all.length; i++) {
            v = all[i].split(" ");
            for (k = 0; k < 4; k++) v[k] = String(Number(Number(v[k]).toPrecision(6)));
            if (v[3] === "1") v.pop();
            if (set === "b" && v.length === 3) v = [v[0]];
            all[i] = v.join(" ");
        }
        out.writeln([set, bits, name, all.join(",")].join("\t"));
        comp.remove();
    }
    for (var set in counts) {
        var src = footage(set + "_src"), dst = footage(set + "_dst");
        for (var bits = 16; bits <= 32; bits += 16) {
            app.project.bitsPerChannel = bits;
            read(set, bits, "src", src);
            read(set, bits, "dst", dst);
            var of = set === "c" ? together : modes;
            for (var m = 0; m < of.length; m++) {
                var comp = app.project.items.addComp(of[m], src.width, src.height, 1, 1, 30);
                comp.layers.add(dst);
                comp.layers.add(src).blendingMode = BlendingMode[of[m] === "silhouette_alpha" ? "SILHOUETE_ALPHA" : of[m].toUpperCase()];
                read(set, bits, of[m], comp);
                comp.remove();
            }
        }
    }
    out.close();
    say(out.fsName);
})();

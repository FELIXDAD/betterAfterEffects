// Run with `tools/ai/aictl run crates/bae-interop-ae/tests/aep/build_art_layers_ai.jsx`
// (Illustrator 30) after writing any small picture to /private/tmp/bae-aep-fixtures/pic.png.
// Writes art_layers.ai there; the copy the tests read is in
// crates/bae-interop-ai/tests/data/illustrator, its project is made by build_art_layers.jsx.
// A file with a layer of every kind After Effects can take for itself: with a gradient, a
// picture, a group that is seen through, one that blends, a clip, layers in a layer, two of
// one name, empty, hidden, not printed and locked ones, and one that goes off the page.
(function () {
    var out = "/private/tmp/bae-aep-fixtures";
    function rgb(r, g, b) { var c = new RGBColor(); c.red = r; c.green = g; c.blue = b; return c; }
    function plain(p, c) { p.filled = true; p.fillColor = c; p.stroked = false; return p; }
    // From the page's upper left corner.
    function box(at, x, y, w, h, c) { return plain(at.pathItems.rectangle(-y, x, w, h), c); }
    function oval(at, x, y, w, h, c) { return plain(at.pathItems.ellipse(-y, x, w, h), c); }
    var preset = new DocumentPreset();
    preset.width = 400; preset.height = 300;
    preset.colorMode = DocumentColorSpace.RGB; preset.units = RulerUnits.Pixels;
    var doc = app.documents.addDocument("Print", preset);
    doc.artboards[0].artboardRect = [0, 0, 400, -300];
    // Each on top of the ones before.
    function layer(name) { var l = doc.layers.add(); l.name = name; return l; }
    var l = doc.layers[0];
    l.name = "背景";
    box(l, 0, 0, 400, 300, rgb(230, 230, 240));
    l = layer("Outside");
    box(l, 340, 220, 120, 40, rgb(200, 60, 60));
    box(l, 380, 320, 40, 40, rgb(60, 60, 200));
    l = layer("Picture");
    var p = l.placedItems.add();
    p.file = new File(out + "/pic.png"); p.width = 60; p.height = 40; p.position = [20, -240]; p.embed();
    l = layer("Same"); box(l, 20, 20, 50, 30, rgb(255, 160, 0));
    l = layer("Same"); box(l, 90, 20, 50, 30, rgb(0, 160, 255));
    l = layer("Hidden");
    plain(l.pathItems.star(200, -150, 60, 25, 5), rgb(0, 0, 0)); l.visible = false;
    l = layer("Group");
    var g = l.groupItems.add();
    box(g, 30, 90, 80, 60, rgb(40, 180, 90)); oval(g, 70, 110, 80, 60, rgb(180, 40, 90)); g.opacity = 60;
    l = layer("Blend");
    box(l, 100, 60, 120, 120, rgb(255, 220, 0)); l.opacity = 50; l.blendingMode = BlendModes.MULTIPLY;
    l = layer("Clip");
    g = l.groupItems.add();
    box(g, 230, 60, 150, 100, rgb(120, 80, 200));
    p = g.pathItems.ellipse(-70, 250, 90, 90); p.filled = false; p.stroked = false; p.clipping = true; g.clipped = true;
    l = layer("Sub");
    box(l, 240, 180, 30, 30, rgb(10, 10, 10));
    var s = l.layers.add(); s.name = "SubA"; box(s, 280, 180, 30, 30, rgb(255, 0, 0));
    s = l.layers.add(); s.name = "SubB"; box(s, 300, 190, 30, 30, rgb(0, 0, 255)); s.visible = false;
    l = layer("Empty");
    l = layer("No print"); box(l, 150, 200, 40, 20, rgb(90, 60, 30)); l.printable = false;
    l = layer("Locked"); box(l, 150, 230, 40, 20, rgb(0, 90, 90)); l.locked = true;
    l = layer("Stroke/线");
    p = l.pathItems.add(); p.setEntirePath([[160.5, -20.25], [260.25, -45.5], [380.75, -15.25]]);
    p.filled = false; p.stroked = true; p.strokeWidth = 7; p.strokeColor = rgb(20, 20, 120);
    p.strokeJoin = StrokeJoin.MITERENDJOIN; p.strokeMiterLimit = 4;
    l = layer("Gradient");
    var fade = doc.gradients.add(); fade.type = GradientType.LINEAR;
    fade.gradientStops[0].color = rgb(255, 0, 0); fade.gradientStops[1].color = rgb(0, 0, 255);
    var paint = new GradientColor(); paint.gradient = fade;
    p = oval(l, 250, 230, 60, 40, rgb(0, 0, 0)); p.fillColor = paint;
    l = layer("Title");
    var t = l.textFrames.add(); t.contents = "Layer"; t.position = [30, -190];
    t.textRange.characterAttributes.textFont = app.textFonts.getByName("Helvetica");
    t.textRange.characterAttributes.size = 28; t.textRange.characterAttributes.fillColor = rgb(30, 30, 30);
    t.createOutline();
    // The PDF that is in an .ai alone: Illustrator's own data would name the computer's owner.
    var o = new PDFSaveOptions();
    o.compatibility = PDFCompatibility.ACROBAT7; o.acrobatLayers = true;
    o.preserveEditability = false; o.generateThumbnails = false;
    var file = new File(out + "/art_layers.pdf");
    doc.saveAs(file, o);
    doc.close(SaveOptions.DONOTSAVECHANGES);
    new File(out + "/art_layers.ai").remove();
    file.rename("art_layers.ai");
    return file.fsName;
})();

// Run with `tools/ae/ae_script crates/bae-interop-ae/tests/aep/build_art_layers.jsx` (AE 26)
// after build_art_layers_ai.jsx; then gzip -9 -n /private/tmp/bae-aep-fixtures/art_layers.aep
// into this folder.
// An Illustrator file with layers, imported as a composition, again with each layer at its
// own size, and whole.
var out = "/private/tmp/bae-aep-fixtures";
var ai = new File(out + "/art_layers.ai");
var kinds = [[ImportAsType.COMP, "page"], [ImportAsType.COMP_CROPPED_LAYERS, "own size"], [ImportAsType.FOOTAGE, "whole"]];
for (var k = 0; k < kinds.length; k++) {
    var options = new ImportOptions(ai);
    options.importAs = kinds[k][0];
    var item = app.project.importFile(options);
    item.name = kinds[k][1];
    if (!(item instanceof CompItem)) continue;
    for (var i = 1; i <= item.numLayers; i++) {
        var l = item.layer(i);
        say(item.name + " | " + l.name + " | " + l.source.width + "x" + l.source.height + " | " +
            l.transform.anchorPoint.value.join(",") + " | " + l.transform.position.value.join(",") + (l.enabled ? "" : " | off"));
    }
}
app.project.save(new File(out + "/art_layers.aep"));

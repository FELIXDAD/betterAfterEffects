// AE's Optical kerning of pairs of characters, in 1/1000 em: how much nearer the second is than
// with Kerning None. Run with `tools/ae/ae_script crates/bae-text/tests/ae/optical.jsx`; what
// it prints is `optical.json`, one row for each first character.
var FONT = "ArialMT", LETTERS = "0123456789,.%AEHLMOTVaeinorstv";
var comp = app.project.items.addComp("optical", 4000, 2000, 1, 1, 25);
var layer = comp.layers.addText("AB"), source = layer.property("Source Text"), text = source.value;
text.resetCharStyle();
text.font = FONT;
text.fontSize = 1000;
text.tracking = 0;
function end(pair, kern) {
    text.autoKernType = kern;
    text.text = pair;
    source.setValue(text);
    var box = layer.sourceRectAtTime(0, false);
    return box.left + box.width;
}
for (var i = 0; i < LETTERS.length; i++) {
    var row = [];
    for (var j = 0; j < LETTERS.length; j++) {
        var pair = LETTERS.charAt(i) + LETTERS.charAt(j);
        row.push(Math.round(end(pair, AutoKernType.OPTICAL_KERN) - end(pair, AutoKernType.NO_AUTO_KERN)));
    }
    say("\"" + LETTERS.charAt(i) + "\": [" + row.join(", ") + "]");
}

// A sound with beats, for effects that read one (sound.py writes it beside the output folder).
function setup(comp, layer, effect) {
    var io = new ImportOptions(new File(new File(S.out).parent.fsName + "/beats.wav"));
    comp.layers.add(app.project.importFile(io)).moveToEnd();
}

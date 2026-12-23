// sequence_range.aep: an image sequence as a whole, a part of it, and both at
// another frame rate. Needs s_0001.png to s_0008.png in the folder FROM.
(function () {
    var FROM = "/private/tmp/bae-sequence-range/";
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    function sequence(first, last, rate) {
        var options = new ImportOptions(new File(FROM + "s_0003.png"));
        options.sequence = true;
        if (first) {
            options.rangeStart = first;
            options.rangeEnd = last;
        }
        var item = app.project.importFile(options);
        if (rate) item.mainSource.conformFrameRate = rate;
        return item;
    }
    var comp = app.project.items.addComp("Sequences", 64, 36, 1, 1, 30);
    comp.layers.add(sequence());
    comp.layers.add(sequence(3, 6));
    comp.layers.add(sequence(5, 8, 12));
    comp.layers.add(sequence(0, 0, 15));
    app.project.save(new File(FROM + "sequence_range.aep"));
    return "saved";
})();

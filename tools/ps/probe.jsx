// Run from COM with the named test document active. No preference changes.
function probe(work, run) {
    if (app.documents.length !== 1 || app.activeDocument.name !== "BAE-check" ||
        app.preferences.rulerUnits !== Units.PIXELS || app.version !== "27.3.1") {
        throw Error("Unexpected session");
    }
    var s = stringIDToTypeID;
    function property(key, kind) {
        var r = new ActionReference();
        r.putProperty(s("property"),s(key));
        r.putEnumerated(s(kind || "application"),s("ordinal"),s("targetEnum"));
        return executeActionGet(r);
    }
    function asJSON(d) {
        var a = new ActionDescriptor();
        a.putObject(s("object"),s("object"),d);
        return executeAction(s("convertJSONdescriptor"),a,DialogModes.NO).getString(s("json"));
    }
    function log(key, lines) {
        var file = new File(work + "/" + key);
        file.encoding = "UTF-8";
        if (!file.open("w")) throw Error("Log write failed");
        file.write(lines.join("\n"));
        file.close();
    }
    function doc(width, height, depth, clear) {
        return app.documents.add(UnitValue(width,"px"),UnitValue(height,"px"),72,"BAE-check",
            NewDocumentMode.RGB,clear ? DocumentFill.TRANSPARENT : DocumentFill.WHITE,1,
            depth === 16 ? BitsPerChannelType.SIXTEEN : BitsPerChannelType.EIGHT);
    }
    function psd(d, tag, layers) {
        var file = new File(work + "/" + tag + ".psd");
        if (file.exists) throw Error("Duplicate data: " + tag);
        var opt = new PhotoshopSaveOptions();
        opt.layers = !!layers;
        opt.embedColorProfile = false;
        d.saveAs(file,opt,true,Extension.LOWERCASE);
    }
    function fill(d, xy, rgb) {
        var color = new SolidColor();
        color.rgb.hexValue = rgb;
        var x=xy[0], y=xy[1], X=xy[2], Y=xy[3];
        d.selection.select([[x,y],[X,y],[X,Y],[x,Y]]);
        d.selection.fill(color);
        d.selection.deselect();
    }
    function close(d) {
        d.close(SaveOptions.DONOTSAVECHANGES);
    }
    return run(work, s, property, asJSON, log, doc, psd, fill, close);
}

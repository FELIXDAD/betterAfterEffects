// Execute through Photoshop COM DoJavaScript, inside a function with outputFile set.
// The result is PRIVATE. It may include recent files, custom panels and workspaces.
// Do not publish it. Use inventory.py and inspect its output before adding it.
function snapshot(outputFile) {
    var s = stringIDToTypeID;
    function readProperty(key) {
        var r = new ActionReference();
        r.putProperty(s("property"), s(key));
        r.putEnumerated(s("application"), s("ordinal"), s("targetEnum"));
        var convert = new ActionDescriptor();
        convert.putObject(s("object"), s("object"), executeActionGet(r));
        return executeAction(s("convertJSONdescriptor"), convert, DialogModes.NO).getString(s("json"));
    }
    if (app.documents.length && (app.documents.length !== 1 || app.activeDocument.name !== "BAE-check")) {
        throw Error("Unexpected document");
    }
    if (app.version !== "27.3.1" || app.locale !== "zh_CN") throw Error("Unexpected build or locale");
    var file = new File(outputFile);
    if (file.exists) throw Error("Capture already exists");
    var parts = [readProperty("menuBarInfo"), readProperty("tools"), readProperty("panelList")];
    file.encoding = "UTF-8";
    if (!file.open("w")) throw Error("Cannot write capture");
    try {
        file.write("[" + parts.join(",") + "]");
    } finally {
        file.close();
    }
}

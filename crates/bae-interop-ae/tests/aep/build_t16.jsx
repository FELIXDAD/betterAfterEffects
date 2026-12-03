// Run with `tools/ae/aectl run crates/bae-interop-ae/tests/aep/build_t16.jsx`
// (AE 26). It saves the project as .aep (no export).
// Test project T16 for the .aep reader: gradient midpoints. Scripts can
// neither read nor set gradient colors, so the script draws a stroke
// gradient from a PDF (as build_t10.jsx does), saves the project as .aepx,
// writes known stops into its gradient XML and saves that as .aep:
// colors black / white at 0.5 / black with midpoints 25 % and 75 %, opacity
// 100 % to 50 % with its midpoint at 30 %.
(function () {
    // Output goes to the system temp folder; gzip -9 -n t16.aep from there
    // into this folder.
    var out = new Folder(Folder.temp.fsName + "/bae-aep-fixtures");
    out.create();
    var dir = out.fsName + "/";
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    var proj = app.project;
    var pdf = new File(dir + "stroke.pdf");
    pdf.encoding = "BINARY";
    pdf.open("w");
    var objs = [
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 200] /Resources << /Pattern << /P1 8 0 R >> >> /Contents 4 0 R >>",
        null,
        "<< /FunctionType 2 /Domain [0 1] /C0 [0 0 0] /C1 [0 1 1] /N 1 >>",
        "<< /FunctionType 3 /Domain [0 1] /Functions [5 0 R] /Bounds [] /Encode [0 1] >>",
        "<< /ShadingType 2 /ColorSpace /DeviceRGB /Coords [20 0 380 0] /Function 6 0 R /Extend [true true] >>",
        "<< /Type /Pattern /PatternType 2 /Shading 7 0 R >>"
    ];
    var content = "/Pattern CS /P1 SCN 40 w 20 100 m 380 100 l S\n";
    objs[3] = "<< /Length " + content.length + " >>\nstream\n" + content + "endstream";
    var body = "%PDF-1.4\n";
    var offsets = [];
    for (var i = 0; i < objs.length; i++) {
        offsets.push(body.length);
        body += (i + 1) + " 0 obj\n" + objs[i] + "\nendobj\n";
    }
    var xref = body.length;
    body += "xref\n0 " + (objs.length + 1) + "\n0000000000 65535 f \n";
    for (var j = 0; j < offsets.length; j++) {
        var o = String(offsets[j]);
        while (o.length < 10) o = "0" + o;
        body += o + " 00000 n \n";
    }
    body += "trailer\n<< /Size " + (objs.length + 1) + " /Root 1 0 R >>\nstartxref\n" + xref + "\n%%EOF\n";
    pdf.write(body);
    pdf.close();
    var footage = proj.importFile(new ImportOptions(pdf));
    var comp = proj.items.addComp("Midpoints", 400, 200, 1, 2, 30);
    var src = comp.layers.add(footage);
    comp.openInViewer();
    src.selected = true;
    app.executeCommand(app.findMenuCommandId("Create Shapes from Vector Layer"));
    src.remove();
    comp.layer(1).name = "stroke";
    var aepx = new File(dir + "t16.aepx");
    proj.save(aepx);

    // AE's gradient XML: [position, midpoint, r, g, b, 1] per color stop,
    // [position, midpoint, alpha] per opacity stop; a stop's midpoint is
    // the one of the gap after it.
    var arr = function (v) {
        var s = "<array>\n<array.type><float/></array.type>\n";
        for (var k = 0; k < v.length; k++) s += "<float>" + v[k] + "</float>\n";
        return s + "</array>";
    };
    var stops = function (key, items) {
        var s = "<prop.pair>\n<key>Stops List</key>\n<prop.list>\n";
        for (var k = 0; k < items.length; k++) {
            s += "<prop.pair>\n<key>Stop-" + k + "</key>\n<prop.list>\n<prop.pair>\n<key>" + key +
                "</key>\n" + arr(items[k]) + "\n</prop.pair>\n</prop.list>\n</prop.pair>\n";
        }
        s += "</prop.list>\n</prop.pair>\n";
        return s + "<prop.pair>\n<key>Stops Size</key>\n<int type='unsigned' size='32'>" + items.length +
            "</int>\n</prop.pair>\n";
    };
    var colors = [[0, 0.25, 0, 0, 0, 1], [0.5, 0.75, 1, 1, 1, 1], [1, 0.5, 0, 0, 0, 1]];
    var alphas = [[0, 0.3, 1], [1, 0.5, 0.5]];
    var xml = "<?xml version='1.0'?>\n<prop.map version='4'>\n<prop.list>\n<prop.pair>\n" +
        "<key>Gradient Color Data</key>\n<prop.list>\n" +
        "<prop.pair>\n<key>Alpha Stops</key>\n<prop.list>\n" + stops("Stops Alpha", alphas) +
        "</prop.list>\n</prop.pair>\n" +
        "<prop.pair>\n<key>Color Stops</key>\n<prop.list>\n" + stops("Stops Color", colors) +
        "</prop.list>\n</prop.pair>\n" +
        "</prop.list>\n</prop.pair>\n<prop.pair>\n<key>Gradient Colors</key>\n<string>1.0</string>\n" +
        "</prop.pair>\n</prop.list>\n</prop.map>\n";
    var esc = xml.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/\n/g, "&#xA;");

    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    aepx.encoding = "UTF-8";
    aepx.open("r");
    var text = aepx.read();
    aepx.close();
    var re = /(<GCky>\s*<string>)([\s\S]*?)(<\/string>)/;
    if (!re.test(text)) return "no gradient in " + aepx.fsName;
    text = text.replace(re, function (all, a, b, c) { return a + esc + c; });
    aepx.open("w");
    aepx.write(text);
    aepx.close();
    app.open(aepx);
    app.project.save(new File(dir + "t16.aep"));
    // What AE draws, to compare with BAE.
    for (var n = 1; n <= app.project.numItems; n++) {
        if (app.project.item(n) instanceof CompItem) {
            app.project.item(n).saveFrameToPng(0, new File(dir + "t16.png"));
        }
    }
    return "saved " + dir + "t16.aep";
})();

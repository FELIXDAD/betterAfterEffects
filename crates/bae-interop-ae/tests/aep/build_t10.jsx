// Run with `tools/ae/aectl run crates/bae-interop-ae/tests/aep/build_t10.jsx`
// (AE 26). It saves the project as .aep and exports it with
// bridges/ae/bae-export.jsx, the ground truth for tests/aep.rs.
// Test project T10 for the .aep reader: gradient colors. Scripts can neither
// read nor set them, so the script writes a PDF with three known gradients
// (a linear fill red 0 / green 0.4 / blue 1, a radial fill yellow to
// orange at 0.3 to magenta, a stroke black to cyan) and AE turns it into shapes.
(function () {
    // Output goes to the system temp folder; gzip -9 tN.aep and
    // tN.bae-interchange.json from there into this folder.
    var here = new File($.fileName).parent;
    var out = new Folder(Folder.temp.fsName + "/bae-aep-fixtures");
    out.create();
    var dir = out.fsName + "/";
    var repo = here.parent.parent.parent.parent;
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    var proj = app.project;
    var pdf = new File(dir + "gradients.pdf");
    pdf.encoding = "BINARY";
    pdf.open("w");
    pdf.write("%PDF-1.4\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 200] /Resources << /Pattern << /P1 9 0 R /P2 14 0 R /P3 18 0 R >> >> /Contents 4 0 R >>\nendobj\n4 0 obj\n<< /Length 228 >>\nstream\n/Pattern cs /P1 scn 10 60 180 80 re f\n/Pattern cs /P2 scn 300 100 m 300 127.6 277.6 150 250 150 c 222.4 150 200 127.6 200 100 c 200 72.4 222.4 50 250 50 c 277.6 50 300 72.4 300 100 c f\n/Pattern CS /P3 SCN 8 w 20 20 m 380 20 l S\nendstream\nendobj\n5 0 obj\n<< /FunctionType 2 /Domain [0 1] /C0 [1 0 0] /C1 [0 1 0] /N 1 >>\nendobj\n6 0 obj\n<< /FunctionType 2 /Domain [0 1] /C0 [0 1 0] /C1 [0 0 1] /N 1 >>\nendobj\n7 0 obj\n<< /FunctionType 3 /Domain [0 1] /Functions [5 0 R 6 0 R] /Bounds [0.4] /Encode [0 1 0 1] >>\nendobj\n8 0 obj\n<< /ShadingType 2 /ColorSpace /DeviceRGB /Coords [10 0 190 0] /Function 7 0 R /Extend [true true] >>\nendobj\n9 0 obj\n<< /Type /Pattern /PatternType 2 /Shading 8 0 R >>\nendobj\n10 0 obj\n<< /FunctionType 2 /Domain [0 1] /C0 [1 1 0] /C1 [1 0.5 0] /N 1 >>\nendobj\n11 0 obj\n<< /FunctionType 2 /Domain [0 1] /C0 [1 0.5 0] /C1 [1 0 1] /N 1 >>\nendobj\n12 0 obj\n<< /FunctionType 3 /Domain [0 1] /Functions [10 0 R 11 0 R] /Bounds [0.3] /Encode [0 1 0 1] >>\nendobj\n13 0 obj\n<< /ShadingType 3 /ColorSpace /DeviceRGB /Coords [250 100 0 250 100 50] /Function 12 0 R /Extend [true true] >>\nendobj\n14 0 obj\n<< /Type /Pattern /PatternType 2 /Shading 13 0 R >>\nendobj\n15 0 obj\n<< /FunctionType 2 /Domain [0 1] /C0 [0 0 0] /C1 [0 1 1] /N 1 >>\nendobj\n16 0 obj\n<< /FunctionType 3 /Domain [0 1] /Functions [15 0 R] /Bounds [] /Encode [0 1] >>\nendobj\n17 0 obj\n<< /ShadingType 2 /ColorSpace /DeviceRGB /Coords [20 0 380 0] /Function 16 0 R /Extend [true true] >>\nendobj\n18 0 obj\n<< /Type /Pattern /PatternType 2 /Shading 17 0 R >>\nendobj\nxref\n0 19\n0000000000 65535 f \n0000000009 00000 n \n0000000058 00000 n \n0000000115 00000 n \n0000000266 00000 n \n0000000544 00000 n \n0000000624 00000 n \n0000000704 00000 n \n0000000812 00000 n \n0000000928 00000 n \n0000000994 00000 n \n0000001077 00000 n \n0000001160 00000 n \n0000001271 00000 n \n0000001399 00000 n \n0000001467 00000 n \n0000001548 00000 n \n0000001645 00000 n \n0000001763 00000 n \ntrailer\n<< /Size 19 /Root 1 0 R >>\nstartxref\n1831\n%%EOF\n");
    pdf.close();
    var footage = proj.importFile(new ImportOptions(pdf));
    var comp = proj.items.addComp("Gradients", 400, 200, 1, 4, 30);
    var src = comp.layers.add(footage);
    comp.openInViewer();
    src.selected = true;
    app.executeCommand(app.findMenuCommandId("Create Shapes from Vector Layer"));
    src.remove();
    var shapes = comp.layer(1);
    shapes.name = "gradients";
    // Keys on the first gradient's colors (same value twice: scripts can add
    // a key but not set a value).
    var found = [];
    var walk = function (g) {
        for (var i = 1; i <= g.numProperties; i++) {
            var p = g.property(i);
            if (p.matchName === "ADBE Vector Grad Colors") found.push(p);
            if (p.numProperties !== undefined) walk(p);
        }
    };
    walk(shapes.property("ADBE Root Vectors Group"));
    var keyed = "no keys";
    try { found[0].addKey(0); found[0].addKey(2); keyed = found[0].numKeys + " keys"; } catch (e) { keyed = String(e); }
    proj.save(new File(dir + "t10.aep"));
    BAE_EXPORT_OPTIONS = {outputPath: dir + "t10.bae-interchange.json", pretty: true};
    $.evalFile(repo.fsName + "/bridges/ae/bae-export.jsx");
    return dir + " done; " + found.length + " gradients, " + keyed;
})();

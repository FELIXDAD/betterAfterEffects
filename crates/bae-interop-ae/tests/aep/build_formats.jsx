// Run build_formats_media.sh first, then
// `tools/ae/aectl run crates/bae-interop-ae/tests/aep/build_formats.jsx`
// (AE 26), then gzip -9 -n <Folder.temp>/bae-aep-fixtures/formats.aep into
// this folder. The script's value is the number of files imported.
// Test project: a footage item of each file format AE imports.
(function () {
    var out = new Folder(Folder.temp.fsName + "/bae-aep-fixtures"), refused = [], i;
    out.create();
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    var files = new Folder("/private/tmp/bae-aep-formats").getFiles("*.*");
    for (i = 0; i < files.length; i += 1) {
        try {
            app.project.importFile(new ImportOptions(files[i]));
        } catch (e) {
            refused.push(files[i].name);
        }
    }
    var count = app.project.numItems;
    app.project.save(new File(out.fsName + "/formats.aep"));
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    return count + (refused.length ? " refused " + refused.join(" ") : "");
})();

// Builds proxies.aep: File > Set Proxy on footage and a comp (AE 26.2.1).
// Run with tools/ae/aectl after making the pictures:
//   python3 crates/bae-interop-ae/tests/aep/build_proxies.py <Folder.temp>/bae-aep-fixtures
// Items: `None.png` without a proxy, `On.png` with one in use, `Off.png` with
// one that is not, `Comp proxy` with one in use, and `Plain` without.
(function () {
    var dir = Folder.temp.fsName + "/bae-aep-fixtures/";
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    function footage(name) {
        return app.project.importFile(new ImportOptions(new File(dir + name)));
    }
    footage("None.png");
    var on = footage("On.png"), off = footage("Off.png");
    on.setProxy(new File(dir + "Small.png"));
    off.setProxy(new File(dir + "Small.png"));
    off.useProxy = false;
    var comp = app.project.items.addComp("Comp proxy", 64, 48, 1, 2, 25);
    comp.layers.add(on);
    comp.setProxy(new File(dir + "Frame.png"));
    app.project.items.addComp("Plain", 64, 48, 1, 2, 25).layers.add(comp);
    app.project.save(new File(dir + "proxies.aep"));
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    return "saved";
})();

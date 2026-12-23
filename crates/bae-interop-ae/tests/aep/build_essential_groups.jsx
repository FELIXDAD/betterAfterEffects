// AE scripts cannot add groups and comments to an Essential Graphics list,
// but they can open a project that has them: run the test
// `essential_groups_and_comments_round_trip` with BAE_NEW_AEP_OUT set to
// <Folder.temp>/bae-aep-fixtures, then
// `tools/ae/aectl run crates/bae-interop-ae/tests/aep/build_essential_groups.jsx`
// (AE 26), then gzip -9 -n <that folder>/essential_groups.aep into this folder.
// Test project for the .aep reader: t46 with, at the end of the list of
// "Kinds", the group "Look" (a comment and "Pic Opacity"), an empty group and
// a comment, as AE saves them. In "Main", Pic Opacity is 20 in "plain" and,
// set here, 35 in "set".
(function () {
    var dir = Folder.temp.fsName + "/bae-aep-fixtures/";
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.open(new File(dir + "t46_groups_new.aep"));
    function find(group, name) {
        for (var i = 1; i <= group.numProperties; i++) {
            var p = group.property(i);
            if (p.name === name) return p;
            var inner = p.propertyType === PropertyType.PROPERTY ? null : find(p, name);
            if (inner) return inner;
        }
        return null;
    }
    for (var i = 1; i <= app.project.numItems; i++) {
        var main = app.project.item(i);
        if (!(main instanceof CompItem) || main.name !== "Main") continue;
        find(main.layer("set").essentialProperty, "Pic Opacity").setValue(35);
    }
    app.project.save(new File(dir + "essential_groups.aep"));
    return "saved";
})();

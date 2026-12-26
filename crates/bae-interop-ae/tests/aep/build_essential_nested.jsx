// Run with `tools/ae/ae_script crates/bae-interop-ae/tests/aep/build_essential_nested.jsx` (AE 26, without a window),
// then gzip -9 -n <Folder.temp>/bae-aep-fixtures/essential_nested.aep into this folder.
// AE lets a comp publish a property of any comp (issue 2192): the properties of "Deep" are published by "Inner", which
// shows it, and by "Middle", which shows "Inner". The layers showing those two give them values of their own.
(function () {
    var out = new Folder(Folder.temp.fsName + "/bae-aep-fixtures");
    out.create();
    function comp(name, w, h) { return app.project.items.addComp(name, w, h, 1, 4, 25); }
    var deep = comp("Deep", 100, 50), inner = comp("Inner", 200, 200), middle = comp("Middle", 300, 100);
    var outer = comp("Outer", 400, 400);
    var words = deep.layers.addText("words");
    var box = deep.layers.addSolid([1, 1, 1], "box", 100, 50, 1, 4);
    var effects = box.property("ADBE Effect Parade");
    // (Adding an effect takes the ones before it away from a script.)
    effects.addProperty("ADBE Slider Control").name = "Amount";
    effects.addProperty("ADBE Fill");
    effects.addProperty("ADBE Point Control");
    var amount = effects.property(1).property(1), color = effects.property(2).property("ADBE Fill-0002");
    var spot = effects.property(3).property(1);
    amount.setValue(10);
    box.property("ADBE Transform Group").property("ADBE Opacity").expression = 'effect("Amount")(1)';
    amount.addToMotionGraphicsTemplateAs(inner, "Level");
    // The last one comes first in the list.
    words.property("ADBE Text Properties").property("ADBE Text Document").addToMotionGraphicsTemplateAs(middle, "Words");
    spot.addToMotionGraphicsTemplateAs(middle, "Spot");
    color.addToMotionGraphicsTemplateAs(middle, "Color");
    amount.addToMotionGraphicsTemplateAs(middle, "Level");
    inner.layers.add(deep).name = "deep layer";
    var a = middle.layers.add(inner), b = outer.layers.add(middle);
    a.name = "inner layer";
    b.name = "middle layer";
    var level = a.essentialProperty.property(1);
    level.setValueAtTime(0.4, 20);
    level.setValueAtTime(2, 60);
    level.setInterpolationTypeAtKey(1, KeyframeInterpolationType.HOLD, KeyframeInterpolationType.BEZIER);
    var given = b.essentialProperty;
    level = given.property(1);
    level.setValueAtTime(1, 30);
    level.setValueAtTime(3, 90);
    level.setTemporalEaseAtKey(2, [new KeyframeEase(0, 75)], [new KeyframeEase(0, 40)]);
    given.property(2).setValue([1, 0, 0.5, 1]);
    given.property(3).setValue([25, 40]);
    given.property(4).setValue(new TextDocument("other"));
    app.project.save(new File(out.fsName + "/essential_nested.aep"));
    say(given.numProperties + " properties, " + level.numKeys + " keys");
})();

// Run once on the assembled project. No save, view changes or edits to the animation slider.
(function () {
    function composition(name) {
        var found = null;
        for (var i = 1; i <= app.project.numItems; i++) {
            var item = app.project.item(i);
            if (item instanceof CompItem && item.name === name) {
                if (found) throw new Error("Duplicate comp: " + name);
                found = item;
            }
        }
        if (!found) throw new Error("Missing comp: " + name);
        return found;
    }
    function named(c, name) {
        for (var i = 1; i <= c.numLayers; i++) {
            if (c.layer(i).name === name) return c.layer(i);
        }
        return null;
    }
    var overlay = composition("911 包装"), studio = composition("911 影棚");
    var scene = named(overlay, "911 影棚") || named(overlay, "遮挡 大字 911") || named(overlay, "扫描露出的平涂车");
    if (!scene || !scene.source || scene.source.name !== studio.name) throw new Error("Missing studio instance");
    var labels = ["前盖散热口", "前轮", "前制动盘", "后轮", "尾翼"], changes = [];
    for (var i = 0; i < labels.length; i++) {
        var pin = named(studio, "点 " + labels[i]);
        var control = named(overlay, "标注 " + labels[i] + " 控制");
        if (!control || !pin) throw new Error("Missing label or pin: " + labels[i]);
        var effect = control.property("ADBE Effect Parade").property("露出");
        if (!effect || effect.matchName !== "ADBE Slider Control") throw new Error("Missing slider: " + labels[i]);
        var slider = effect.property(1);
        // Overlay opacity multiplies this factor by 100. Older builds lack the pin query.
        var expr = 'var scene = thisComp.layer("' + scene.name + '");\n' +
            'var pin = comp("911 影棚").layer("' + pin.name + '");\n' +
            'typeof pin.occlusionAtTime === "function" ? Math.max(0, Math.min(1, 1 - pin.occlusionAtTime(scene.sourceTime(time)))) : 1;';
        if (slider.expression === expr && slider.expressionEnabled) continue;
        if (slider.expression && slider.expression !== expr) throw new Error("Existing expression: " + labels[i]);
        changes.push({slider: slider, expression: expr});
    }
    if (changes.length) {
        app.beginUndoGroup("911 标注露出");
        try {
            for (var j = 0; j < changes.length; j++) {
                changes[j].slider.expression = changes[j].expression;
                changes[j].slider.expressionEnabled = true;
            }
        } finally {
            app.endUndoGroup();
        }
    }
    return "911 exposure: " + changes.length + " updated, " + labels.length + " checked";
})();

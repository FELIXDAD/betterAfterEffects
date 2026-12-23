// Opens BAE_AEP_CHECK_FILE in After Effects and returns what it holds as
// JSON: every footage item (its file, size, timing), every comp with its
// layers, and on each layer every property that
// has keyframes, an expression or a value other than its default (with
// the keys' times and values; a layer or mask reference as its index). Run by tools/ae/aep_check, which sets the
// global first; the project is closed without saving afterwards.
(function () {
    function num(v) {
        return Math.round(v * 10000) / 10000;
    }
    function ser(v) {
        if (v === null || v === undefined) return "null";
        if (typeof v === "number") return isFinite(v) ? String(num(v)) : "null";
        if (typeof v === "boolean") return v ? "true" : "false";
        if (typeof v === "string") {
            return '"' + v.replace(/\\/g, "\\\\").replace(/"/g, '\\"')
                .replace(/\r/g, "\\r").replace(/\n/g, "\\n").replace(/\t/g, "\\t") + '"';
        }
        if (v instanceof Array) {
            var a = [];
            for (var i = 0; i < v.length; i++) a.push(ser(v[i]));
            return "[" + a.join(",") + "]";
        }
        var o = [];
        for (var k in v) {
            if (v.hasOwnProperty(k)) o.push(ser(k) + ":" + ser(v[k]));
        }
        return "{" + o.join(",") + "}";
    }
    // A property value as numbers or text (paths: their vertices and
    // tangents; text: the string).
    function value(p, v) {
        switch (p.propertyValueType) {
            case PropertyValueType.SHAPE:
                return { closed: v.closed, vertices: v.vertices, inTangents: v.inTangents, outTangents: v.outTangents };
            case PropertyValueType.TEXT_DOCUMENT:
                return v.text;
            case PropertyValueType.MARKER:
                return v.comment;
            case PropertyValueType.NO_VALUE:
            case PropertyValueType.CUSTOM_VALUE:
                return null;
            default:
                return v;
        }
    }
    // A layer's layer styles: whether the group is on and each style added
    // ("on" or "off"; a style not added cannot be turned on). null without
    // any.
    function layerStyles(layer) {
        var group = null;
        try { group = layer.property("ADBE Layer Styles"); } catch (e) {}
        if (!group || !group.canSetEnabled) return null;
        var styles = {};
        for (var i = 1; i <= group.numProperties; i++) {
            var p = group.property(i);
            if (p.matchName.indexOf("/enabled") > 0 && p.canSetEnabled) {
                styles[p.matchName.split("/")[0]] = p.enabled ? "on" : "off";
            }
        }
        return { enabled: group.enabled, styles: styles };
    }
    function walk(group, path, out) {
        for (var i = 1; i <= group.numProperties; i++) {
            var p = group.property(i);
            var label = p.matchName;
            if (p.parentProperty && p.parentProperty.propertyType === PropertyType.INDEXED_GROUP) {
                label += "[" + p.name + "]";
            }
            var at = path === "" ? label : path + "/" + label;
            if (p.propertyType !== PropertyType.PROPERTY) {
                walk(p, at, out);
                continue;
            }
            var keyed = p.numKeys > 0;
            var expr = p.canSetExpression && p.expressionEnabled ? p.expression : "";
            if (!keyed && expr === "" && !p.isModified) continue;
            var e = { path: at };
            try {
                e.value = value(p, p.value);
            } catch (err) {
                e.value = null;
            }
            if (expr !== "") {
                e.expression = expr;
                // An expression that fails (say, an effect it names is gone).
                if (p.expressionError) e.expressionError = p.expressionError;
            }
            if (keyed) {
                e.keys = [];
                for (var k = 1; k <= p.numKeys; k++) {
                    var key = { time: p.keyTime(k) };
                    try {
                        key.value = value(p, p.keyValue(k));
                    } catch (err2) {
                        key.value = null;
                    }
                    key["in"] = p.keyInInterpolationType(k);
                    key.out = p.keyOutInterpolationType(k);
                    e.keys.push(key);
                }
            }
            out.push(e);
        }
    }
    var file = new File(BAE_AEP_CHECK_FILE);
    if (!file.exists) throw new Error("no such file: " + BAE_AEP_CHECK_FILE);
    if (app.project) app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.open(file);
    var result = { items: app.project.numItems, comps: [], footage: [] };
    for (var n = 1; n <= app.project.numItems; n++) {
        var it = app.project.item(n);
        if (!(it instanceof FootageItem)) continue;
        var src = it.mainSource;
        var f = {
            name: it.name,
            width: it.width,
            height: it.height,
            duration: it.duration,
            frameRate: it.frameRate,
            missing: it.footageMissing,
            still: src.isStill,
            kind: src instanceof SolidSource ? "solid" : src instanceof PlaceholderSource ? "placeholder" : "file"
        };
        if (src instanceof FileSource) {
            f.file = src.missingFootagePath || (it.file ? it.file.fsName : null);
            f.conformFrameRate = src.conformFrameRate;
            f.hasAlpha = src.hasAlpha;
        }
        result.footage.push(f);
    }
    for (var i = 1; i <= app.project.numItems; i++) {
        var item = app.project.item(i);
        if (!(item instanceof CompItem)) continue;
        var comp = {
            name: item.name,
            width: item.width,
            height: item.height,
            duration: item.duration,
            frameRate: item.frameRate,
            dropFrame: item.dropFrame,
            resolutionFactor: item.resolutionFactor,
            displayStartTime: item.displayStartTime,
            layers: []
        };
        for (var l = 1; l <= item.numLayers; l++) {
            var layer = item.layer(l);
            var props = [];
            walk(layer, "", props);
            var entry = {
                index: l,
                name: layer.name,
                matchName: layer.matchName,
                inPoint: layer.inPoint,
                outPoint: layer.outPoint,
                startTime: layer.startTime,
                enabled: layer.enabled,
                properties: props
            };
            var styles = layerStyles(layer);
            if (styles) entry.layerStyles = styles;
            // An AV layer's switches kept in its own record.
            if (layer instanceof AVLayer) {
                entry.quality = layer.quality;
                entry.samplingQuality = layer.samplingQuality;
                entry.preserveTransparency = layer.preserveTransparency;
                entry.frameBlendingType = layer.frameBlendingType;
            }
            comp.layers.push(entry);
        }
        result.comps.push(comp);
    }
    // aep_check --save-copy: the project as AE saves it.
    if (typeof BAE_AEP_CHECK_SAVE === "string") {
        var copy = new File(BAE_AEP_CHECK_SAVE);
        try {
            // AE answers false, and writes nothing, for a project it cannot
            // save.
            app.project.save(copy);
            result.savedCopy = copy.exists;
        } catch (e) {
            result.savedCopy = String(e);
        }
    }
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    return ser(result);
})();

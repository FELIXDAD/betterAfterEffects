// Opens BAE_AEP_CHECK_FILE in After Effects and returns what it holds as
// JSON: every footage item (its file, size, timing), every comp with its
// layers, and on each layer every property that
// has keyframes, an expression or a value other than its default (with
// the keys' times and values; a layer or mask reference as its index); the
// values of the others are in `unset`, by their paths.
// `settings` of the project, an item, its source, a layer and a mask are all
// that scripts can read of it (File › Project Settings, Interpret Footage,
// Composition Settings, the layer's switches and columns), by the names AE's
// scripting has for them. Run by tools/ae/aep_check and
// tools/ae/aep_random_edits, which set the global first; the project is closed
// without saving afterwards.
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
    // What is read elsewhere, says nothing of the file (what is selected, what
    // the program can do) or follows from the rest.
    var SKIP = {};
    (function () {
        var names = ["__proto__", "active", "activeCamera", "activeItem", "audioActive", "containingComp", "counters", "dirty",
            "dynamicLinkGUID", "elided", "file", "frameDuration", "frameTime", "index", "isEffect", "isMask",
            "isModified", "items", "layers", "mainSource", "markerProperty", "matchName", "missingFootagePath",
            "numItems", "numLayers", "numProperties", "parentProperty", "propertyDepth", "propertyIndex",
            "propertyType", "renderers", "renderQueue", "revision", "rootFolder", "selected", "selectedLayers",
            "selectedProperties", "selection", "toolType", "typeName", "usedFonts", "usedIn", "xmpPacket"];
        for (var i = 0; i < names.length; i++) SKIP[names[i]] = true;
    })();
    // Everything scripts can read of `o`: another item, layer or property as
    // its name and place.
    function settings(o) {
        var out = {}, all = o.reflect.properties;
        for (var i = 0; i < all.length; i++) {
            var k = all[i].name;
            if (SKIP[k] || k.indexOf("canSet") === 0) continue;
            try {
                var v = plain(o[k], 0);
                if (v !== undefined) out[k] = v;
            } catch (e) {
                // Not of this kind of thing (the light type of a solid).
            }
        }
        return out;
    }
    function plain(v, depth) {
        if (v === null || v === undefined || typeof v === "function") return v === null ? null : undefined;
        if (typeof v !== "object") return v;
        if (v instanceof Array) {
            var a = [];
            for (var i = 0; i < v.length; i++) a.push(plain(v[i], depth + 1));
            return a;
        }
        if (v instanceof CompItem || v instanceof FootageItem || v instanceof FolderItem) {
            // The root folder has the project's file name in some languages.
            return v === app.project.rootFolder ? "" : v.name;
        }
        if (v.containingComp) return v.index + " " + v.name;
        if (depth > 2) return undefined;
        var o = {};
        for (var k in v) {
            if (v.hasOwnProperty(k) && typeof v[k] !== "function") o[k] = plain(v[k], depth + 1);
        }
        return o;
    }
    function markerValue(m) {
        var out = settings(m), parameters = m.getParameters();
        for (var k in parameters) {
            if (parameters.hasOwnProperty(k)) out["parameter " + k] = String(parameters[k]);
        }
        return out;
    }
    // A property value as numbers or text (paths: their vertices and
    // tangents; text: the string and what the text has all through).
    function value(p, v) {
        switch (p.propertyValueType) {
            case PropertyValueType.SHAPE:
                return { closed: v.closed, vertices: v.vertices, inTangents: v.inTangents, outTangents: v.outTangents };
            case PropertyValueType.TEXT_DOCUMENT:
                return settings(v);
            case PropertyValueType.MARKER:
                return markerValue(v);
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
    function eases(list) {
        var out = [];
        for (var i = 0; i < list.length; i++) out.push([list[i].speed, list[i].influence]);
        return out;
    }
    function walk(group, path, out, unset) {
        for (var i = 1; i <= group.numProperties; i++) {
            var p = group.property(i);
            var label = p.matchName;
            if (p.parentProperty && p.parentProperty.propertyType === PropertyType.INDEXED_GROUP) {
                label += "[" + i + " " + p.name + "]";
            }
            var at = path === "" ? label : path + "/" + label;
            if (p.propertyType !== PropertyType.PROPERTY) {
                if (p.isMask) out.push({ path: at, value: settings(p) });
                else if (p.canSetEnabled && !p.enabled) out.push({ path: at + " off", value: true });
                walk(p, at, out, unset);
                continue;
            }
            var keyed = p.numKeys > 0;
            var expr = p.canSetExpression && p.expressionEnabled ? p.expression : "";
            var plainly = !keyed && expr === "" && !p.isModified;
            var e = { path: at };
            try {
                e.value = value(p, p.value);
            } catch (err) {
                e.value = null;
            }
            if (plainly) {
                // As AE makes it: only for what the other project has set.
                if (e.value !== null && p.propertyValueType !== PropertyValueType.MARKER) unset[at] = e.value;
                continue;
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
                    if (key["in"] === KeyframeInterpolationType.BEZIER || key.out === KeyframeInterpolationType.BEZIER) {
                        key.eases = [eases(p.keyInTemporalEase(k)), eases(p.keyOutTemporalEase(k))];
                        key.auto = [p.keyTemporalContinuous(k), p.keyTemporalAutoBezier(k)];
                    }
                    if (p.propertyValueType === PropertyValueType.TwoD_SPATIAL ||
                        p.propertyValueType === PropertyValueType.ThreeD_SPATIAL) {
                        key.tangents = [p.keyInSpatialTangent(k), p.keyOutSpatialTangent(k)];
                        key.path = [p.keySpatialContinuous(k), p.keySpatialAutoBezier(k), p.keyRoving(k)];
                    }
                    key.label = p.keyLabel(k);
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
    var result = {
        items: app.project.numItems, settings: settings(app.project), folders: [], comps: [], footage: []
    };
    for (var n = 1; n <= app.project.numItems; n++) {
        var it = app.project.item(n);
        if (it instanceof FolderItem) result.folders.push({ name: it.name, id: it.id, settings: settings(it) });
        if (!(it instanceof FootageItem)) continue;
        var src = it.mainSource;
        var f = {
            name: it.name,
            id: it.id,
            settings: settings(it),
            source: settings(src),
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
            id: item.id,
            settings: settings(item),
            width: item.width,
            height: item.height,
            duration: item.duration,
            frameRate: item.frameRate,
            dropFrame: item.dropFrame,
            resolutionFactor: item.resolutionFactor,
            displayStartTime: item.displayStartTime,
            markers: [],
            layers: []
        };
        var marks = item.markerProperty;
        for (var m = 1; m <= marks.numKeys; m++) {
            comp.markers.push({ time: marks.keyTime(m), value: markerValue(marks.keyValue(m)) });
        }
        for (var l = 1; l <= item.numLayers; l++) {
            var layer = item.layer(l);
            var props = [], unset = {};
            walk(layer, "", props, unset);
            var entry = {
                index: l,
                name: layer.name,
                settings: settings(layer),
                matchName: layer.matchName,
                inPoint: layer.inPoint,
                outPoint: layer.outPoint,
                startTime: layer.startTime,
                enabled: layer.enabled,
                properties: props,
                unset: unset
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

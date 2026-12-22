// bae-import.jsx - rebuild a BAE interchange document (docs/interop/bae-interchange.md) in After Effects.
//
// The inverse of bae-export.jsx: folders, footage (by relative path), solids, placeholders, comps,
// layers of every kind, transforms, keyframes with eases and spatial tangents, expressions, masks,
// effects (matchName + parameters), shape contents, text (source text, animators, selectors) and
// markers. ExtendScript (ES3), AE CC 2018 or later; one undo step.
//
// Usage in AE (File > Scripts > Run Script File, or tools/ae/aectl run):
//     var BAE_IMPORT_OPTIONS = {inputPath: "/path/project.bae-interchange.json"};
//     $.evalFile("/path/bae-import.jsx");
// BAE's File > Export > AE Script (.jsx) writes one self-contained .jsx: bae-export.jsx's helpers,
// this file and the document inline (BAE_IMPORT_DATA). Options:
//     inputPath   interchange JSON to read (when BAE_IMPORT_DATA is not set)
//     baseFolder  where footage paths (file:relative) start; default: the .jsx's or the JSON's folder
//     quiet       no summary alert at the end (tests, aectl)
// Tests define BAE_IMPORT_NO_AUTORUN = true and call BAE_IMPORT.run(doc, options).

(function (global) {
    if (typeof BAE_EXPORT === "undefined" || !BAE_EXPORT) {
        global.BAE_EXPORT_NO_AUTORUN = true;
        $.evalFile(new File($.fileName).parent.fsName + "/bae-export.jsx");
    }
    var B = BAE_EXPORT;
    var I = {};
    I.VERSION = "0.1.0";
    var FLICKS_PER_SECOND = 705600000;

    function hasOwn(obj, key) {
        return Object.prototype.hasOwnProperty.call(obj, key);
    }

    function isArray(v) {
        return Object.prototype.toString.call(v) === "[object Array]";
    }

    function seconds(flicks) {
        return Number(flicks) / FLICKS_PER_SECOND;
    }

    /** Text of a caught error: some AE errors throw again when concatenated directly. */
    function errText(e) {
        try {
            return e && e.message !== undefined ? String(e.message) : String(e);
        } catch (x) {
            return "error";
        }
    }

    function attrs(prim) {
        return prim && prim.attrs ? prim.attrs : {};
    }

    /** The static value of setting `name` (its Value's payload), or undefined. */
    function setting(prim, name) {
        var a = attrs(prim)[name];
        return a && a.value ? a.value.value : undefined;
    }

    function kids(prim) {
        return prim && prim.children ? prim.children : [];
    }

    function kid(prim, name) {
        var c = kids(prim);
        for (var i = 0; i < c.length; i++) {
            if (c[i].name === name) {
                return c[i];
            }
        }
        return null;
    }

    function fps(rate) {
        if (rate === undefined || rate === null) {
            return undefined;
        }
        return typeof rate === "number" ? rate : rate.num / rate.den;
    }

    function rgb(c) {
        return [c[0], c[1], c[2]];
    }

    function fitLength(arr, len) {
        var out = [];
        for (var i = 0; i < len; i++) {
            out.push(i < arr.length ? arr[i] : 0);
        }
        return out;
    }

    /** Script-interface settings use camelCase names (ae:comment); property paths use matchNames. */
    function isPropertyPath(name) {
        if (name.substr(0, 3) !== "ae:" || name.substr(0, 9) === "ae:param:") {
            return false;
        }
        var first = name.substr(3).split(":")[0];
        return !/^[a-z][A-Za-z0-9]*$/.test(first);
    }

    function decodePath(name) {
        var segs = name.substr(3).split(":");
        var out = [];
        for (var i = 0; i < segs.length; i++) {
            out.push(B.decodeSegment(segs[i]));
        }
        return out;
    }

    // ------------------------------------------------------------------ importer

    function Importer(doc, options) {
        this.doc = doc;
        this.options = options || {};
        this.warnings = [];
        this.items = {};        // prim path -> AE item
        this.layers = {};       // prim path -> {comp, layer}
        this.masks = {};        // prim path -> mask index on its layer
        this.stats = {folders: 0, footage: 0, solids: 0, comps: 0, layers: 0, masks: 0, effects: 0,
            shapes: 0, keyframes: 0, expressions: 0, markers: 0};
        this.base = this.options.baseFolder || null;
        this.fonts = {};        // PostScript name -> installed
        this.once = {};
    }

    /** options.trace(text): progress lines (tests). */
    Importer.prototype.trace = function (text) {
        if (this.options.trace) {
            this.options.trace(text);
        }
    };

    Importer.prototype.warn = function (code, path, message) {
        this.warnings.push({code: code, path: path, message: message});
    };

    /** Set one script property, warning instead of failing (older AE, read-only in this state). */
    Importer.prototype.put = function (obj, key, value, path) {
        if (value === undefined) {
            return;
        }
        try {
            obj[key] = value;
        } catch (e) {
            this.warn("setting_failed", path, key + ": " + errText(e));
        }
    };

    Importer.prototype.putEnum = function (obj, key, enumName, token, path) {
        if (token === undefined) {
            return;
        }
        var v = B.enumConstant(enumName, token);
        if (v === undefined) {
            this.warn("unknown_enum", path, enumName + " " + token);
            return;
        }
        this.put(obj, key, v, path);
    };

    Importer.prototype.run = function () {
        var doc = this.doc;
        if (!doc || doc.format !== "bae-interchange") {
            throw new Error("not a BAE interchange document");
        }
        if (String(doc.format_version).split(".")[0] !== "0" || String(doc.format_version).split(".")[1] !== "2") {
            throw new Error("unsupported interchange version " + doc.format_version + " (this script reads 0.2)");
        }
        var root = {};
        for (var i = 0; i < doc.prims.length; i++) {
            root[doc.prims[i].name] = doc.prims[i];
        }
        this.trace("project");
        this.project(root.project);
        this.trace("folders");
        this.folders(root.folders);
        this.trace("assets");
        this.assets(root.assets);
        var comps = kids(root.comps);
        for (var c = 0; c < comps.length; c++) {
            this.trace("comp " + comps[c].name);
            this.compItem(comps[c], "/comps/" + comps[c].name);
        }
        for (c = 0; c < comps.length; c++) {
            this.trace("layers of " + comps[c].name);
            this.compLayers(comps[c], "/comps/" + comps[c].name);
        }
        // Essential Graphics once every comp has its layers and effects.
        this.essential = {};
        for (c = 0; c < comps.length; c++) {
            this.essentialGraphics(comps[c], "/comps/" + comps[c].name);
        }
        this.essentialProperties();
        this.unusedSolids(root.assets);
        this.placeInFolders(root);
        return {warnings: this.warnings, stats: this.stats};
    };

    // ------------------------------------------------------------------ project, folders, assets

    Importer.prototype.project = function (prim) {
        if (!prim) {
            return;
        }
        var p = app.project;
        var path = "/project";
        var bpc = setting(prim, "bit_depth");
        if (bpc !== undefined) {
            this.put(p, "bitsPerChannel", parseInt(bpc, 10), path);
        }
        this.put(p, "linearBlending", setting(prim, "blend_colors_using_gamma_1"), path);
        var space = setting(prim, "working_space");
        if (space) {
            this.put(p, "workingSpace", space, path);
        }
        this.put(p, "linearizeWorkingSpace", setting(prim, "linearize"), path);
        this.putEnum(p, "timeDisplayType", "TimeDisplayType", setting(prim, "time_display"), path);
        var engine = setting(prim, "expression_engine");
        if (engine !== undefined) {
            this.put(p, "expressionEngine", engine === "javascript" ? "javascript-1.0" : "extendscript", path);
        }
        this.put(p, "displayStartFrame", setting(prim, "ae:displayStartFrame"), path);
        this.putEnum(p, "framesCountType", "FramesCountType", setting(prim, "ae:framesCountType"), path);
        this.putEnum(p, "feetFramesFilmType", "FeetFramesFilmType", setting(prim, "ae:feetFramesFilmType"), path);
        this.putEnum(p, "footageTimecodeDisplayStartType", "FootageTimecodeDisplayStartType",
            setting(prim, "ae:footageTimecodeDisplayStartType"), path);
        this.put(p, "framesUseFeetFrames", setting(prim, "ae:framesUseFeetFrames"), path);
    };

    Importer.prototype.folders = function (container) {
        var list = kids(container);
        for (var i = 0; i < list.length; i++) {
            var prim = list[i];
            var path = "/folders/" + prim.name;
            var f = app.project.items.addFolder(setting(prim, "name") || prim.name);
            this.itemCommon(f, prim, path);
            this.items[path] = f;
            this.stats.folders++;
        }
    };

    Importer.prototype.itemCommon = function (item, prim, path) {
        var label = setting(prim, "label");
        if (label !== undefined) {
            this.put(item, "label", label, path);
        }
        var comment = setting(prim, "ae:comment");
        if (comment) {
            this.put(item, "comment", comment, path);
        }
    };

    /** Folder > parentFolder for every item, once all exist (folders can nest in any order). */
    Importer.prototype.placeInFolders = function (root) {
        var groups = ["folders", "assets", "comps"];
        for (var g = 0; g < groups.length; g++) {
            var list = kids(root[groups[g]]);
            for (var i = 0; i < list.length; i++) {
                var path = "/" + groups[g] + "/" + list[i].name;
                var parent = setting(list[i], "ae:parentFolder") || setting(list[i], "folder");
                var item = this.items[path];
                if (item && parent && this.items[parent]) {
                    this.put(item, "parentFolder", this.items[parent], path);
                }
            }
        }
    };

    Importer.prototype.assets = function (container) {
        var list = kids(container);
        for (var i = 0; i < list.length; i++) {
            var prim = list[i];
            var path = "/assets/" + prim.name;
            var kind = setting(prim, "kind");
            if (kind === "footage" || kind === "sequence") {
                this.footage(prim, path, kind === "sequence");
            } else if (kind === "placeholder") {
                this.placeholder(prim, path);
            }
            // Solids are made by the first layer that uses them (AE has no other way); see solid().
        }
    };

    /** The footage file: file:relative from the base folder, else file:original. */
    Importer.prototype.footageFile = function (prim) {
        var rel = setting(prim, "file:relative");
        if (rel && this.base) {
            var f = new File(this.base.fsName + "/" + rel);
            if (f.exists) {
                return f;
            }
        }
        var orig = setting(prim, "file:original");
        if (orig) {
            var g = new File(orig);
            if (g.exists) {
                return g;
            }
        }
        return null;
    };

    Importer.prototype.footage = function (prim, path, sequence) {
        var file = this.footageFile(prim);
        if (!file) {
            this.warn("missing_footage", path, (setting(prim, "file:relative") || setting(prim, "file:original") || prim.name) +
                " not found; a placeholder stands in");
            this.placeholder(prim, path);
            return;
        }
        var item;
        try {
            var io = new ImportOptions(file);
            if (sequence && io.canImportAs(ImportAsType.FOOTAGE)) {
                io.sequence = true;
            }
            item = app.project.importFile(io);
        } catch (e) {
            this.warn("import_failed", path, errText(e));
            this.placeholder(prim, path);
            return;
        }
        // One layer of a PSD: a script imports a PSD whole, or every layer at once.
        if (setting(prim, "psd:layer") !== undefined && setting(prim, "psd:layer") !== null) {
            this.warn("psd_layer", path, "one layer of a PSD (" + (setting(prim, "psd:layer_name") || "") +
                "): a script cannot import a single layer; the whole file is imported");
        }
        this.put(item, "name", setting(prim, "name"), path);
        this.itemCommon(item, prim, path);
        this.interpret(item.mainSource, prim, path);
        this.put(item, "pixelAspect", setting(prim, "pixel_aspect"), path);
        this.items[path] = item;
        this.stats.footage++;
    };

    Importer.prototype.interpret = function (src, prim, path) {
        if (!src) {
            return;
        }
        this.putEnum(src, "alphaMode", "AlphaMode", setting(prim, "alpha_mode"), path);
        var premul = setting(prim, "premultiply_color");
        if (premul) {
            this.put(src, "premulColor", rgb(premul), path);
        }
        this.put(src, "invertAlpha", setting(prim, "ae:invertAlpha"), path);
        this.putEnum(src, "fieldSeparationType", "FieldSeparationType", setting(prim, "ae:fieldSeparationType"), path);
        this.putEnum(src, "removePulldown", "PulldownPhase", setting(prim, "ae:removePulldown"), path);
        var loop = setting(prim, "loop");
        if (loop) {
            this.put(src, "loop", loop, path);
        }
        var conform = setting(prim, "ae:conformFrameRate");
        if (conform) {
            this.put(src, "conformFrameRate", conform, path);
        }
    };

    Importer.prototype.placeholder = function (prim, path) {
        var w = setting(prim, "width") || 1920;
        var h = setting(prim, "height") || 1080;
        var rate = fps(setting(prim, "frame_rate")) || 30;
        var dur = setting(prim, "duration");
        var item = app.project.importPlaceholder(setting(prim, "name") || prim.name, w, h, rate,
            dur ? Math.max(seconds(dur), 1 / rate) : 1);
        this.itemCommon(item, prim, path);
        this.items[path] = item;
    };

    /** A solid asset: made with its first layer (addSolid), reused after that. */
    Importer.prototype.solidLayer = function (comp, assetPath) {
        if (this.items[assetPath]) {
            return comp.layers.add(this.items[assetPath]);
        }
        var prim = this.assetPrim(assetPath);
        var color = setting(prim, "solid_color") || [0.5, 0.5, 0.5, 1];
        var layer = comp.layers.addSolid(rgb(color), setting(prim, "name") || "Solid",
            setting(prim, "width") || comp.width, setting(prim, "height") || comp.height,
            setting(prim, "pixel_aspect") || comp.pixelAspect);
        this.items[assetPath] = layer.source;
        this.itemCommon(layer.source, prim, assetPath);
        this.stats.solids++;
        return layer;
    };

    Importer.prototype.assetPrim = function (path) {
        var name = path.substr("/assets/".length);
        for (var i = 0; i < this.doc.prims.length; i++) {
            if (this.doc.prims[i].name === "assets") {
                return kid(this.doc.prims[i], name);
            }
        }
        return null;
    };

    /** Solids no layer uses still become project items (a scratch comp makes them). */
    Importer.prototype.unusedSolids = function (container) {
        var list = kids(container);
        var scratch = null;
        for (var i = 0; i < list.length; i++) {
            var path = "/assets/" + list[i].name;
            if (setting(list[i], "kind") !== "solid" || this.items[path]) {
                continue;
            }
            if (!scratch) {
                scratch = app.project.items.addComp("bae-import scratch", 64, 64, 1, 1, 30);
            }
            var layer = this.solidLayer(scratch, path);
            layer.remove();
        }
        if (scratch) {
            scratch.remove();
        }
    };

    // ------------------------------------------------------------------ comps

    Importer.prototype.compItem = function (prim, path) {
        var rate = fps(setting(prim, "frame_rate")) || 30;
        var dur = setting(prim, "duration");
        var comp = app.project.items.addComp(setting(prim, "name") || prim.name, setting(prim, "width") || 1920,
            setting(prim, "height") || 1080, setting(prim, "pixel_aspect") || 1,
            dur ? Math.max(seconds(dur), 1 / rate) : 10, rate);
        this.items[path] = comp;
        this.itemCommon(comp, prim, path);
        var bg = setting(prim, "bg_color");
        if (bg) {
            this.put(comp, "bgColor", rgb(bg), path);
        }
        var start = setting(prim, "display_start_time");
        if (start !== undefined) {
            this.put(comp, "displayStartTime", seconds(start), path);
        }
        var was = setting(prim, "work_area_start");
        var wad = setting(prim, "work_area_duration");
        if (was !== undefined && wad !== undefined) {
            // Rounded flicks can end a hair after the comp: keep the work area inside it.
            var waStart = Math.min(seconds(was), comp.duration - comp.frameDuration);
            this.put(comp, "workAreaStart", Math.max(0, waStart), path);
            this.put(comp, "workAreaDuration", Math.max(comp.frameDuration,
                Math.min(seconds(wad), comp.duration - comp.workAreaStart)), path);
        }
        this.put(comp, "shutterAngle", setting(prim, "shutter_angle"), path);
        this.put(comp, "shutterPhase", setting(prim, "shutter_phase"), path);
        this.put(comp, "motionBlurSamplesPerFrame", setting(prim, "motion_blur_samples"), path);
        this.put(comp, "motionBlurAdaptiveSampleLimit", setting(prim, "ae:motionBlurAdaptiveSampleLimit"), path);
        this.put(comp, "motionBlur", setting(prim, "motion_blur"), path);
        this.put(comp, "frameBlending", setting(prim, "ae:frameBlending"), path);
        this.put(comp, "draft3d", setting(prim, "ae:draft3d"), path);
        this.put(comp, "hideShyLayers", setting(prim, "ae:hideShyLayers"), path);
        this.put(comp, "preserveNestedFrameRate", setting(prim, "preserve_frame_rate"), path);
        this.put(comp, "preserveNestedResolution", setting(prim, "preserve_resolution"), path);
        if (setting(prim, "ae:dropFrame") !== undefined && Math.abs(rate - Math.round(rate)) > 0.001) {
            this.put(comp, "dropFrame", setting(prim, "ae:dropFrame"), path);
        }
        var renderer = setting(prim, "renderer");
        if (renderer) {
            this.put(comp, "renderer", B.rendererMatchName(renderer), path);
        }
        var rf = setting(prim, "ae:resolutionFactor");
        if (rf) {
            this.put(comp, "resolutionFactor", [Math.round(rf[0]), Math.round(rf[1])], path);
        }
        this.stats.comps++;
    };

    Importer.prototype.compLayers = function (prim, path) {
        var comp = this.items[path];
        var list = kids(kid(prim, "layers"));
        var made = [];
        // AE puts a new layer on top: make the bottom layer first.
        for (var i = list.length - 1; i >= 0; i--) {
            var lpath = path + "/layers/" + list[i].name;
            var layer = this.makeLayer(comp, list[i], lpath);
            if (layer) {
                this.layers[lpath] = {comp: comp, layer: layer, prim: list[i]};
                made.push(lpath);
                this.stats.layers++;
            }
        }
        // Settings and timing, then everything under each layer, then links between layers.
        for (i = 0; i < made.length; i++) {
            this.trace("settings " + made[i]);
            this.layerSettings(this.layers[made[i]], made[i]);
        }
        for (i = 0; i < made.length; i++) {
            this.trace("contents " + made[i]);
            this.layerContents(this.layers[made[i]], made[i]);
        }
        for (i = 0; i < made.length; i++) {
            this.layerLinks(this.layers[made[i]], made[i]);
        }
        this.markers(comp.markerProperty, kid(prim, "markers"), path);
        for (i = 0; i < made.length; i++) {
            var l = this.layers[made[i]];
            this.put(l.layer, "locked", setting(l.prim, "locked") || undefined, made[i]);
        }
    };

    // ------------------------------------------------------------------ layers

    Importer.prototype.makeLayer = function (comp, prim, path) {
        var kind = setting(prim, "kind");
        var name = setting(prim, "name") || prim.name;
        var source = setting(prim, "source");
        var layer = null;
        try {
            if (kind === "text") {
                var doc = this.sourceTextDocument(prim);
                var box = doc && doc.box_size;
                layer = box ? comp.layers.addBoxText(box, doc.text) : comp.layers.addText(doc ? doc.text : name);
            } else if (kind === "shape") {
                layer = comp.layers.addShape();
            } else if (kind === "camera") {
                layer = comp.layers.addCamera(name, [comp.width / 2, comp.height / 2]);
            } else if (kind === "light") {
                layer = comp.layers.addLight(name, [comp.width / 2, comp.height / 2]);
            } else if (kind === "null") {
                layer = comp.layers.addNull();
                if (source && !this.items[source]) {
                    // The null's own solid stands for its asset.
                    this.items[source] = layer.source;
                    this.itemCommon(layer.source, this.assetPrim(source), source);
                    this.put(layer.source, "name", setting(this.assetPrim(source), "name"), source);
                } else if (source && this.items[source]) {
                    var made = layer.source;
                    layer.replaceSource(this.items[source], false);
                    made.remove();
                }
            } else if (source && source.substr(0, 7) === "/comps/" && this.items[source]) {
                layer = comp.layers.add(this.items[source]);
            } else if (source && this.assetKind(source) === "solid") {
                layer = this.solidLayer(comp, source);
            } else if (source && this.items[source]) {
                layer = comp.layers.add(this.items[source]);
            } else {
                this.warn("layer_source_missing", path, "no source item " + source + "; a solid stands in");
                layer = comp.layers.addSolid([0.5, 0.5, 0.5], name, comp.width, comp.height, comp.pixelAspect);
            }
        } catch (e) {
            this.warn("layer_failed", path, errText(e));
            return null;
        }
        this.put(layer, "name", name, path);
        return layer;
    };

    Importer.prototype.assetKind = function (path) {
        var prim = this.assetPrim(path);
        return prim ? setting(prim, "kind") : undefined;
    };

    Importer.prototype.sourceTextDocument = function (prim) {
        var a = attrs(prim)["ae:ADBE_Text_Properties:ADBE_Text_Document"];
        if (!a) {
            return null;
        }
        if (a.value) {
            return a.value.value;
        }
        for (var t in a.keyframes || {}) {
            if (hasOwn(a.keyframes, t)) {
                return a.keyframes[t].value.value;
            }
        }
        return null;
    };

    Importer.prototype.layerSettings = function (entry, path) {
        var layer = entry.layer;
        var prim = entry.prim;
        var kind = setting(prim, "kind");
        this.put(layer, "label", setting(prim, "label"), path);
        this.put(layer, "comment", setting(prim, "ae:comment"), path);
        if (kind !== "camera" && kind !== "light") {
            this.put(layer, "threeDLayer", setting(prim, "three_d"), path);
        }
        if (kind === "text") {
            this.put(layer, "threeDPerChar", setting(prim, "ae:threeDPerChar"), path);
        }
        if (kind === "light") {
            this.putEnum(layer, "lightType", "LightType", setting(prim, "light:type"), path);
        }
        this.put(layer, "adjustmentLayer", setting(prim, "adjustment_layer") || undefined, path);
        this.put(layer, "environmentLayer", setting(prim, "ae:environmentLayer") || undefined, path);
        this.put(layer, "guideLayer", setting(prim, "guide"), path);
        if (setting(prim, "collapse_transformation") && layer.canSetCollapseTransformation) {
            this.put(layer, "collapseTransformation", true, path);
        }
        this.put(layer, "motionBlur", setting(prim, "motion_blur"), path);
        this.put(layer, "effectsActive", setting(prim, "ae:effectsActive"), path);
        this.put(layer, "preserveTransparency", setting(prim, "ae:preserveTransparency"), path);
        this.putEnum(layer, "blendingMode", "BlendingMode", setting(prim, "blend_mode"), path);
        this.putEnum(layer, "quality", "LayerQuality", setting(prim, "quality"), path);
        this.putEnum(layer, "samplingQuality", "LayerSamplingQuality", setting(prim, "sampling"), path);
        this.putEnum(layer, "frameBlendingType", "FrameBlendingType", setting(prim, "ae:frameBlendingType"), path);
        this.putEnum(layer, "autoOrient", "AutoOrientType", setting(prim, "auto_orient"), path);
        this.put(layer, "enabled", setting(prim, "enabled"), path);
        this.put(layer, "audioEnabled", setting(prim, "audio_enabled"), path);
        this.put(layer, "solo", setting(prim, "solo") && layer.enabled ? true : undefined, path);
        this.put(layer, "shy", setting(prim, "shy"), path);
        if (setting(prim, "time_remap_enabled")) {
            this.put(layer, "timeRemapEnabled", true, path);
        }
        if (setting(prim, "transform:separate_dimensions")) {
            try {
                layer.property("ADBE Transform Group").property("ADBE Position").dimensionsSeparated = true;
            } catch (e) {
                this.warn("setting_failed", path, "separate dimensions: " + errText(e));
            }
        }
        // Timing before keyframes: keyframe times are comp times (docs 4.2).
        var start = setting(prim, "start_time");
        if (start !== undefined) {
            this.put(layer, "startTime", seconds(start), path);
        }
        var stretch = setting(prim, "stretch");
        if (stretch !== undefined && stretch !== 100) {
            this.put(layer, "stretch", stretch, path);
        }
        var inP = setting(prim, "in_point");
        var outP = setting(prim, "out_point");
        if (inP !== undefined && outP !== undefined) {
            try {
                if (seconds(inP) >= layer.outPoint) {
                    layer.outPoint = seconds(outP);
                    layer.inPoint = seconds(inP);
                } else {
                    layer.inPoint = seconds(inP);
                    layer.outPoint = seconds(outP);
                }
            } catch (e2) {
                this.warn("setting_failed", path, "in/out point: " + errText(e2));
            }
        }
    };

    /** Masks, effects, shape contents and text animators, then every property value. */
    Importer.prototype.layerContents = function (entry, path) {
        var prim = entry.prim;
        var masks = kids(kid(prim, "masks"));
        var i;
        for (i = 0; i < masks.length; i++) {
            this.mask(entry, masks[i], path + "/masks/" + masks[i].name, i + 1);
        }
        var effects = kids(kid(prim, "effects"));
        var fxIndex = 0;
        for (i = 0; i < effects.length; i++) {
            if (this.addItem(entry, ["ADBE Effect Parade"], effects[i], path + "/effects/" + effects[i].name)) {
                fxIndex++;
                effects[i].__address = ["ADBE Effect Parade", fxIndex];
                this.stats.effects++;
            }
        }
        this.contents(entry, kid(prim, "contents"), ["ADBE Root Vectors Group"], path + "/contents");
        var animators = kids(kid(prim, "animators"));
        var anIndex = 0;
        for (i = 0; i < animators.length; i++) {
            var apath = path + "/animators/" + animators[i].name;
            var aaddr = ["ADBE Text Properties", "ADBE Text Animators"];
            if (this.addItem(entry, aaddr, animators[i], apath)) {
                anIndex++;
                animators[i].__address = aaddr.concat([anIndex]);
                var selectors = kids(kid(animators[i], "selectors"));
                var selIndex = 0;
                for (var s = 0; s < selectors.length; s++) {
                    var saddr = animators[i].__address.concat(["ADBE Text Selectors"]);
                    if (this.addItem(entry, saddr, selectors[s], apath + "/selectors/" + selectors[s].name)) {
                        selIndex++;
                        selectors[s].__address = saddr.concat([selIndex]);
                    }
                }
            }
        }
        this.warnUnknownContainers(prim, path);

        // Values: the layer's own property tree, then each item's.
        this.applyAttrs(entry, prim, [], path);
        for (i = 0; i < masks.length; i++) {
            this.applyAttrs(entry, masks[i], ["ADBE Mask Parade", i + 1], path + "/masks/" + masks[i].name);
            this.put(this.resolve(entry, ["ADBE Mask Parade", i + 1]), "locked",
                setting(masks[i], "locked") || undefined, path);
        }
        for (i = 0; i < effects.length; i++) {
            if (effects[i].__address) {
                this.applyAttrs(entry, effects[i], effects[i].__address, path + "/effects/" + effects[i].name,
                    setting(effects[i], "match_name"));
            }
        }
        this.contentValues(entry, kid(prim, "contents"), path + "/contents");
        for (i = 0; i < animators.length; i++) {
            if (!animators[i].__address) {
                continue;
            }
            var ap = path + "/animators/" + animators[i].name;
            this.applyAttrs(entry, animators[i], animators[i].__address, ap);
            var sels = kids(kid(animators[i], "selectors"));
            for (var t = 0; t < sels.length; t++) {
                if (sels[t].__address) {
                    this.applyAttrs(entry, sels[t], sels[t].__address, ap + "/selectors/" + sels[t].name);
                }
            }
        }
        this.markers(entry.layer.property("ADBE Marker"), kid(prim, "markers"), path);
    };

    var KNOWN_CONTAINERS = {masks: true, effects: true, contents: true, animators: true, markers: true};

    Importer.prototype.warnUnknownContainers = function (prim, path) {
        var c = kids(prim);
        for (var i = 0; i < c.length; i++) {
            if (!c[i].prim_type && !hasOwn(KNOWN_CONTAINERS, c[i].name)) {
                this.warn("unsupported_group", path + "/" + c[i].name, "indexed group not rebuilt");
            }
        }
    };

    /** Add one indexed-group child (effect, shape item, animator, selector) by its match_name. */
    Importer.prototype.addItem = function (entry, groupAddress, prim, path) {
        var matchName = setting(prim, "match_name");
        var group = this.resolve(entry, groupAddress);
        if (!group || !matchName) {
            this.warn("add_failed", path, "no group or match name");
            return false;
        }
        var added = null;
        try {
            if (group.canAddProperty && !group.canAddProperty(matchName)) {
                this.warn(groupAddress[0] === "ADBE Effect Parade" ? "effect_missing" : "add_failed", path,
                    matchName + " cannot be added here (plug-in missing?)");
                return false;
            }
            added = group.addProperty(matchName);
        } catch (e) {
            this.warn("add_failed", path, matchName + ": " + errText(e));
            return false;
        }
        var name = setting(prim, "name");
        if (name) {
            this.put(added, "name", name, path);
        }
        var enabled = setting(prim, "enabled");
        if (enabled === false) {
            this.put(added, "enabled", false, path);
        }
        if (groupAddress[0] === "ADBE Effect Parade") {
            this.noMasks(added, path);
        }
        return true;
    };

    /**
     * An effect's mask parameters start at None; the document's values are set later. AE
     * picks the effect's default mask on a layer with masks (Stroke's Path: the first
     * mask), and BAE writes no value for None.
     */
    Importer.prototype.noMasks = function (group, path) {
        for (var i = 1; i <= group.numProperties; i++) {
            var p = group.property(i);
            if (p.propertyType !== PropertyType.PROPERTY) {
                this.noMasks(p, path);
            } else if (p.propertyValueType === PropertyValueType.MASK_INDEX && p.value !== 0) {
                try {
                    p.setValue(0);
                } catch (e) {
                    this.warn("setting_failed", path, p.matchName + ": " + errText(e));
                }
            }
        }
    };

    Importer.prototype.contents = function (entry, container, address, path) {
        var list = kids(container);
        var index = 0;
        for (var i = 0; i < list.length; i++) {
            var ipath = path + "/" + list[i].name;
            if (!this.addItem(entry, address, list[i], ipath)) {
                continue;
            }
            index++;
            list[i].__address = address.concat([index]);
            this.stats.shapes++;
            var inner = kid(list[i], "contents");
            if (inner) {
                this.contents(entry, inner, list[i].__address.concat(["ADBE Vectors Group"]), ipath + "/contents");
            }
        }
    };

    Importer.prototype.contentValues = function (entry, container, path) {
        var list = kids(container);
        for (var i = 0; i < list.length; i++) {
            if (!list[i].__address) {
                continue;
            }
            var ipath = path + "/" + list[i].name;
            this.applyAttrs(entry, list[i], list[i].__address, ipath);
            var inner = kid(list[i], "contents");
            if (inner) {
                this.contentValues(entry, inner, ipath + "/contents");
            }
        }
    };

    Importer.prototype.mask = function (entry, prim, path, index) {
        var parade = this.resolve(entry, ["ADBE Mask Parade"]);
        var m;
        try {
            m = parade.addProperty("ADBE Mask Atom");
        } catch (e) {
            this.warn("add_failed", path, "mask: " + errText(e));
            return;
        }
        this.masks[path] = index;
        this.put(m, "name", setting(prim, "name"), path);
        this.putEnum(m, "maskMode", "MaskMode", setting(prim, "mode"), path);
        this.put(m, "inverted", setting(prim, "inverted"), path);
        this.put(m, "rotoBezier", setting(prim, "ae:rotoBezier"), path);
        this.putEnum(m, "maskMotionBlur", "MaskMotionBlur", setting(prim, "ae:maskMotionBlur"), path);
        this.putEnum(m, "maskFeatherFalloff", "MaskFeatherFalloff", setting(prim, "ae:maskFeatherFalloff"), path);
        var c = setting(prim, "color");
        if (c) {
            this.put(m, "color", rgb(c), path);
        }
        this.stats.masks++;
    };

    /** Parent and track matte, once every layer of the comp exists. */
    Importer.prototype.layerLinks = function (entry, path) {
        var layer = entry.layer;
        var prim = entry.prim;
        var parent = setting(prim, "parent");
        if (parent && this.layers[parent]) {
            try {
                // Keep the child's own transform values (Layer.parent = would compensate).
                if (layer.setParentWithJump) {
                    layer.setParentWithJump(this.layers[parent].layer);
                } else {
                    layer.parent = this.layers[parent].layer;
                }
            } catch (e) {
                this.warn("setting_failed", path, "parent: " + errText(e));
            }
        }
        var matte = setting(prim, "track_matte");
        if (matte && matte !== "none") {
            var type = B.enumConstant("TrackMatteType", matte);
            var matteLayer = setting(prim, "track_matte_layer");
            try {
                if (layer.setTrackMatte && matteLayer && this.layers[matteLayer]) {
                    layer.setTrackMatte(this.layers[matteLayer].layer, type);
                } else if (!layer.setTrackMatte) {
                    // Before AE 2023 the matte is the layer above. From 2023 a
                    // type without a matte layer does nothing (as in BAE).
                    layer.trackMatteType = type;
                }
            } catch (e2) {
                this.warn("setting_failed", path, "track matte: " + errText(e2));
            }
        }
    };

    // ------------------------------------------------------------------ essential graphics

    /** The layer entry, AE address and effect matchName of the prim at `target`. */
    Importer.prototype.essentialTarget = function (target) {
        if (this.layers[target]) {
            return {entry: this.layers[target], address: [], effect: null};
        }
        for (var lpath in this.layers) {
            if (!hasOwn(this.layers, lpath) || target.indexOf(lpath + "/") !== 0) {
                continue;
            }
            var entry = this.layers[lpath];
            var steps = target.substr(lpath.length + 1).split("/");
            var prim = entry.prim;
            for (var i = 0; i < steps.length && prim; i++) {
                prim = kid(prim, steps[i]);
            }
            if (!prim || !prim.__address) {
                return null;
            }
            var effect = prim.prim_type === "Effect" ? setting(prim, "match_name") : null;
            return {entry: entry, address: prim.__address, effect: effect};
        }
        return null;
    };

    /**
     * A comp's Essential Graphics list: its template name and published properties (AE lists the
     * last one added first, so they are added from the end). AE scripts cannot add groups or comments.
     */
    Importer.prototype.essentialGraphics = function (prim, path) {
        var list = kid(prim, "essential");
        var comp = this.items[path];
        if (!list || !comp) {
            return;
        }
        var props = [];
        var walk = function (group, self) {
            var entries = kids(group);
            for (var i = 0; i < entries.length; i++) {
                if (entries[i].prim_type === "EssentialProperty") {
                    props.push(entries[i]);
                } else {
                    if (entries[i].prim_type === "EssentialGroup") {
                        walk(entries[i], self);
                    }
                    if (!hasOwn(self.once, "essential_formatting")) {
                        self.once.essential_formatting = true;
                        self.warn("essential_formatting", path,
                            "AE scripts cannot add Essential Graphics groups or comments; add them in AE");
                    }
                }
            }
        };
        walk(list, this);
        var name = setting(prim, "essential_name");
        if (name) {
            try {
                comp.motionGraphicsTemplateName = name;
            } catch (e) {
                this.warn("setting_failed", path, "Essential Graphics name: " + errText(e));
            }
        }
        var added = [];
        for (var k = props.length - 1; k >= 0; k--) {
            var e = props[k];
            var epath = path + "/essential/" + e.name;
            var found = this.essentialTarget(setting(e, "target") || "");
            var attr = setting(e, "target_attr") || "";
            var prop = null;
            // Replaceable media: the layer itself is published.
            if (found && attr === "source" && !found.address.length) {
                prop = found.entry.layer;
            } else if (found) {
                var segments = found.effect && attr.substr(0, 6) === "param:"
                    ? [{name: found.effect + "-" + attr.substr(6), occurrence: 1}]
                    : (isPropertyPath(attr) ? decodePath(attr) : null);
                try {
                    prop = segments ? this.findProperty(found.entry, found.address, segments) : null;
                } catch (e1) {
                    prop = null;
                }
            }
            if (!prop) {
                this.warn("property_not_found", epath, attr);
                continue;
            }
            try {
                prop.addToMotionGraphicsTemplateAs(comp, setting(e, "name") || e.name);
                added.unshift(e.name);
            } catch (e2) {
                this.warn("property_failed", epath, "Essential Graphics: " + errText(e2));
            }
        }
        this.essential[path] = added;
    };

    /** The pre-comp layers' values for their comps' published properties. */
    Importer.prototype.essentialProperties = function () {
        for (var lpath in this.layers) {
            if (!hasOwn(this.layers, lpath)) {
                continue;
            }
            var entry = this.layers[lpath];
            var list = this.essential[setting(entry.prim, "source") || ""];
            var a = attrs(entry.prim);
            if (!list) {
                continue;
            }
            for (var name in a) {
                if (!hasOwn(a, name) || name.indexOf("essential:") !== 0) {
                    continue;
                }
                var index = -1;
                for (var i = 0; i < list.length; i++) {
                    if (list[i] === name.substr(10)) {
                        index = i;
                    }
                }
                try {
                    var prop = index >= 0 ? entry.layer.essentialProperty.property(index + 1) : null;
                    if (!prop) {
                        this.warn("property_not_found", lpath, name);
                        continue;
                    }
                    var media = a[name].value;
                    if (media && media.type === "prim_ref") {
                        var item = this.items[media.value];
                        if (item) {
                            prop.setAlternateSource(item);
                        } else {
                            this.warn("layer_source_missing", lpath, name + ": " + media.value);
                        }
                        continue;
                    }
                    this.applyAttr(prop, a[name], entry);
                } catch (e) {
                    this.warn("property_failed", lpath, name + ": " + errText(e));
                }
            }
        }
    };

    // ------------------------------------------------------------------ properties

    /** Walk `address` (matchNames and 1-based indices) down from the layer. */
    Importer.prototype.resolve = function (entry, address) {
        var p = entry.layer;
        for (var i = 0; i < address.length; i++) {
            if (!p) {
                return null;
            }
            p = p.property(address[i]);
        }
        return p;
    };

    /**
     * The property at `segments` under `address`, adding text animator properties (and the like)
     * that AE only creates on request.
     */
    Importer.prototype.findProperty = function (entry, address, segments) {
        var path = address.slice(0);
        for (var i = 0; i < segments.length; i++) {
            var parent = this.resolve(entry, path);
            if (!parent) {
                return null;
            }
            var seg = segments[i];
            var next = null;
            var seen = 0;
            for (var k = 1; k <= parent.numProperties; k++) {
                var p = parent.property(k);
                if (p && p.matchName === seg.name) {
                    seen++;
                    if (seen === seg.occurrence) {
                        next = k;
                        break;
                    }
                }
            }
            if (next === null) {
                try {
                    if (parent.canAddProperty && parent.canAddProperty(seg.name)) {
                        parent.addProperty(seg.name);
                        next = seg.name;
                    }
                } catch (e) {
                    next = null;
                }
            }
            if (next === null) {
                return null;
            }
            path.push(next);
        }
        return this.resolve(entry, path);
    };

    /** Add the last segment's property to its group (AE shows it from then on); the new property. */
    Importer.prototype.reveal = function (entry, address, segments) {
        var group = this.findProperty(entry, address, segments.slice(0, segments.length - 1));
        var name = segments[segments.length - 1].name;
        try {
            if (group && group.canAddProperty && group.canAddProperty(name)) {
                group.addProperty(name);
                return this.findProperty(entry, address, segments);
            }
        } catch (e) {
            return null;
        }
        return null;
    };

    var SEPARATED = {"ADBE Position_0": true, "ADBE Position_1": true, "ADBE Position_2": true};

    /** Every ae: property-tree attribute (and param:NNNN on effects) of `prim`. */
    Importer.prototype.applyAttrs = function (entry, prim, address, path, effectMatchName) {
        var a = attrs(prim);
        var separated = setting(entry.prim, "transform:separate_dimensions") === true;
        for (var name in a) {
            if (!hasOwn(a, name)) {
                continue;
            }
            var segments;
            if (effectMatchName && name.substr(0, 6) === "param:") {
                segments = [{name: effectMatchName + "-" + name.substr(6), occurrence: 1}];
            } else if (isPropertyPath(name)) {
                segments = decodePath(name);
            } else {
                continue;
            }
            var last = segments[segments.length - 1].name;
            // AE scripts cannot set gradient colors: the gradient keeps AE's default.
            if (last === "ADBE Vector Grad Colors") {
                this.warn("gradient_colors", path, "AE scripts cannot set gradient colors; set them in AE");
                continue;
            }
            // Position or its separated dimensions, as the layer has them.
            if (address.length === 0 && (SEPARATED[last] ? !separated : (last === "ADBE Position" && separated))) {
                continue;
            }
            var prop;
            try {
                prop = this.findProperty(entry, address, segments);
            } catch (e) {
                prop = null;
            }
            if (!prop || prop.propertyType !== PropertyType.PROPERTY) {
                this.warn("property_not_found", path, name);
                continue;
            }
            try {
                this.applyAttr(prop, a[name], entry);
            } catch (e2) {
                // Text animator properties exist hidden until added: add, then set again.
                var again = this.reveal(entry, address, segments);
                try {
                    if (!again) {
                        throw e2;
                    }
                    this.applyAttr(again, a[name], entry);
                } catch (e3) {
                    this.warn("property_failed", path, name + ": " + errText(e3));
                }
            }
        }
    };

    var INTERP = {linear: "LINEAR", bezier: "BEZIER", hold: "HOLD"};

    function interpType(token) {
        return KeyframeInterpolationType[INTERP[token || "linear"] || "LINEAR"];
    }

    function sameValue(a, b) {
        if (typeof a === "number" && typeof b === "number") {
            return Math.abs(a - b) <= 1e-9 * Math.max(1, Math.abs(a));
        }
        if (isArray(a) && isArray(b)) {
            if (a.length !== b.length) {
                return false;
            }
            for (var i = 0; i < a.length; i++) {
                if (!sameValue(a[i], b[i])) {
                    return false;
                }
            }
            return true;
        }
        return false;
    }

    function holdOnly(prop) {
        return !prop.isInterpolationTypeValid(KeyframeInterpolationType.LINEAR);
    }

    function easeCount(prop) {
        var vt = prop.propertyValueType;
        if (vt === PropertyValueType.TwoD) {
            return 2;
        }
        if (vt === PropertyValueType.ThreeD) {
            return 3;
        }
        return 1;
    }

    function easeList(list, count) {
        var out = [];
        for (var i = 0; i < count; i++) {
            var e = list[Math.min(i, list.length - 1)];
            out.push(new KeyframeEase(e.speed, Math.max(0.1, Math.min(100, e.influence))));
        }
        return out;
    }

    /** A bae-model Value as the raw AE value for `prop`. */
    Importer.prototype.aeValue = function (v, prop, entry) {
        var t = v.type;
        if (t === "float" || t === "int") {
            return v.value;
        }
        if (t === "bool") {
            return v.value ? 1 : 0;
        }
        if (t === "vec2" || t === "vec3" || t === "color" || t === "float_list") {
            var cur = prop.value;
            return isArray(cur) ? fitLength(v.value, cur.length) : v.value[0];
        }
        if (t === "bezier") {
            return this.shape(v.value);
        }
        if (t === "text_document") {
            return this.textDocument(v.value, prop);
        }
        if (t === "prim_ref") {
            if (this.layers[v.value]) {
                return this.layers[v.value].layer.index;
            }
            if (hasOwn(this.masks, v.value)) {
                return this.masks[v.value];
            }
            return 0;
        }
        if (t === "string") {
            return v.value;
        }
        throw new Error("value type " + t + " is not supported");
    };

    Importer.prototype.shape = function (b) {
        var s = new Shape();
        if (!b.vertices.length) {
            return s;
        }
        s.vertices = b.vertices;
        s.inTangents = b.in_tangents;
        s.outTangents = b.out_tangents;
        s.closed = !!b.closed;
        var f = b.feather;
        if (f && f.length) {
            var segs = [];
            var rel = [];
            var radii = [];
            var interps = [];
            var tensions = [];
            var types = [];
            var angles = [];
            for (var i = 0; i < f.length; i++) {
                segs.push(f[i].segment);
                rel.push(f[i].t);
                radii.push(f[i].radius);
                interps.push(f[i].hold ? 1 : 0);
                tensions.push(f[i].tension);
                types.push(f[i].inner ? 1 : 0);
                angles.push(f[i].corner_angle);
            }
            s.featherSegLocs = segs;
            s.featherRelSegLocs = rel;
            s.featherRadii = radii;
            s.featherInterps = interps;
            s.featherTensions = tensions;
            s.featherTypes = types;
            s.featherRelCornerAngles = angles;
        }
        return s;
    };

    var TEXT_FIELDS = [
        ["font_size", "fontSize"], ["stroke_width", "strokeWidth"], ["stroke_over_fill", "strokeOverFill"],
        ["tracking", "tracking"], ["baseline_shift", "baselineShift"], ["faux_bold", "fauxBold"],
        ["faux_italic", "fauxItalic"], ["all_caps", "allCaps"], ["small_caps", "smallCaps"],
        ["superscript", "superscript"], ["subscript", "subscript"], ["tsume", "tsume"],
        // Paragraph (AE 24.3+).
        ["first_line_indent", "firstLineIndent"], ["left_indent", "startIndent"], ["right_indent", "endIndent"],
        ["space_before", "spaceBefore"], ["space_after", "spaceAfter"]
    ];

    /**
     * The installed font's PostScript name for `name` (a PostScript name, or a family as BAE may
     * write it) or `family` + `style`; null when it is not installed. Before AE 24.0 (no app.fonts)
     * `name` as given.
     */
    Importer.prototype.fontName = function (name, family, style) {
        var key = name + "|" + (family || "") + "|" + (style || "");
        if (hasOwn(this.fonts, key)) {
            return this.fonts[key];
        }
        var found = name;
        try {
            if (app.fonts && app.fonts.getFontsByPostScriptName) {
                var byName = app.fonts.getFontsByPostScriptName(name);
                found = null;
                if (byName && byName.length) {
                    found = name;
                } else if (app.fonts.getFontsByFamilyNameAndStyleName) {
                    var styles = [style || "Regular", "Regular", "Roman", "Book", "Medium"];
                    for (var i = 0; i < styles.length && !found; i++) {
                        var list = app.fonts.getFontsByFamilyNameAndStyleName(family || name, styles[i]);
                        if (list && list.length) {
                            found = list[0].postScriptName;
                        }
                    }
                }
            }
        } catch (e) {
            found = name;
        }
        this.fonts[key] = found;
        return found;
    };

    Importer.prototype.warnOnce = function (code, what) {
        if (!hasOwn(this.once, code + "$" + what)) {
            this.once[code + "$" + what] = true;
            this.warn(code, "", what + " is not installed; the text keeps its current font");
        }
    };

    Importer.prototype.textDocument = function (o, prop) {
        var td = prop.value;
        td.text = o.text;
        if (o.font && o.font !== td.font) {
            // A font this machine lacks makes AE stop on a dialog: look it up first (AE 24+).
            var font = this.fontName(o.font, o.font_family, o.font_style);
            if (font) {
                try {
                    td.font = font;
                } catch (e) {
                    this.warnOnce("font_missing", o.font);
                }
            } else {
                this.warnOnce("font_missing", o.font);
            }
        }
        if (o.line_orientation && typeof LineOrientation !== "undefined") {
            try {
                td.lineOrientation = o.line_orientation === "vertical" ?
                    LineOrientation.VERTICAL_RIGHT_TO_LEFT : LineOrientation.HORIZONTAL;
            } catch (e4) {
                // read-only before AE 24.3
            }
        }
        for (var i = 0; i < TEXT_FIELDS.length; i++) {
            var key = TEXT_FIELDS[i][0];
            if (o[key] !== undefined) {
                try {
                    td[TEXT_FIELDS[i][1]] = o[key];
                } catch (e2) {
                    // Older AE: the field is read-only.
                }
            }
        }
        // bae-model's percent; AE takes fractions.
        var scales = [["horizontal_scale", "horizontalScale"], ["vertical_scale", "verticalScale"]];
        for (var si = 0; si < scales.length; si++) {
            if (o[scales[si][0]] !== undefined) {
                try {
                    td[scales[si][1]] = o[scales[si][0]] / 100;
                } catch (e5) {
                    // Older AE: the field is read-only.
                }
            }
        }
        // BAE's fill without color is transparent (AE: applyFill off).
        td.applyFill = o.apply_fill !== false && !(o.fill_color && o.fill_color[3] === 0);
        if (o.fill_color) {
            td.fillColor = rgb(o.fill_color);
        }
        if (o.line_join) {
            try {
                td.lineJoinType = {
                    miter: LineJoinType.LINE_JOIN_MITER,
                    round: LineJoinType.LINE_JOIN_ROUND,
                    bevel: LineJoinType.LINE_JOIN_BEVEL
                }[o.line_join];
            } catch (e6) {
                // Before AE 24.0: no line join.
            }
        }
        td.applyStroke = !!o.stroke_color;
        if (o.stroke_color) {
            td.strokeColor = rgb(o.stroke_color);
        }
        if (o.justification) {
            var j = B.enumConstant("ParagraphJustification", o.justification);
            if (j !== undefined && o.justification !== "multiple") {
                td.justification = j;
            }
        }
        if (o.leading !== undefined) {
            td.autoLeading = false;
            td.leading = o.leading;
        } else {
            td.autoLeading = true;
        }
        if (o.box_size && td.boxText) {
            try {
                td.boxTextSize = o.box_size;
            } catch (e3) {
                // read-only before AE 13.2
            }
        }
        return td;
    };

    /**
     * Apply an AttrSpec: values and interpolation first, eases and tangents next, flags last (AE
     * recomputes auto-Bezier eases and roving times when flags change); the expression after.
     */
    Importer.prototype.applyAttr = function (prop, spec, entry) {
        var times = [];
        for (var t in spec.keyframes || {}) {
            if (hasOwn(spec.keyframes, t)) {
                times.push(t);
            }
        }
        times.sort(function (a, b) {
            return Number(a) - Number(b);
        });
        if (times.length === 0 && spec.value) {
            var target = this.aeValue(spec.value, prop, entry);
            // Unchanged values stay as they are: hidden properties (3D on a 2D layer, layer
            // styles that are off) refuse setValue, and AE writes their defaults anyway.
            if (!sameValue(prop.value, target)) {
                prop.setValue(target);
            }
        }
        var i;
        var kf;
        for (i = 0; i < times.length; i++) {
            kf = spec.keyframes[times[i]];
            prop.setValueAtTime(seconds(times[i]), this.aeValue(kf.value, prop, entry));
        }
        var indices = [];
        for (i = 0; i < times.length; i++) {
            indices.push(prop.nearestKeyIndex(seconds(times[i])));
        }
        var spatial = B.isSpatialType(prop.propertyValueType);
        var dims = isArray(prop.value) ? prop.value.length : 1;
        for (i = 0; i < times.length; i++) {
            kf = spec.keyframes[times[i]];
            var k = indices[i];
            // Text documents (and a few other types) only hold; asking for more makes AE stall.
            var tin = interpType(kf.interp_in);
            var tout = interpType(kf.interp_out);
            if (prop.isInterpolationTypeValid(tin) && prop.isInterpolationTypeValid(tout)) {
                prop.setInterpolationTypeAtKey(k, tin, tout);
            }
            if ((kf.ease_in || kf.ease_out) && !holdOnly(prop)) {
                var n = easeCount(prop);
                try {
                    prop.setTemporalEaseAtKey(k, easeList(kf.ease_in || kf.ease_out, n),
                        easeList(kf.ease_out || kf.ease_in, n));
                } catch (e) {
                    // Hold keys and some value types refuse eases.
                }
            }
            if (spatial && (kf.spatial_in || kf.spatial_out)) {
                prop.setSpatialTangentsAtKey(k, fitLength(kf.spatial_in || [0, 0, 0], dims),
                    fitLength(kf.spatial_out || [0, 0, 0], dims));
            }
            // A temporal ease turns both sides Bezier: put linear and hold sides back.
            if ((kf.interp_in || "linear") !== "bezier" || (kf.interp_out || "linear") !== "bezier") {
                if (prop.isInterpolationTypeValid(tin) && prop.isInterpolationTypeValid(tout)) {
                    prop.setInterpolationTypeAtKey(k, tin, tout);
                }
            }
        }
        for (i = 0; i < times.length; i++) {
            kf = spec.keyframes[times[i]];
            var f = kf.flags || {};
            var key = indices[i];
            prop.setTemporalContinuousAtKey(key, !!f.temporal_continuous);
            prop.setTemporalAutoBezierAtKey(key, !!f.temporal_auto_bezier);
            if (spatial) {
                prop.setSpatialContinuousAtKey(key, !!f.spatial_continuous);
                prop.setSpatialAutoBezierAtKey(key, !!f.spatial_auto_bezier);
            }
            if (kf.label) {
                try {
                    prop.setLabelAtKey(key, kf.label);
                } catch (e2) {
                    // keyframe labels need AE 22.6+
                }
            }
        }
        if (spatial) {
            for (i = 0; i < times.length; i++) {
                kf = spec.keyframes[times[i]];
                if (kf.flags && kf.flags.roving) {
                    prop.setRovingAtKey(indices[i], true);
                }
            }
        }
        this.stats.keyframes += times.length;
        if (spec.expression && prop.canSetExpression) {
            prop.expression = spec.expression.source;
            prop.expressionEnabled = spec.expression.enabled !== false;
            this.stats.expressions++;
        }
    };

    // ------------------------------------------------------------------ markers

    Importer.prototype.markers = function (markerProp, container, path) {
        var list = kids(container);
        for (var i = 0; i < list.length; i++) {
            var m = list[i];
            var mv = new MarkerValue(setting(m, "comment") || "", setting(m, "chapter") || "",
                setting(m, "url") || "", setting(m, "frame_target") || "", setting(m, "cue_point_name") || "");
            var dur = setting(m, "duration");
            if (dur) {
                mv.duration = seconds(dur);
            }
            if (setting(m, "ae:eventCuePoint")) {
                mv.eventCuePoint = true;
            }
            var label = setting(m, "label");
            if (label) {
                this.put(mv, "label", label, path);
            }
            if (setting(m, "protected_region")) {
                this.put(mv, "protectedRegion", true, path);
            }
            var params = {};
            var any = false;
            var a = attrs(m);
            for (var k in a) {
                if (hasOwn(a, k) && k.substr(0, 9) === "ae:param:") {
                    params[B.decodeSegment(k.substr(9)).name] = setting(m, k);
                    any = true;
                }
            }
            if (any) {
                mv.setParameters(params);
            }
            try {
                markerProp.setValueAtTime(seconds(setting(m, "time") || 0), mv);
                this.stats.markers++;
            } catch (e) {
                this.warn("marker_failed", path, errText(e));
            }
        }
    };

    // ------------------------------------------------------------------ entry points

    /** Import `doc` (a parsed interchange document) into the open project. */
    I.run = function (doc, options) {
        var importer = new Importer(doc, options);
        app.beginUndoGroup("Import BAE Project");
        try {
            return importer.run();
        } finally {
            app.endUndoGroup();
        }
    };

    I.Importer = Importer;
    global.BAE_IMPORT = I;

    function summary(result) {
        var s = result.stats;
        var text = "BAE: " + s.comps + " comps, " + s.layers + " layers, " + s.keyframes + " keyframes imported.";
        if (result.warnings.length) {
            text += "\n" + result.warnings.length + " warnings:";
            for (var i = 0; i < result.warnings.length && i < 12; i++) {
                var w = result.warnings[i];
                text += "\n- " + w.path + ": " + w.message;
            }
        }
        return text;
    }

    function main() {
        var opts = typeof BAE_IMPORT_OPTIONS !== "undefined" && BAE_IMPORT_OPTIONS ? BAE_IMPORT_OPTIONS : {};
        var doc = typeof BAE_IMPORT_DATA !== "undefined" ? BAE_IMPORT_DATA : null;
        var base = opts.baseFolder ? new Folder(opts.baseFolder) : null;
        if (!doc) {
            var f = opts.inputPath ? new File(opts.inputPath) : File.openDialog("BAE interchange file", "*.json");
            if (!f) {
                return null;
            }
            f.encoding = "UTF-8";
            f.open("r");
            var text = f.read();
            f.close();
            doc = B.parseJSON(text);
            base = base || f.parent;
        }
        base = base || new File($.fileName).parent;
        var result = I.run(doc, {baseFolder: base, quiet: opts.quiet});
        if (!opts.quiet) {
            alert(summary(result));
        }
        return result;
    }

    if (typeof BAE_IMPORT_NO_AUTORUN === "undefined" || !BAE_IMPORT_NO_AUTORUN) {
        global.BAE_IMPORT_RESULT = main();
    }
// $.global: a file loaded with $.evalFile from inside a function (tools/ae/aectl does that) does not
// get the global object as `this`.
}(typeof $ !== "undefined" && $.global ? $.global : this));

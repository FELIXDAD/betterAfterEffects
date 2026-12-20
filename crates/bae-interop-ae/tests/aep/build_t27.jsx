// Run with `tools/ae/aectl run crates/bae-interop-ae/tests/aep/build_t27.jsx`
// (AE 26), then gzip -9 -n t27.aep into this folder.
// Test project T27 for layer styles: every style AE's menu adds (Layer ▸
// Layer Styles; scripts cannot add them, the menu commands can, by id since
// their names are localized) at its defaults; styles with values set; a key,
// an expression; a style turned off; the whole Layer Styles group turned
// off; Blending Options; gradients (Gradient Overlay, Outer Glow); every
// property of every style changed.
(function () {
    var out = new Folder(Folder.temp.fsName + "/bae-aep-fixtures");
    out.create();
    app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES);
    app.newProject();
    var comp = app.project.items.addComp("Styles", 320, 180, 1, 2, 30);
    comp.openInViewer();
    // Menu command ids: Drop Shadow, Inner Shadow, Outer Glow, Inner Glow,
    // Bevel and Emboss, Satin, Color Overlay, Gradient Overlay, Stroke.
    var DROP = 9000, INNER_SHADOW = 9001, OUTER_GLOW = 9002, INNER_GLOW = 9003,
        BEVEL = 9004, SATIN = 9005, COLOR = 9006, GRADIENT = 9007, STROKE = 9008;
    function layer(name, ids) {
        var l = comp.layers.addSolid([0.8, 0.5, 0.2], name, 120, 60, 1, 2);
        for (var c = 1; c <= comp.numLayers; c++) comp.layer(c).selected = false;
        l.selected = true;
        for (var i = 0; i < ids.length; i++) {
            // Looking a command up brings the menus up to date with the
            // selection; without it the command does nothing.
            app.findMenuCommandId("Drop Shadow");
            app.executeCommand(ids[i]);
        }
        l.selected = false;
        return l;
    }
    function style(l, token) {
        return l.property("ADBE Layer Styles").property(token + "/enabled");
    }
    function set(l, token, values) {
        var g = style(l, token);
        for (var k in values) g.property(token + "/" + k).setValue(values[k]);
    }
    layer("defaults", [DROP, INNER_SHADOW, OUTER_GLOW, INNER_GLOW, BEVEL, SATIN, COLOR, GRADIENT, STROKE]);

    var drop = layer("drop shadow", [DROP]);
    set(drop, "dropShadow", {
        mode2: 2, color: [0.2, 0.4, 0.8], opacity: 50, useGlobalAngle: 0,
        localLightingAngle: 45, distance: 12, chokeMatte: 10, blur: 8, noise: 5, layerConceals: 0
    });

    var stroke = layer("stroke keyed", [STROKE]);
    var size = style(stroke, "frameFX").property("frameFX/size");
    size.setValueAtTime(0, 3);
    size.setValueAtTime(1, 10);
    style(stroke, "frameFX").property("frameFX/opacity").expression = "50 + 50 * Math.sin(time)";
    set(stroke, "frameFX", { color: [0, 0.6, 0.3], style: 2 });

    var off = layer("drop shadow off", [DROP, COLOR]);
    set(off, "solidFill", { color: [0.1, 0.2, 0.9], opacity: 70 });
    style(off, "dropShadow").enabled = false;

    var hidden = layer("styles off", [DROP]);
    hidden.property("ADBE Layer Styles").enabled = false;

    var blending = layer("blending", [COLOR]);
    var options = blending.property("ADBE Layer Styles").property("ADBE Blend Options Group");
    options.property("ADBE Global Angle2").setValue(60);
    options.property("ADBE Global Altitude2").setValue(20);
    var advanced = options.property("ADBE Adv Blend Group");
    advanced.property("ADBE Layer Fill Opacity2").setValue(40);
    advanced.property("ADBE R Channel Blend").setValue(0);
    advanced.property("ADBE Blend Interior").setValue(1);

    var gradient = layer("gradients", [OUTER_GLOW, GRADIENT]);
    set(gradient, "gradientFill", { angle: 30, type: 2, reverse: 1, scale: 80, offset: [10, -5], opacity: 90 });
    set(gradient, "outerGlow", { AEColorChoice: 2, blur: 20, chokeMatte: 15 });

    var bevel = layer("bevel satin glow", [INNER_SHADOW, INNER_GLOW, BEVEL, SATIN]);
    set(bevel, "bevelEmboss", {
        bevelStyle: 2, bevelTechnique: 2, strengthRatio: 300, bevelDirection: 2, blur: 9, softness: 3,
        useGlobalAngle: 0, localLightingAngle: 100, localLightingAltitude: 45,
        highlightColor: [1, 1, 0.5], shadowOpacity: 60
    });
    set(bevel, "chromeFX", { invert: 0, distance: 20, color: [0.5, 0, 0.5] });
    set(bevel, "innerGlow", { innerGlowSource: 1, color: [0.9, 0.9, 0.2] });
    set(bevel, "innerShadow", { distance: 7, blur: 4 });

    // Every property of every style (and Blending Options) away from its
    // default: how AE keeps each kind.
    var every = layer("every property", [DROP, INNER_SHADOW, OUTER_GLOW, INNER_GLOW, BEVEL, SATIN, COLOR, GRADIENT, STROKE]);
    function change(g) {
        for (var i = 1; i <= g.numProperties; i++) {
            var p = g.property(i);
            if (p.propertyType !== PropertyType.PROPERTY) {
                change(p);
                continue;
            }
            var t = p.propertyValueType;
            // Pattern Overlay (AE's menu cannot add it) stays hidden: setting
            // its properties fails.
            if (t === PropertyValueType.COLOR) {
                try { p.setValue([0.3, 0.6, 0.9]); } catch (e1) {}
            } else if (t === PropertyValueType.TwoD_SPATIAL || t === PropertyValueType.TwoD) {
                try { p.setValue([7, 9]); } catch (e2) {}
            } else if (t === PropertyValueType.OneD) {
                var v = p.value;
                // Switches (AE takes any number for some of them).
                var toggle = /Channel Blend|Blend Interior|Blend Ranges|useGlobalAngle|layerConceals|invert|reverse|align/
                    .test(p.matchName);
                var tries = toggle ? [1 - v] : [v + 1, v - 1, v + 0.5, 0, 1];
                for (var k = 0; k < tries.length; k++) {
                    var c = tries[k];
                    if ((p.hasMin && c < p.minValue) || (p.hasMax && c > p.maxValue)) continue;
                    try { p.setValue(c); break; } catch (e) {}
                }
            }
        }
    }
    change(every.property("ADBE Layer Styles"));

    app.project.save(new File(out.fsName + "/t27.aep"));
    var names = [];
    for (var n = 1; n <= comp.numLayers; n++) {
        var ls = comp.layer(n).property("ADBE Layer Styles");
        var on = [];
        for (var s = 1; s <= ls.numProperties; s++) {
            var p = ls.property(s);
            if (p.canSetEnabled && p.matchName != "ADBE Blend Options Group") on.push(p.matchName.split("/")[0] + (p.enabled ? "" : "(off)"));
        }
        names.push(comp.layer(n).name + ": " + on.join(" "));
    }
    return names.join("; ");
})();

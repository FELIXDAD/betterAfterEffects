// Discover names, signatures and accessors without running getters or commands.
// The engine is ExtendScript: no globalThis and no Object.getOwnPropertyNames.
(function () {
    var api = {};
    function describe(prefix, object) {
        var name, r = object.reflect;
        for (name in object) {
            api[prefix + "." + name] = "enumerable";
        }
        if (!r) { return; }
        for (var i = 0; i < r.properties.length; i++) {
            var p = r.properties[i];
            api[prefix + "." + p.name + " property"] = [api[prefix + "." + p.name] || null, String(p.type), String(p.dataType)];
        }
        for (i = 0; i < r.methods.length; i++) {
            var m = r.methods[i], f = null;
            try { f = object[m.name]; } catch (e) {}
            api[prefix + "." + m.name + " method"] = typeof f === "function" ? f.length : null;
        }
    }
    var g = $.global;
    describe("global", g);
    for (var name in g) {
        if (name === "app" || name.charAt(0) === "_") { continue; }
        var v = g[name];
        if ((typeof v === "function" || typeof v === "object") && v && v !== g) {
            describe(name, v);
            if (v.prototype) { describe(name + ".prototype", v.prototype); }
        }
    }
    describe("app", app);
    describe("app.project", app.project);
    describe("app.project.items", app.project.items);
    describe("app.project.renderQueue", app.project.renderQueue);
    describe("bae.commands", bae.commands);
    return {api: api, effects: app.effects};
}());

// Discover names, signatures and accessors without running getters or commands.
(function () {
    var api = {};
    function describe(prefix, object) {
        Object.getOwnPropertyNames(object).sort().forEach(function (name) {
            var d = Object.getOwnPropertyDescriptor(object, name);
            var v = d.value;
            var type = "value" in d ? typeof v : "accessor";
            api[prefix + "." + name] = [
                type, type === "function" ? v.length : null,
                !!d.get, !!d.set, !!d.writable, !!d.enumerable, !!d.configurable
            ];
        });
    }
    describe("global", globalThis);
    Object.getOwnPropertyNames(globalThis).forEach(function (name) {
        var v = Object.getOwnPropertyDescriptor(globalThis, name).value;
        if (typeof v === "function" && v.prototype) {
            describe(name, v);
            describe(name + ".prototype", v.prototype);
        } else if (v && typeof v === "object" && v !== globalThis) {
            describe(name, v);
        }
    });
    describe("app.project", app.project);
    describe("app.project.items", app.project.items);
    describe("app.project.renderQueue", app.project.renderQueue);
    describe("bae.commands", bae.commands);
    return {api: api, effects: app.effects};
}());

// The Puppet effect's pins (AE 26.2.1): the effect ▸ arap ▸ Mesh ▸ Mesh 1 ▸ Deform, Overlap or
// Starch ▸ a pin. BAE has a mesh only as the name its pins have (`mesh`), and Density and
// Expansion once for the effect.
(function (g) {
  "use strict";
  var H = __lib.host, group = __lib.group, hide = __lib.hide, Property = g.Property;
  function run(id, params) { return H("invoke", { id: id, params: params }); }
  function set(path, attr, type, value) {
    run("attr.set", { path: path, attr: attr, value: { type: type, value: value } });
  }
  // {legacy, pins: [{path, name, kind, mesh}]}
  function told(effect) { return __lib.cachedRead("puppets", effect, "puppet", { path: effect }); }
  // The meshes a script has added to an effect and given no pin yet.
  var empty = new Map();
  function emptyOf(effect) {
    if (!empty.has(effect)) empty.set(effect, []);
    return empty.get(effect);
  }
  function meshesOf(effect) {
    var names = [];
    told(effect).pins.map(function (p) { return p.mesh; }).concat(emptyOf(effect)).forEach(function (name) {
      if (names.indexOf(name) < 0) names.push(name);
    });
    return names;
  }
  // "Mesh 2", when there is a "Mesh 1".
  function free(title, names) {
    for (var n = 1; names.indexOf(title + " " + n) >= 0; n++);
    return title + " " + n;
  }
  function constant(p, value, more) {
    return Object.defineProperties(__lib.keyless(p), Object.assign({
      value: { get: value }, valueAtTime: { value: value },
      propertyValueType: { value: Array.isArray(value()) ? g.PropertyValueType.TwoD_SPATIAL : g.PropertyValueType.OneD },
    }, more));
  }

  // `pin.position`, `mesh.deform`: the members of `group` in their order by the names AE has for
  // them in every language (null: none).
  function named(group, names) {
    names.forEach(function (name, i) {
      if (name) Object.defineProperty(group, name, { get: function () { return group.property(i + 1); } });
    });
    return group;
  }

  // The number each pin type has in Pin Type, from 1.
  var KINDS = ["position", "starch", "bend", "advanced"];
  // Where a mesh's pins are: the group, its name, the pin's match name, a pin's name, the attributes
  // a new one starts with, and its properties with their attributes and short names.
  var LISTS = [
    ["ADBE FreePin3 PosPins", "Deform", "ADBE FreePin3 PosPin", "Puppet Pin", {}, [
      ["Vtx Offset", "Vertex Offset", null, "vertexOffset"], ["Vtx Index", "Vertex Index", null, "vertexIndex"],
      ["Type", "Pin Type", "pin_type", "pinType"], ["Position", "Position", "position", "position"],
      ["Scale", "Scale", "scale", "scale"], ["Rotation", "Rotation", "rotation", "rotation"],
    ]],
    ["ADBE FreePin3 HghtPins", "Overlap", "ADBE FreePin3 HghtPin", "Overlap", { in_front: 50, extent: 25 }, [
      ["Position", "Position", "position", "position"], ["InFront", "In Front", "in_front", "inFront"],
      ["Extent", "Extent", "extent", "extent"],
    ]],
    ["ADBE FreePin3 StarchPins", "Starch", "ADBE FreePin3 StrchPin", "Starch", { amount: 100, extent: 25 }, [
      ["Position", "Position", "position", "position"], ["Amount", "Amount", "amount", "amount"],
      ["Extent", "Extent", "extent", "extent"],
    ]],
  ];
  // Which of them a pin is in: Starch pins are the Legacy engine's own, the Advanced one has them
  // among the others.
  function listOf(effect, kind) { return kind === "overlap" ? 1 : kind === "starch" && told(effect).legacy ? 2 : 0; }

  function pinGroup(effect, list, pin, parent) {
    var path = pin.path;
    function kind() { return told(effect).pins.filter(function (p) { return p.path === path; })[0].kind; }
    function property(d) {
      var p = new Property(path, d[2] || d[0], d[1], list[2] + " " + d[0], self);
      // (The vertex is the renderer's to find; -1: on no mesh.)
      if (d[0] === "Vtx Offset") return constant(p, function () { return [0, 0]; });
      if (d[0] === "Vtx Index") return constant(p, function () { return pin.placed ? pin.at : -1; });
      if (d[0] === "Type") return constant(p, function () { return KINDS.indexOf(kind()) + 1; }, {
        setValue: { value: function (v) {
          if (!KINDS[v - 1]) g.__refuse("setValue", 1, "Value " + v + " out of range 1 to 4.");
          set(path, "pin_type", "enum", KINDS[v - 1]);
        } },
      });
      if (d[0] === "Scale" || d[0] === "Rotation")
        Object.defineProperty(p, "canSetExpression", { get: function () { return KINDS.indexOf(kind()) > 1; } });
      return p;
    }
    var self = group(pin.name, list[2] + " Atom", parent, function () { return list[5].map(property); }, {
      get propertyType() { return g.PropertyType.NAMED_GROUP; },
      get name() { return H("nameOf", { path: path }); },
      set name(v) { __lib.rename(path, v); },
      remove: function () { run("puppet.delete_pins", { pins: [path] }); },
      moveTo: moveTo,
    });
    hide(self, "_path", path);
    hide(moveTo, "_moves", true);
    named(self, list[5].map(function (d) { return d[3]; }));
    // Among those of its list; the effect has the pins of them all in one row.
    function moveTo(index) {
      var others = parent._children().map(function (p) { return p._path; }), count = others.length;
      if (!(index >= 1 && index <= count) || index % 1 !== 0)
        throw new Error("After Effects error: Can not move this property to index " + index +
          ", because the parent property has only " + count + " child properties.");
      others = others.filter(function (p) { return p !== path; });
      var all = told(effect).pins.map(function (p) { return p.path; }).filter(function (p) { return p !== path; });
      var at = others[index - 1] === undefined ? all.indexOf(others[index - 2]) + 1 : all.indexOf(others[index - 1]);
      run("content.reorder", { prims: [path], index: at });
    }
    return self;
  }

  function pinList(effect, n, mesh, parent) {
    var list = LISTS[n], atom = list[2] + " Atom";
    function pins() {
      return told(effect).pins.filter(function (p) { return p.mesh === mesh() && listOf(effect, p.kind) === n; });
    }
    var self = group(list[1], list[0], parent, function () {
      return pins().map(function (p, i) { return pinGroup(effect, list, Object.assign({ at: i }, p), self); });
    }, {
      canAddProperty: function (name) { return name === atom && (n < 2 || told(effect).legacy); },
      // As AE makes it: at the corner of the layer, on no vertex of the mesh. Such a Deform pin
      // moves nothing.
      addProperty: function (name) {
        if (!self.canAddProperty(name))
          throw new Error("After Effects error: Can not add a property with name \u201c" + name + "\u201d to this PropertyGroup.");
        var all = told(effect).pins, base = ["pin", "overlap", "starch"][n], i = 1;
        while (all.some(function (p) { return p.path === effect + "/" + base + "_" + i; })) i++;
        var path = effect + "/" + base + "_" + i, title = free(list[3], pins().map(function (p) { return p.name; }));
        run("prim.create", { path: path, prim_type: "PuppetPin" });
        set(path, "name", "string", title);
        set(path, "pin_type", "enum", ["position", "overlap", "starch"][n]);
        set(path, "position", "vec2", [0, 0]);
        for (var attr in list[4]) set(path, attr, "float", list[4][attr]);
        if (mesh() !== "Mesh 1") set(path, "mesh", "string", mesh());
        return self._children().filter(function (p) { return p._path === path; })[0];
      },
    });
    return self;
  }

  function meshGroup(effect, title, parent) {
    function name() { return title; }
    // The Legacy engine counts triangles, 35 for each unit of Density; the other number is the
    // unused engine's, as it starts.
    function number(attr, label, matchName, unused, factor) {
      var p = __lib.keyless(new Property(effect, attr, label, "ADBE FreePin3 Mesh " + matchName, self));
      if (unused !== undefined) return constant(p, function () { return unused; }, {
        setValue: { value: function (v) { g.__kept.set(this, label, v); } },
      });
      if (!factor) return p;
      return constant(p, function () { return Math.round(factor * H("sample", { path: effect, attr: attr })); }, {
        setValue: { value: function (v) { this._write(g.__within(this, "setValue", 1, v) / factor); } },
      });
    }
    var self = group(title, "ADBE FreePin3 Mesh Atom", parent, function () {
      var legacy = told(effect).legacy;
      return [
        __lib.valueless(new Property(effect, "param:0007", "Mesh", "ADBE FreePin3 Mesh", self)),
        number("param:0005", "Triangles", "Tri Count", legacy ? undefined : 350, 35),
        number("param:0005", "Density", "Tri Density", legacy ? 10 : undefined),
        number("param:0004", "Expansion", "Expansion"),
      ].concat(LISTS.map(function (_, n) { return pinList(effect, n, name, self); }));
    }, {
      get propertyType() { return g.PropertyType.NAMED_GROUP; },
      get name() { return title; },
      set name(v) {
        v = String(v);
        if (v === "" || v === title) return;
        var all = emptyOf(effect), at = all.indexOf(title);
        if (at >= 0) all[at] = v;
        told(effect).pins.forEach(function (p) { if (p.mesh === title) set(p.path, "mesh", "string", v); });
        title = v;
      },
      remove: function () {
        empty.set(effect, emptyOf(effect).filter(function (n) { return n !== title; }));
        var pins = told(effect).pins.filter(function (p) { return p.mesh === title; });
        if (pins.length) run("puppet.delete_pins", { pins: pins.map(function (p) { return p.path; }) });
      },
    });
    return named(self, ["mesh", "triangles", "density", "expansion", "deform", "overlap", "stiffness"]);
  }

  __lib.puppetGroup = function (effect, parent) {
    var arap = group("arap", "ADBE FreePin3 ARAP Group", parent, function () {
      var meshes = group("Mesh", "ADBE FreePin3 Mesh Group", arap, function () {
        return meshesOf(effect).map(function (name) { return meshGroup(effect, name, meshes); });
      }, {
        canAddProperty: function (name) { return name === "ADBE FreePin3 Mesh Atom"; },
        addProperty: function (name) {
          if (!meshes.canAddProperty(name))
            throw new Error("After Effects error: Can not add a property with name \u201c" + name + "\u201d to this PropertyGroup.");
          var made = free("Mesh", meshesOf(effect));
          emptyOf(effect).push(made);
          return meshGroup(effect, made, meshes);
        },
      });
      return [__lib.valueless(new Property(effect, "param:0006", "Auto-traced Shapes", "ADBE FreePin3 Outlines", arap)), meshes];
    }, __lib.namedGroup);
    Object.defineProperty(parent, "arap", { get: function () { return arap; } });
    return named(arap, ["autoTracedShapes", "mesh"]);
  };
})(globalThis);

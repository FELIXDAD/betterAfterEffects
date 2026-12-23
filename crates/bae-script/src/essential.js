// Essential Graphics (AE 26.2.1): what a comp publishes, and the Essential
// Properties of the layers that show it.
(function (g) {
  "use strict";
  var H = __lib.host;
  function run(id, params) { return H("invoke", { id: id, params: params }); }
  function layerOf(path) { return /^.*\/layers\/[^\/]+/.exec(path)[0]; }
  function list(comp) { return H("essentials", { comp: comp }); }
  // Adds what `owner` stands for to the comp's list; AE puts new ones first.
  function add(owner, method, args, name) {
    var comp = args[0];
    if (args.length < (name === undefined ? 1 : 2))
      throw new Error("After Effects error: Unable to call \u201c" + method + "\u201d because the call requires " +
        (name === undefined ? "1 parameter." : "2 parameters."));
    if (!(comp instanceof g.CompItem))
      throw new Error("After Effects error: Unable to call \u201c" + method + "\u201d because of parameter 1. " + comp + " is not of the correct type.");
    var params = { path: owner._p, attr: owner._a || "source", comp: comp._p };
    var can = (owner instanceof g.Layer || owner instanceof g.Property) && H("canPublish", params);
    if (method === "canAddToMotionGraphicsTemplate") return !!can;
    if (!can) return;
    params.index = 0;
    // "S Opacity"; footage has the layer's own name.
    params.name = name !== undefined ? String(name) : owner._a ? H("nameOf", { path: layerOf(owner._p) }) + " " + owner.name : owner.name;
    run("essential.add", params);
    return true;
  }
  [g.Property, g.PropertyGroup, g.Layer].forEach(function (cls) {
    Object.assign(cls.prototype, {
      canAddToMotionGraphicsTemplate: function () { return add(this, "canAddToMotionGraphicsTemplate", arguments); },
      addToMotionGraphicsTemplate: function () { return add(this, "addToMotionGraphicsTemplate", arguments); },
      addToMotionGraphicsTemplateAs: function (comp, name) {
        return add(this, "addToMotionGraphicsTemplateAs", arguments, name === undefined ? "" : name);
      }
    });
  });

  var comp = g.CompItem.prototype;
  Object.defineProperties(comp, {
    motionGraphicsTemplateName: {
      configurable: true, enumerable: true,
      get: function () { return list(this._p).name || (g.app.isoLanguage === "zh_CN" ? "未命名" : "Untitled"); },
      set: function (v) { run("attr.set", { path: this._p, attr: "essential_name", value: { type: "string", value: String(v) } }); }
    },
    motionGraphicsTemplateControllerCount: {
      configurable: true, enumerable: true, get: function () { return list(this._p).entries.length; }
    }
  });
  comp.getMotionGraphicsTemplateControllerName = function (i) {
    var entry = list(this._p).entries[i - 1];
    return entry && entry.name;
  };
  comp.setMotionGraphicsControllerName = function (i, name) {
    var entry = list(this._p).entries[i - 1];
    if (entry) run("essential.rename", { path: entry.path, name: String(name) });
  };
  comp.openInEssentialGraphics = function () {
    this.openInViewer();
    g.app.executeCommand(g.app.findMenuCommandId("Open in Essential Graphics"));
  };

  // A pre-comp layer's values for what its comp publishes.
  function entries(layer) {
    var i = layer._i();
    return i.kind === "pre_comp" && i.source ? list(i.source).entries : [];
  }
  // What `e` publishes, as its own layer lists it.
  function source(e) {
    var layer = g.app.project.layerByPath(layerOf(e.target)), found = null;
    if (e.attr === "source") return layer;
    (function look(among) {
      among.forEach(function (p) {
        if (found) return;
        if (p._children) {
          if (p._m !== "ADBE Layer Overrides" || e.attr.indexOf("essential:") === 0) look(p._children());
        } else if (p._p === e.target && p._a === e.attr) found = p;
      });
    })(layer._groups());
    return found;
  }
  __lib.essentialGroup = function (layer) {
    var group = __lib.group("Essential Properties", "ADBE Layer Overrides", layer, function () {
      return entries(layer).map(function (e) {
        var from = source(e), match = e.attr === "source" ? "ADBE Layer Source Alternate" : from ? from._m : "";
        var p = new g.Property(layer._p, "essential:" + e.id, e.name, match === "ADBE Text Document" ? "ADBE EP Text Document" : match, group);
        Object.defineProperties(p, { _essential: { value: e }, _from: { value: from } });
        return p;
      });
    }, __lib.namedGroup);
    return group;
  };
  Object.defineProperty(g.AVLayer.prototype, "essentialProperty", {
    configurable: true, get: function () { return __lib.essentialGroup(this); }
  });
  function media(p) { return !!p._essential && p._essential.attr === "source"; }
  Object.defineProperties(g.Property.prototype, {
    // The layer of published media, else the property itself.
    essentialPropertySource: { configurable: true, get: function () { return this._from || null; } },
    canSetAlternateSource: { configurable: true, get: function () { return media(this); } },
    alternateSource: {
      configurable: true,
      get: function () { return media(this) ? __lib.item(H("alternateSource", { layer: this._p, attr: this._a })) : null; }
    }
  });
  g.Property.prototype.setAlternateSource = function (source) {
    if (!media(this)) throw new Error("After Effects error: Unable to replace the media of this layer.");
    if (!(source instanceof g.Item))
      throw new Error("After Effects error: Unable to call \u201csetAlternateSource\u201d because of parameter 1. " + source + " is not of the correct type.");
    run("essential.replace_media", { layer: this._p, attr: this._a, item: source._p });
  };
})(globalThis);

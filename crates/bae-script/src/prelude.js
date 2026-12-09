// BAE scripting: the After Effects scripting object model (app, Project, items,
// layers, properties) over one host function, `__host(method, json) -> json`.
// Collections are read once per host generation. Every project change is a
// registered BAE command run in the script's undo step. Indices are 1-based and
// times are seconds of comp time, as in AE. Written from the public AE scripting
// guide's object and method names; no Adobe code.
(function (g) {
  "use strict";
  // The native engine passes values as they are (`__hostValue`); QuickJS
  // through JSON text.
  var H = typeof __hostValue === "function"
    ? function (method, args) { return __hostValue(method, args === undefined ? null : args); }
    : function (method, args) {
      return JSON.parse(__host(method, JSON.stringify(args === undefined ? null : args)));
    };
  var version = -1, snapshot;
  function reads() {
    var current = __generation();
    if (version !== current) {
      version = current;
      snapshot = {
        items: new Map(), layers: new Map(), layerRows: new Map(), properties: new Map(),
        folders: new Map(), itemRows: new Map(), effects: new Map(), effectInfo: new Map(),
        masks: new Map(), markers: new Map()
      };
    }
    return snapshot;
  }
  function projectItems() {
    var cache = reads();
    if (!cache.project) {
      cache.project = H("items");
      for (var r = 0; r < cache.project.length; r++) {
        var row = cache.project[r];
        cache.itemRows.set(row.path, row);
        var parent = row.parent || "/";
        if (!cache.folders.has(parent)) cache.folders.set(parent, []);
        cache.folders.get(parent).push(row);
      }
    }
    return cache.project;
  }
  function folderItems(path) {
    projectItems();
    return snapshot.folders.get(path) || [];
  }
  function itemInfo(path) {
    var cache = reads();
    if (!cache.items.has(path)) {
      var info = H("item", { path: path });
      cache.items.set(path, info);
      if (info.layers) info.layers.forEach(function (row, i) {
        row.index = i + 1;
        cache.layerRows.set(row.path, row);
      });
    }
    return cache.items.get(path);
  }
  function layerInfo(path) {
    var layers = reads().layers;
    if (!layers.has(path)) layers.set(path, H("layer", { path: path }));
    return layers.get(path);
  }
  function layerRow(path) {
    var rows = reads().layerRows;
    if (!rows.has(path)) itemInfo(layerInfo(path).comp);
    return rows.get(path);
  }
  function propInfo(p) {
    var props = reads().properties;
    if (!props.has(p._p)) props.set(p._p, new Map());
    var attrs = props.get(p._p);
    if (!attrs.has(p._a)) attrs.set(p._a, H("prop", { path: p._p, attr: p._a }));
    return attrs.get(p._a);
  }
  function cachedRead(map, key, method, args) {
    var cache = reads()[map];
    if (!cache.has(key)) cache.set(key, H(method, args));
    return cache.get(key);
  }
  function layerEffects(layer) { return cachedRead("effects", layer, "effects", { layer: layer }); }
  function effectInfo(path) { return cachedRead("effectInfo", path, "effect", { path: path }); }
  function layerMasks(layer) { return cachedRead("masks", layer, "masks", { layer: layer }); }
  function selection() {
    var cache = reads();
    if (!cache.selected) cache.selected = new Set(H("context").selected);
    return cache.selected;
  }
  // The properties selected in the Timeline, as [path, attr] pairs.
  function selectedProps() {
    var cache = reads();
    if (!cache.selectedProps) cache.selectedProps = H("context").selectedProps;
    return cache.selectedProps;
  }
  // The layer a property's prim belongs to (the layer itself, or one of its
  // effects, masks or contents).
  function layerOf(path) {
    var m = /^.*?\/layers\/[^\/]+/.exec(path);
    return m ? m[0] : null;
  }
  // A selected property as the object its layer's property tree holds.
  function propertyAt(layer, path, attr) {
    var queue = [layer];
    while (queue.length) {
      var gr = queue.shift();
      for (var i = 1; i <= gr.numProperties; i++) {
        var c = gr.property(i);
        if (c instanceof Property) {
          if (c._p === path && c._a === attr) return c;
        } else if (c) {
          queue.push(c);
        }
      }
    }
    return new Property(path, attr, attr, attr, null);
  }
  // `comp.selectedProperties` / `layer.selectedProperties`: those of layers
  // `keep` accepts, in selection order.
  function selectedProperties(keep) {
    var out = [];
    selectedProps().forEach(function (pa) {
      var layer = layerOf(pa[0]);
      if (layer && keep(layer)) out.push(propertyAt(mkLayer(layer), pa[0], pa[1]));
    });
    return out;
  }
  var hide = function (obj, key, value) {
    Object.defineProperty(obj, key, { value: value, enumerable: false, writable: true });
  };
  var unsupported = function (what) {
    throw new Error(what + " is not supported by BAE scripting yet");
  };
  var text = function (args) {
    var out = [];
    for (var i = 0; i < args.length; i++) out.push(String(args[i]));
    return out.join(" ");
  };

  // ---- values ---------------------------------------------------------------

  function TextDocument(t) {
    if (!(this instanceof TextDocument)) return new TextDocument(t);
    this.text = t === undefined ? "" : String(t);
  }
  TextDocument.prototype.toString = function () { return this.text; };
  TextDocument.prototype.resetCharStyle = function () {};
  TextDocument.prototype.resetParagraphStyle = function () {};
  function Shape() {
    this.vertices = [];
    this.inTangents = [];
    this.outTangents = [];
    this.closed = false;
  }
  function KeyframeEase(speed, influence) {
    if (!Number.isFinite(speed) || !Number.isFinite(influence) || influence < 0.1 || influence > 100)
      throw new RangeError("invalid keyframe speed or influence");
    this.speed = speed;
    this.influence = influence;
  }
  function MarkerValue(comment, chapter, url, frameTarget, cuePointName) {
    this.comment = String(comment || "");
    this.chapter = String(chapter || "");
    this.url = String(url || "");
    this.frameTarget = String(frameTarget || "");
    this.cuePointName = String(cuePointName || "");
    this.duration = 0;
    this.label = 0;
    this.protectedRegion = false;
  }
  var fromHost = function (v) {
    if (v && Array.isArray(v.vertices)) return Object.assign(new Shape(), v);
    if (v && typeof v === "object" && !Array.isArray(v) && typeof v.text === "string") {
      var d = new TextDocument(v.text);
      for (var k in v) if (k !== "text") d[k] = v[k];
      return d;
    }
    return v;
  };
  var toHost = function (v) {
    if (v instanceof Layer || v instanceof Item) return v._p;
    if (v instanceof TextDocument) {
      var o = {};
      for (var k in v) if (Object.prototype.hasOwnProperty.call(v, k)) o[k] = v[k];
      return o;
    }
    return v === undefined ? null : v;
  };

  // ---- collections (1-based, like AE) ---------------------------------------

  // `list()` returns the current members; `extra` adds methods.
  var collection = function (list, make, extra) {
    var base = { get length() { return list().length; } };
    for (var k in extra) Object.defineProperty(base, k, Object.getOwnPropertyDescriptor(extra, k));
    return __lib.indexed(base, function (i) {
      var items = list();
      if (i < 1 || i > items.length) return undefined;
      return make(items[i - 1]);
    });
  };

  // ---- project items --------------------------------------------------------

  var TYPE_NAMES = { comp: "Composition", folder: "Folder", footage: "Footage" };

  var mkItem = function (path, type) {
    if (path === null || path === undefined) return null;
    if (!type) type = (reads().itemRows.get(path) || itemInfo(path)).type;
    if (type === "comp") return new CompItem(path);
    if (type === "folder") return new FolderItem(path);
    return new FootageItem(path);
  };

  function itemFromRow(row) { return mkItem(row.path, row.type); }

  function Item(path) { hide(this, "_p", path); }
  Item.prototype = {
    constructor: Item,
    _i: function () {
      if (this._p === "/") return { type: "folder", name: "Root", parent: null, items: folderItems("/") };
      return itemInfo(this._p);
    },
    get id() { return this._p; },
    get name() { return (reads().itemRows.get(this._p) || this._i()).name; },
    set name(v) {
      if (this instanceof CompItem) H("setComp", { path: this._p, field: "name", value: String(v) });
      else H("rename", { path: this._p, name: String(v) });
    },
    get typeName() { return TYPE_NAMES[(reads().itemRows.get(this._p) || this._i()).type]; },
    get parentFolder() {
      var p = (reads().itemRows.get(this._p) || this._i()).parent;
      return p ? new FolderItem(p) : g.app.project.rootFolder;
    },
    get selected() { return false; },
    set selected(v) {},
    get comment() { return ""; },
    set comment(v) {},
    remove: function () { H("deleteItem", { path: this._p }); },
    toJSON: function () { return { item: this._p, name: this.name }; },
    toString: function () { return "[object " + this.constructor.name + "]"; },
  };

  function FolderItem(path) { Item.call(this, path); }
  FolderItem.prototype = Object.create(Item.prototype, {
    constructor: { value: FolderItem },
    items: {
      get: function () {
        var self = this;
        return collection(function () { return folderItems(self._p); }, itemFromRow, {
          addComp: function (n, w, h, pa, d, fr) {
            return g.app.project.items.addComp(n, w, h, pa, d, fr, self._p === "/" ? null : self._p);
          },
          addFolder: function (n) {
            return g.app.project.items.addFolder(n, self._p === "/" ? null : self._p);
          },
        });
      },
    },
    numItems: { get: function () { return this.items.length; } },
    item: { value: function (i) { return this.items[i]; } },
  });

  function AVItem(path) { Item.call(this, path); }
  AVItem.prototype = Object.create(Item.prototype, {
    constructor: { value: AVItem },
    width: { get: function () { return this._i().width; } },
    height: { get: function () { return this._i().height; } },
    pixelAspect: { get: function () { return this._i().pixelAspect; } },
    duration: { get: function () { return this._i().duration; } },
    frameRate: { get: function () { return this._i().frameRate; } },
    frameDuration: { get: function () { var r = this._i().frameRate; return r > 0 ? 1 / r : 0; } },
    hasVideo: { get: function () { return true; } },
  });

  function FootageItem(path) { AVItem.call(this, path); }
  FootageItem.prototype = Object.create(AVItem.prototype, {
    constructor: { value: FootageItem },
    file: { get: function () { var f = this._i().file; return f ? new g.File(f) : null; } },
    mainSource: {
      get: function () {
        var i = this._i();
        return { color: i.color && i.color.slice(), isStill: i.duration === 0, file: this.file };
      },
    },
  });

  // The Composition viewer a comp opens in (BAE has one per comp tab).
  function Viewer(type) { hide(this, "_type", type); }
  Viewer.prototype = {
    constructor: Viewer,
    get type() { return this._type; },
    get active() { return true; },
    get maximized() { return false; },
    setActive: function () { return true; },
  };
  function CompItem(path) { AVItem.call(this, path); }
  var compSetter = function (field) {
    return function (v) { H("setComp", { path: this._p, field: field, value: v }); };
  };
  CompItem.prototype = Object.create(AVItem.prototype, {
    constructor: { value: CompItem },
    width: { get: function () { return this._i().width; }, set: compSetter("width") },
    height: { get: function () { return this._i().height; }, set: compSetter("height") },
    pixelAspect: { get: function () { return this._i().pixelAspect; }, set: compSetter("pixelAspect") },
    duration: { get: function () { return this._i().duration; }, set: compSetter("duration") },
    frameRate: { get: function () { return this._i().frameRate; }, set: compSetter("frameRate") },
    frameDuration: { get: function () { return this._i().frameDuration; } },
    bgColor: { get: function () { return this._i().bgColor.slice(); }, set: compSetter("bgColor") },
    workAreaStart: { get: function () { return this._i().workAreaStart; } },
    workAreaDuration: { get: function () { return this._i().workAreaDuration; } },
    displayStartTime: { get: function () { return this._i().displayStartTime; } },
    time: {
      get: function () { return H("compTime", { path: this._p }); },
      set: function (v) { H("setComp", { path: this._p, field: "time", value: Number(v) }); },
    },
    numLayers: { get: function () { return this._i().layers.length; } },
    layers: {
      get: function () {
        var comp = this;
        var add = function (args) {
          args.comp = comp._p;
          return mkLayer(H("addLayer", args));
        };
        return collection(function () { return comp._i().layers; }, layerFromRow, {
          addSolid: function (color, name, w, h, pa, d) {
            return add({ kind: "solid", color: color, name: name, width: w, height: h, pixelAspect: pa, duration: d });
          },
          addText: function (t) {
            var layer = add({ kind: "text", text: t === undefined ? undefined : String(t) });
            if (t instanceof TextDocument) layer.text.sourceText.setValue(t);
            return layer;
          },
          addBoxText: function (size, t) { return this.addText(t); },
          addNull: function (d) { return add({ kind: "null", duration: d }); },
          addShape: function () { return add({ kind: "shape" }); },
          addCamera: function (name) { return add({ kind: "camera", name: name }); },
          addLight: function (name) { return add({ kind: "light", name: name }); },
          add: function (item, d) {
            var type = (reads().itemRows.get(item._p) || itemInfo(item._p)).type;
            return add({ kind: type === "comp" ? "pre_comp" : "footage", source: item._p, duration: d });
          },
          byName: function (n) { return comp.layer(n); },
          precompose: function (indices, name, moveAllAttributes) {
            var rows = comp._i().layers;
            var layers = indices.map(function (i) {
              if (!Number.isInteger(i) || !rows[i - 1]) throw new RangeError("invalid layer index");
              return rows[i - 1].path;
            });
            return new CompItem(H("invoke", { id: "layer.precompose", params: {
              layers: layers, name: name, mode: moveAllAttributes === false ? "leave" : "move"
            } }).comp);
          },
        });
      },
    },
    layer: {
      value: function (which) {
        var rows = this._i().layers;
        var row = typeof which === "number" ? rows[which - 1] :
          rows.find(function (r) { return r.name === String(which); });
        return row ? layerFromRow(row) : null;
      },
    },
    selectedLayers: {
      get: function () {
        var comp = this._p;
        return Array.from(selection()).filter(function (p) {
          return layerInfo(p).comp === comp;
        }).map(function (p) { return mkLayer(p); });
      },
    },
    selectedProperties: {
      get: function () {
        var comp = this._p;
        return selectedProperties(function (layer) { return layerInfo(layer).comp === comp; });
      },
    },
    openInViewer: {
      value: function () {
        H("openComp", { path: this._p });
        return new Viewer(g.ViewerType.VIEWER_COMPOSITION);
      },
    },
    markerProperty: { get: function () { return markerProperty(this); } },
  });

  // ---- properties -----------------------------------------------------------

  // A property: `attr` on the prim at `path`.
  function Property(path, attr, name, matchName, parent) {
    hide(this, "_p", path);
    hide(this, "_a", attr);
    hide(this, "_n", name);
    hide(this, "_m", matchName || name);
    hide(this, "_parent", parent || null);
  }
  var keyTimes = function (p) { return propInfo(p).keys; };
  Property.prototype = {
    constructor: Property,
    get name() { return this._n; },
    get matchName() { return this._m; },
    get parentProperty() { return this._parent; },
    get propertyType() { return g.PropertyType.PROPERTY; },
    get isModified() { return true; },
    get canVaryOverTime() { return true; },
    get canSetExpression() { return true; },
    get enabled() { return true; },
    get value() { return fromHost(H("sample", { path: this._p, attr: this._a })); },
    valueAtTime: function (t, preExpression) { return fromHost(H("sample", { path: this._p, attr: this._a, time: t, preExpression: !!preExpression })); },
    setValue: function (v) { H("set", { path: this._p, attr: this._a, value: toHost(v) }); },
    setValueAtTime: function (t, v) {
      H("set", { path: this._p, attr: this._a, value: toHost(v), time: t, key: true });
    },
    setValuesAtTimes: function (times, values) {
      if (times.length !== values.length) throw new RangeError("expected one value per time");
      for (var i = 0; i < times.length; i++) this.setValueAtTime(times[i], values[i]);
    },
    setValueAtKey: function (i, v) { this.setValueAtTime(this.keyTime(i), v); },
    get numKeys() { return keyTimes(this).length; },
    get isTimeVarying() { return keyTimes(this).length > 0 || this.expressionEnabled; },
    keyTime: function (i) {
      var k = keyTimes(this)[i - 1];
      if (!k) throw new RangeError("keyframe index " + i + " is out of range");
      return k.time;
    },
    keyValue: function (i) {
      var k = keyTimes(this)[i - 1];
      if (!k) throw new RangeError("keyframe index " + i + " is out of range");
      return fromHost(k.value !== null && typeof k.value === "object" ? JSON.parse(JSON.stringify(k.value)) : k.value);
    },
    addKey: function (t) { return H("addKey", { path: this._p, attr: this._a, time: t }); },
    removeKey: function (i) { H("removeKey", { path: this._p, attr: this._a, index: i }); },
    nearestKeyIndex: function (t) {
      var keys = keyTimes(this), best = 0, dist = Infinity;
      for (var i = 0; i < keys.length; i++) {
        var d = Math.abs(keys[i].time - t);
        if (d < dist) { dist = d; best = i + 1; }
      }
      return best;
    },
    setInterpolationTypeAtKey: function (i, inType, outType) {
      var name = function (t) {
        if (!INTERP[t]) throw new RangeError("invalid keyframe interpolation");
        return INTERP[t];
      };
      H("setInterpolation", {
        path: this._p, attr: this._a, index: i,
        in: name(inType), out: name(outType === undefined ? inType : outType),
      });
    },
    get selected() { return propInfo(this).selected; },
    set selected(v) { H("selectProp", { path: this._p, attr: this._a, value: !!v }); },
    get selectedKeys() {
      var out = [];
      keyTimes(this).forEach(function (k, i) { if (k.selected) out.push(i + 1); });
      return out;
    },
    keySelected: function (i) { return keyData(this, i).selected; },
    setSelectedAtKey: function (i, on) {
      H("selectKey", { path: this._p, attr: this._a, index: i, value: !!on });
    },
    get expression() { return propInfo(this).expression; },
    set expression(src) {
      H("setExpression", { path: this._p, attr: this._a, source: String(src), enabled: true });
    },
    get expressionEnabled() { return propInfo(this).expressionEnabled; },
    set expressionEnabled(on) {
      H("setExpression", { path: this._p, attr: this._a, source: this.expression, enabled: !!on });
    },
    get expressionError() { return ""; },
    toJSON: function () { return { property: this._n, value: this.value }; },
  };

  var KeyframeInterpolationType = { LINEAR: 6612, BEZIER: 6613, HOLD: 6614 };
  var INTERP = {};
  INTERP[6612] = "linear";
  INTERP[6613] = "bezier";
  INTERP[6614] = "hold";

  function keyData(p, i) {
    var k = keyTimes(p)[i - 1];
    if (!k) throw new RangeError("invalid keyframe index");
    return k;
  }
  function editKey(p, i, fields) {
    H("editKey", { path: p._p, attr: p._a, index: i, fields: fields });
  }
  ["In", "Out"].forEach(function (side) {
    var field = side.toLowerCase();
    Property.prototype["key" + side + "InterpolationType"] = function (i) {
      return KeyframeInterpolationType[keyData(this, i)["interp_" + field].toUpperCase()];
    };
    Property.prototype["key" + side + "TemporalEase"] = function (i) {
      var k = keyData(this, i), e = k["ease_" + field];
      if (e.length) return e.map(function (v) { return new KeyframeEase(v.speed, v.influence); });
      return Array.from({length: k.dimensions}, function () { return new KeyframeEase(0, 100 / 3); });
    };
  });
  // AE's keyframe options: keyTemporalContinuous(i) / setTemporalContinuousAtKey(i, on) …
  [["TemporalContinuous", "temporal_continuous", "continuous"],
   ["TemporalAutoBezier", "temporal_auto_bezier", "auto_bezier"],
   ["SpatialContinuous", "spatial_continuous", "spatial_continuous"],
   ["SpatialAutoBezier", "spatial_auto_bezier", "spatial_auto_bezier"],
   ["Roving", "roving", "roving"]].forEach(function (o) {
    Property.prototype["key" + o[0]] = function (i) { return keyData(this, i)[o[1]]; };
    Property.prototype["set" + o[0] + "AtKey"] = function (i, on) {
      var fields = {};
      fields[o[2]] = !!on;
      editKey(this, i, fields);
    };
  });
  // Spatial tangents have as many dimensions as the value.
  ["In", "Out"].forEach(function (side) {
    Property.prototype["key" + side + "SpatialTangent"] = function (i) {
      var k = keyData(this, i), t = k["spatial_" + side.toLowerCase()] || [0, 0, 0];
      return t.slice(0, k.value.length);
    };
  });
  Property.prototype.setSpatialTangentsAtKey = function (i, inTangent, outTangent) {
    var pad = function (t) { return [Number(t[0]) || 0, Number(t[1]) || 0, Number(t[2]) || 0]; };
    keyData(this, i);
    editKey(this, i, { spatial_in: pad(inTangent), spatial_out: pad(outTangent === undefined ? inTangent : outTangent) });
  };
  Property.prototype.keyLabel = function (i) { return keyData(this, i).label; };
  Property.prototype.setLabelAtKey = function (i, label) { editKey(this, i, { label: Number(label) }); };
  Property.prototype.isInterpolationTypeValid = function (type) {
    if (!INTERP[type]) throw new RangeError("invalid keyframe interpolation");
    return type === KeyframeInterpolationType.HOLD || propInfo(this).interpolates;
  };
  Object.defineProperty(Property.prototype, "propertyValueType", {
    get: function () { return g.PropertyValueType[propInfo(this).valueType]; },
  });
  Object.defineProperty(Property.prototype, "isSpatial", {
    get: function () { return propInfo(this).spatial; },
  });
  // `position.dimensionsSeparated` (AE: on the Position property).
  Object.defineProperty(Property.prototype, "dimensionsSeparated", {
    get: function () {
      return this._a === "transform:position" &&
        fromHost(H("sample", { path: this._p, attr: "transform:separate_dimensions" })) === true;
    },
    set: function (v) {
      if (this._a !== "transform:position") throw new Error("only Position can separate dimensions");
      H("invoke", { id: "transform.separate_dimensions", params: { layers: [this._p], separated: !!v } });
    },
  });
  Property.prototype.setTemporalEaseAtKey = function (i, incoming, outgoing) {
    var dims = keyData(this, i).dimensions;
    outgoing = outgoing === undefined ? incoming : outgoing;
    if (incoming.length !== dims || outgoing.length !== dims) throw new RangeError("invalid number of ease dimensions");
    editKey(this, i, { ease_in: incoming, ease_out: outgoing, interp_in: "bezier", interp_out: "bezier" });
  };
  function markerProperty(owner) {
    var p = Object.create(Property.prototype);
    Property.call(p, owner._p, "marker", "Marker", "ADBE Marker", owner);
    function rows() { return cachedRead("markers", owner._p, "markers", { path: owner._p }); }
    function at(i) {
      var row = rows()[i - 1];
      if (!row) throw new RangeError("invalid marker index");
      return row;
    }
    Object.defineProperty(p, "numKeys", {get: function () { return rows().length; }});
    p.keyTime = function (i) { return at(i).time; };
    p.keyValue = function (i) { return Object.assign(new MarkerValue(), at(i).value); };
    p.setValueAtTime = function (t, v) { H("setMarker", {path: owner._p, time: t, value: v}); };
    p.setValueAtKey = function (i, v) { p.setValueAtTime(p.keyTime(i), v); };
    p.removeKey = function (i) { H("invoke", {id: "marker.delete", params: {markers: [at(i).path]}}); };
    p.nearestKeyIndex = function (t) {
      var best = 0, dist = Infinity;
      rows().forEach(function (r, i) {
        var d = Math.abs(t - r.time);
        if (d < dist) { dist = d; best = i + 1; }
      });
      return best;
    };
    return p;
  }

  // A property group that can be called like a function, as in AE
  // (`layer.effect("Blur")("Blurriness")`). `children()` returns its members.
  var group = function (name, matchName, parent, children, extra) {
    var f = function (which) { return f.property(which); };
    delete f.name;
    delete f.length;
    Object.setPrototypeOf(f, PropertyGroup.prototype);
    hide(f, "_n", name);
    hide(f, "_m", matchName);
    hide(f, "_parent", parent || null);
    hide(f, "_children", children);
    if (extra) {
      for (var k in extra) Object.defineProperty(f, k, Object.getOwnPropertyDescriptor(extra, k));
    }
    return f;
  };

  // AE's classes are global constructors scripts test with instanceof.
  function PropertyGroup() {}
  PropertyGroup.prototype = {
    constructor: PropertyGroup,
    get name() { return this._n; },
    get matchName() { return this._m; },
    get parentProperty() { return this._parent; },
    get propertyType() { return g.PropertyType.INDEXED_GROUP; },
    get numProperties() { return this._children().length; },
    property: function (which) {
      var list = this._children();
      if (typeof which === "number") return list[which - 1] || null;
      var key = String(which).toLowerCase();
      for (var i = 0; i < list.length; i++) {
        var c = list[i];
        if (c.name.toLowerCase() === key || String(c.matchName).toLowerCase() === key ||
            (c._alias && c._alias.indexOf(key) >= 0)) return c;
      }
      return null;
    },
    canAddProperty: function () { return false; },
    addProperty: function () { unsupported("addProperty on " + this._n); },
  };

  // name, matchName, attr, attribute shortcut, aliases
  var TRANSFORM = [
    ["Anchor Point", "ADBE Anchor Point", "transform:anchor_point", "anchorPoint"],
    ["Position", "ADBE Position", "transform:position", "position"],
    ["X Position", "ADBE Position_0", "transform:position_x", "xPosition"],
    ["Y Position", "ADBE Position_1", "transform:position_y", "yPosition"],
    ["Z Position", "ADBE Position_2", "transform:position_z", "zPosition"],
    ["Scale", "ADBE Scale", "transform:scale", "scale"],
    ["Orientation", "ADBE Orientation", "transform:orientation", "orientation"],
    ["X Rotation", "ADBE Rotate X", "transform:rotation_x", "xRotation"],
    ["Y Rotation", "ADBE Rotate Y", "transform:rotation_y", "yRotation"],
    ["Rotation", "ADBE Rotate Z", "transform:rotation", "rotation", ["z rotation", "zrotation"]],
    ["Opacity", "ADBE Opacity", "transform:opacity", "opacity"],
    ["Point of Interest", "ADBE Point of Interest", "transform:point_of_interest", "pointOfInterest"],
  ];

  var transformGroup = function (layer) {
    var g0 = group("Transform", "ADBE Transform Group", layer, function () {
      return TRANSFORM.map(function (d) {
        var p = new Property(layer._p, d[2], d[0], d[1], g0);
        hide(p, "_alias", [d[3].toLowerCase()].concat(d[4] || []));
        return p;
      });
    });
    TRANSFORM.forEach(function (d) {
      Object.defineProperty(g0, d[3], {
        get: function () { return new Property(layer._p, d[2], d[0], d[1], g0); },
      });
    });
    return g0;
  };

  var effectGroup = function (layer, e) {
    var eg = group(e.name, e.matchName, null, function () {
      return effectInfo(e.path).params.map(function (p) {
        return new Property(e.path, p.attr, p.name, p.matchName, eg);
      });
    }, {
      get enabled() { return effectInfo(e.path).enabled; },
      set enabled(v) { H("setEffectEnabled", { path: e.path, value: !!v }); },
      get active() { return this.enabled; },
      get propertyType() { return g.PropertyType.NAMED_GROUP; },
      remove: function () { H("removeEffect", { path: e.path }); },
    });
    return eg;
  };

  var effectsGroup = function (layer) {
    var eg = group("Effects", "ADBE Effect Parade", layer, function () {
      return layerEffects(layer._p).map(function (e) { return effectGroup(layer, e); });
    }, {
      canAddProperty: function () { return true; },
      addProperty: function (matchName) {
        var path = H("applyEffect", { layer: layer._p, matchName: String(matchName) });
        var e = layerEffects(layer._p).filter(function (x) { return x.path === path; })[0];
        return effectGroup(layer, e);
      },
    });
    return eg;
  };

  var MASK_PROPS = [
    ["Mask Path", "ADBE Mask Shape", "path", "maskPath"],
    ["Mask Feather", "ADBE Mask Feather", "feather", "maskFeather"],
    ["Mask Opacity", "ADBE Mask Opacity", "opacity", "maskOpacity"],
    ["Mask Expansion", "ADBE Mask Offset", "expansion", "maskExpansion"],
  ];

  function MaskPropertyGroup() {}
  MaskPropertyGroup.prototype = Object.create(PropertyGroup.prototype, {
    constructor: { value: MaskPropertyGroup },
  });

  var masksGroup = function (layer) {
    function member(m) {
        var mg = group(m.name, "ADBE Mask Atom", masks, function () {
          return MASK_PROPS.map(function (d) { return new Property(m.path, d[2], d[0], d[1], mg); });
        });
        Object.setPrototypeOf(mg, MaskPropertyGroup.prototype);
        MASK_PROPS.forEach(function (d) {
          Object.defineProperty(mg, d[3], { get: function () { return new Property(m.path, d[2], d[0], d[1], mg); } });
        });
        return mg;
    }
    var masks = group("Masks", "ADBE Mask Parade", layer, function () {
      return layerMasks(layer._p).map(member);
    }, {
      canAddProperty: function (name) { return name === "ADBE Mask Atom" || name === "Mask"; },
      addProperty: function (name) {
        if (!masks.canAddProperty(name)) throw new Error("unknown mask type " + name);
        var path = H("invoke", {id: "mask.create", params: {layer: layer._p, kind: "rect"} }).mask;
        return member(layerMasks(layer._p).find(function (m) { return m.path === path; }));
      }
    });
    return masks;
  };

  var textGroup = function (layer) {
    var tg = group("Text", "ADBE Text Properties", layer, function () {
      return [new Property(layer._p, "text:source", "Source Text", "ADBE Text Document", tg)];
    });
    Object.defineProperty(tg, "sourceText", {
      get: function () { return new Property(layer._p, "text:source", "Source Text", "ADBE Text Document", tg); },
    });
    return tg;
  };

  // ---- layers ---------------------------------------------------------------

  function layerFromRow(row) { return mkLayer(row.path, row.kind); }
  var mkLayer = function (path, kind) {
    if (path === null || path === undefined) return null;
    if (kind === undefined) kind = (reads().layerRows.get(path) || layerInfo(path)).kind;
    if (kind === "text") return new TextLayer(path);
    if (kind === "shape") return new ShapeLayer(path);
    if (kind === "camera") return new CameraLayer(path);
    if (kind === "light") return new LightLayer(path);
    return new AVLayer(path);
  };

  var layerSetter = function (field) {
    return function (v) { H("setLayer", { path: this._p, field: field, value: toHost(v) }); };
  };

  function Layer(path) { hide(this, "_p", path); }
  Layer.prototype = {
    constructor: Layer,
    _i: function () { return layerInfo(this._p); },
    get name() { return (reads().layerRows.get(this._p) || this._i()).name; },
    set name(v) { H("setLayer", { path: this._p, field: "name", value: String(v) }); },
    get index() { return layerRow(this._p).index; },
    get id() { return this._p; },
    get inPoint() { return this._i().inPoint; },
    set inPoint(v) { layerSetter("inPoint").call(this, v); },
    get outPoint() { return this._i().outPoint; },
    set outPoint(v) { layerSetter("outPoint").call(this, v); },
    get startTime() { return this._i().startTime; },
    set startTime(v) { layerSetter("startTime").call(this, v); },
    get stretch() { return this._i().stretch; },
    get enabled() { return this._i().enabled; },
    set enabled(v) { layerSetter("enabled").call(this, !!v); },
    get solo() { return this._i().solo; },
    set solo(v) { layerSetter("solo").call(this, !!v); },
    get shy() { return this._i().shy; },
    set shy(v) { layerSetter("shy").call(this, !!v); },
    get locked() { return this._i().locked; },
    set locked(v) { layerSetter("locked").call(this, !!v); },
    get label() { return this._i().label; },
    set label(v) { layerSetter("label").call(this, v); },
    get selected() { return selection().has(this._p); },
    set selected(v) { layerSetter("selected").call(this, !!v); },
    get nullLayer() { return this._i().kind === "null"; },
    get hasVideo() { var k = this._i().kind; return k !== "null" && k !== "camera" && k !== "light" && k !== "audio"; },
    get isNameSet() { return true; },
    get comment() { return ""; },
    set comment(v) {},
    get containingComp() { return new CompItem(this._i().comp); },
    get parent() { return mkLayer(this._i().parent); },
    set parent(l) { layerSetter("parent").call(this, l ? l : null); },
    setParentWithJump: function (l) { layerSetter("parentJump").call(this, l ? l : null); },
    activeAtTime: function (t) { var i = this._i(); return i.enabled && t >= i.inPoint && t < i.outPoint; },
    remove: function () { H("deleteLayer", { path: this._p }); },
    duplicate: function () { return mkLayer(H("duplicateLayer", { path: this._p })); },
    moveToBeginning: function () { H("moveLayer", { path: this._p, index: 0 }); },
    moveToEnd: function () { H("moveLayer", { path: this._p, index: 1e9 }); },
    moveBefore: function (other) {
      var a = this.index, b = other.index;
      H("moveLayer", { path: this._p, index: a < b ? b - 2 : b - 1 });
    },
    moveAfter: function (other) {
      var a = this.index, b = other.index;
      H("moveLayer", { path: this._p, index: a < b ? b - 1 : b });
    },
    _groups: function () {
      var kind = this._i().kind, out = [];
      if (kind === "text") out.push(this.text);
      out.push(this.mask, this.effect, this.transform, this.marker);
      return out;
    },
    get numProperties() { return this._groups().length; },
    property: function (which) {
      if (typeof which === "number") return this._groups()[which - 1] || null;
      var key = String(which).toLowerCase();
      var groups = this._groups();
      for (var i = 0; i < groups.length; i++) {
        var gr = groups[i];
        if (gr.name.toLowerCase() === key || gr.matchName.toLowerCase() === key) return gr;
      }
      // Lenient: transform properties and Source Text directly on the layer.
      for (var j = 0; j < groups.length; j++) {
        if (!(groups[j] instanceof PropertyGroup)) continue;
        var p = groups[j].property(which);
        if (p && groups[j].matchName !== "ADBE Effect Parade" && groups[j].matchName !== "ADBE Mask Parade") return p;
      }
      return null;
    },
    get transform() { return transformGroup(this); },
    get marker() { return markerProperty(this); },
    get selectedProperties() {
      var self = this._p;
      return selectedProperties(function (layer) { return layer === self; });
    },
    get effect() { return effectsGroup(this); },
    get Effects() { return effectsGroup(this); },
    get mask() { return masksGroup(this); },
    get Masks() { return masksGroup(this); },
    applyPreset: function () { unsupported("Layer.applyPreset"); },
    copyToComp: function () { unsupported("Layer.copyToComp"); },
    toJSON: function () { return { layer: this._p, name: this.name }; },
    toString: function () { return "[object " + this.constructor.name + "]"; },
  };
  // Transform properties directly on the layer (`layer.position`), as AE allows.
  TRANSFORM.forEach(function (d) {
    Object.defineProperty(Layer.prototype, d[3], {
      get: function () { return this.transform[d[3]]; },
    });
  });

  function AVLayer(path) { Layer.call(this, path); }
  AVLayer.prototype = Object.create(Layer.prototype, {
    constructor: { value: AVLayer },
    source: { get: function () { var s = this._i().source; return s ? mkItem(s) : null; } },
    threeDLayer: { get: function () { return this._i().threeD; }, set: function (v) { layerSetter("threeD").call(this, !!v); } },
    adjustmentLayer: { get: function () { return this._i().adjustment; }, set: function (v) { layerSetter("adjustment").call(this, !!v); } },
    motionBlur: { get: function () { return this._i().motionBlur; }, set: function (v) { layerSetter("motionBlur").call(this, !!v); } },
    blendingMode: { get: function () { return this._i().blendingMode; }, set: function (v) { layerSetter("blendingMode").call(this, String(v)); } },
    width: { get: function () { var s = this.source; return s ? s.width : this.containingComp.width; } },
    sourceRectAtTime: {
      value: function (t, includeExtents) {
        var r = H("sourceRect", { path: this._p, time: t, extents: !!includeExtents });
        return { top: r[1], left: r[0], width: r[2], height: r[3] };
      },
    },
    height: { get: function () { var s = this.source; return s ? s.height : this.containingComp.height; } },
  });

  function TextLayer(path) { AVLayer.call(this, path); }
  TextLayer.prototype = Object.create(AVLayer.prototype, {
    constructor: { value: TextLayer },
    text: { get: function () { return textGroup(this); } },
    sourceText: { get: function () { return textGroup(this).sourceText; } },
  });

  function ShapeLayer(path) { AVLayer.call(this, path); }
  ShapeLayer.prototype = Object.create(AVLayer.prototype, { constructor: { value: ShapeLayer } });
  function CameraLayer(path) { Layer.call(this, path); }
  CameraLayer.prototype = Object.create(Layer.prototype, { constructor: { value: CameraLayer } });
  function LightLayer(path) { Layer.call(this, path); }
  LightLayer.prototype = Object.create(Layer.prototype, { constructor: { value: LightLayer } });

  // ---- project and app ------------------------------------------------------

  function Project() {}
  function Application() {}
  var project = {
    get items() {
      return collection(projectItems, itemFromRow, {
        addComp: function (name, w, h, pa, d, fr, parent) {
          return new CompItem(H("addComp", {
            name: name, width: w, height: h, pixelAspect: pa, duration: d, frameRate: fr, parent: parent || null,
          }));
        },
        addFolder: function (name, parent) {
          return new FolderItem(H("addFolder", { name: name, parent: parent || null }));
        },
      });
    },
    get numItems() { return projectItems().length; },
    item: function (i) { return this.items[i]; },
    itemByID: function (id) { return mkItem(id); },
    layerByPath: function (path) { return mkLayer(path); },
    get rootFolder() { return new FolderItem("/"); },
    get activeItem() {
      var c = H("context").activeComp;
      return c ? new CompItem(c) : null;
    },
    get selection() { return []; },
    get file() { return null; },
    importFile: function () { unsupported("Project.importFile"); },
    save: function () { unsupported("Project.save"); },
  };
  Object.setPrototypeOf(project, Project.prototype);

  var app = {
    get project() { return project; },
    // Scripts check the After Effects version they run in: BAE answers as the
    // After Effects it matches (26.2.1); bae.version is BAE's own.
    get version() { return "26.2.1x2"; },
    get buildName() { return "BAE " + H("context").version; },
    get isWatchFolder() { return false; },
    get isRenderEngine() { return false; },
    beginUndoGroup: function (name) { H("undoGroup", { name: String(name) }); },
    endUndoGroup: function () { H("endUndoGroup", {}); },
    beginSuppressDialogs: function () {},
    endSuppressDialogs: function () {},
    newProject: function () { unsupported("app.newProject"); },
    open: function () { unsupported("app.open"); },
    executeCommand: function () { unsupported("app.executeCommand"); },
    findMenuCommandId: function () { return 0; },
    scheduleTask: function () { unsupported("app.scheduleTask"); },
  };
  Object.setPrototypeOf(app, Application.prototype);

  // ---- globals --------------------------------------------------------------

  Object.defineProperty(app, "activeViewer", {
    get: function () {
      return app.project.activeItem instanceof CompItem ? new Viewer(g.ViewerType.VIEWER_COMPOSITION) : null;
    },
  });
  g.app = app;
  g.Viewer = Viewer;
  g.Application = Application;
  g.Project = Project;
  g.TextDocument = TextDocument;
  g.MarkerValue = MarkerValue;
  g.KeyframeEase = KeyframeEase;
  g.Shape = Shape;
  // AE's enumerations and their values (as AE 26 reports them).
  g.PropertyType = Object.freeze({ PROPERTY: 6212, NAMED_GROUP: 6213, INDEXED_GROUP: 6214 });
  g.PropertyValueType = Object.freeze({ NO_VALUE: 6412, ThreeD_SPATIAL: 6413, ThreeD: 6414, TwoD_SPATIAL: 6415, TwoD: 6416, OneD: 6417, COLOR: 6418, CUSTOM_VALUE: 6419, MARKER: 6420, LAYER_INDEX: 6421, MASK_INDEX: 6422, SHAPE: 6423, TEXT_DOCUMENT: 6424 });
  g.MaskMode = Object.freeze({ NONE: 6812, ADD: 6813, SUBTRACT: 6814, INTERSECT: 6815, LIGHTEN: 6816, DARKEN: 6817, DIFFERENCE: 6818 });
  g.MaskMotionBlur = Object.freeze({ SAME_AS_LAYER: 7012, ON: 7013, OFF: 7014 });
  g.MaskFeatherFalloff = Object.freeze({ FFO_SMOOTH: 7212, FFO_LINEAR: 7213 });
  g.TrackMatteType = Object.freeze({ NO_TRACK_MATTE: 5012, ALPHA: 5013, ALPHA_INVERTED: 5014, LUMA: 5015, LUMA_INVERTED: 5016 });
  g.LayerQuality = Object.freeze({ WIREFRAME: 4612, DRAFT: 4613, BEST: 4614 });
  g.LayerSamplingQuality = Object.freeze({ BILINEAR: 4812, BICUBIC: 4813 });
  g.AutoOrientType = Object.freeze({ NO_AUTO_ORIENT: 4212, ALONG_PATH: 4213, CAMERA_OR_POINT_OF_INTEREST: 4214, CHARACTERS_TOWARD_CAMERA: 4215 });
  g.LightType = Object.freeze({ PARALLEL: 4412, SPOT: 4413, POINT: 4414, AMBIENT: 4415 });
  g.FrameBlendingType = Object.freeze({ NO_FRAME_BLEND: 4012, FRAME_MIX: 4013, PIXEL_MOTION: 4014 });
  g.TimeDisplayType = Object.freeze({ TIMECODE: 2012, FRAMES: 2013 });
  g.FramesCountType = Object.freeze({ FC_START_0: 2612, FC_START_1: 2613, FC_TIMECODE_CONVERSION: 2614 });
  g.FeetFramesFilmType = Object.freeze({ MM16: 2412, MM35: 2413 });
  g.FootageTimecodeDisplayStartType = Object.freeze({ FTCS_USE_SOURCE_MEDIA: 2212, FTCS_START_0: 2213 });
  g.CloseOptions = Object.freeze({ DO_NOT_SAVE_CHANGES: 1212, PROMPT_TO_SAVE_CHANGES: 1213, SAVE_CHANGES: 1214 });
  g.ParagraphJustification = Object.freeze({ MULTIPLE_JUSTIFICATIONS: 7412, LEFT_JUSTIFY: 7413, RIGHT_JUSTIFY: 7414, CENTER_JUSTIFY: 7415, FULL_JUSTIFY_LASTLINE_LEFT: 7416, FULL_JUSTIFY_LASTLINE_RIGHT: 7417, FULL_JUSTIFY_LASTLINE_CENTER: 7418, FULL_JUSTIFY_LASTLINE_FULL: 7419 });
  g.AlphaMode = Object.freeze({ STRAIGHT: 5412, IGNORE: 5413, PREMULTIPLIED: 5414 });
  g.FieldSeparationType = Object.freeze({ UPPER_FIELD_FIRST: 5612, OFF: 5613, LOWER_FIELD_FIRST: 5614 });
  g.PulldownPhase = Object.freeze({ WSSWW: 5812, OFF: 5813, SSWWW: 5814, SWWWS: 5815, WWWSS: 5816, WWSSW: 5817, WWWSW_24P_ADVANCE: 5818, WWSWW_24P_ADVANCE: 5819, WSWWW_24P_ADVANCE: 5820, SWWWW_24P_ADVANCE: 5821, WWWWS_24P_ADVANCE: 5822 });
  g.PulldownMethod = Object.freeze({ PULLDOWN_3_2: 6012, ADVANCE_24P: 6013 });
  g.PostRenderAction = Object.freeze({ NONE: 3612, IMPORT: 3613, IMPORT_AND_REPLACE_USAGE: 3614, SET_PROXY: 3615 });
  g.RQItemStatus = Object.freeze({ WILL_CONTINUE: 3012, NEEDS_OUTPUT: 3013, UNQUEUED: 3014, QUEUED: 3015, RENDERING: 3016, USER_STOPPED: 3017, ERR_STOPPED: 3018, DONE: 3019 });
  g.LogType = Object.freeze({ ERRORS_ONLY: 3212, ERRORS_AND_SETTINGS: 3213, ERRORS_AND_PER_FRAME_INFO: 3214 });
  g.GetSettingsFormat = Object.freeze({ SPEC: 3412, NUMBER: 3413, NUMBER_SETTABLE: 3414, STRING: 3415, STRING_SETTABLE: 3416 });
  g.ImportAsType = Object.freeze({ COMP_CROPPED_LAYERS: 3812, FOOTAGE: 3813, COMP: 3814, PROJECT: 3815 });
  g.ChannelType = Object.freeze({ CHANNEL_RGB: 7812, CHANNEL_RED: 7813, CHANNEL_GREEN: 7814, CHANNEL_BLUE: 7815, CHANNEL_ALPHA: 7816, CHANNEL_RED_COLORIZE: 7817, CHANNEL_GREEN_COLORIZE: 7818, CHANNEL_BLUE_COLORIZE: 7819, CHANNEL_RGB_STRAIGHT: 7820, CHANNEL_ALPHA_OVERLAY: 7821, CHANNEL_ALPHA_BOUNDARY: 7822 });
  g.FastPreviewType = Object.freeze({ FP_OFF: 8012, FP_ADAPTIVE_RESOLUTION: 8013, FP_DRAFT: 8014, FP_FAST_DRAFT: 8015, FP_WIREFRAME: 8016 });
  g.GpuAccelType = Object.freeze({ OPENCL: 1812, CUDA: 1813, METAL: 1814, VULKAN: 1815, SOFTWARE: 1816 });
  g.ViewerType = Object.freeze({ VIEWER_COMPOSITION: 7612, VIEWER_LAYER: 7613, VIEWER_FOOTAGE: 7614 });
  g.PurgeTarget = Object.freeze({ ALL_CACHES: 1412, UNDO_CACHES: 1413, SNAPSHOT_CACHES: 1414, IMAGE_CACHES: 1415 });
  g.Language = Object.freeze({ ENGLISH: 1612, JAPANESE: 1613, GERMAN: 1614, FRENCH: 1615, ITALIAN: 1616, SPANISH: 1617, KOREAN: 1618, CHINESE: 1619, RUSSIAN: 1620, PORTUGUESE: 1621 });
  g.ResolveType = Object.freeze({ ACCEPT_THEIRS: 8612, ACCEPT_THEIRS_AND_COPY: 8613, ACCEPT_YOURS: 8614 });
  var modes = {};
  var names = H("blendModes");
  for (var m = 0; m < names.length; m++) modes[names[m].toUpperCase()] = names[m];
  modes.SILHOUETE_ALPHA = modes.SILHOUETTE_ALPHA;
  g.BlendingMode = Object.freeze(modes);
  g.KeyframeInterpolationType = KeyframeInterpolationType;
  g.Item = Item;
  g.FolderItem = FolderItem;
  g.AVItem = AVItem;
  g.FootageItem = FootageItem;
  g.CompItem = CompItem;
  g.Layer = Layer;
  g.AVLayer = AVLayer;
  g.TextLayer = TextLayer;
  g.ShapeLayer = ShapeLayer;
  g.CameraLayer = CameraLayer;
  g.LightLayer = LightLayer;
  g.Property = Property;
  g.PropertyGroup = PropertyGroup;
  g.MaskPropertyGroup = MaskPropertyGroup;
  g.alert = function (msg) { H("alert", { text: String(msg) }); };
  // ExtendScript's clearOutput(): empties the run's console log.
  g.clearOutput = function () { H("clearOutput"); };
  // No modal questions during a run: confirm answers "no", prompt the default.
  g.confirm = function (msg) { H("log", { text: "confirm: " + String(msg) + " → false" }); return false; };
  g.prompt = function (msg, def) { return def === undefined ? null : def; };
  var log = function () { H("log", { text: text(arguments) }); };
  g.console = { log: log, info: log, warn: log, error: log, debug: log };
  // The native engine has its own `$`, AE's.
  if (typeof $ === "undefined") g.$ = {
    writeln: log,
    write: log,
    sleep: function () {},
    global: g,
    get os() { return "BAE"; },
    // ExtendScript's version in After Effects 26.
    get version() { return "4.5.6"; },
    get fileName() { return H("context").file || ""; },
    // Runs a script file (.jsx or .jsxbin) in the global scope.
    evalFile: function (file) {
      var f = file instanceof g.File ? file : new g.File(String(file));
      if (!f.open("r")) throw new Error("File or folder does not exist: " + f.fsName);
      var source = f.read();
      f.close();
      return (0, eval)(H("scriptText", { source: source }));
    },
    // `#include "file"`: relative to the including script.
    _include: function (path) {
      var name = g.$.fileName;
      var relative = !/^(?:[A-Za-z]:[\\/]|[\\/~])/.test(path);
      return g.$.evalFile(relative && name ? new g.File(name).parent.fsName + "/" + path : path);
    },
  };
  g.bae = {
    get version() { return H("context").version; },
    copyLayersToComp: function (layers, comp) {
      return H("copyLayersToComp", {layers: layers, comp: comp});
    },
    pathProperty: function (path) {
      var info = H("pathInfo", { path: path });
      info.layer = mkLayer(info.layer);
      info.property = new Property(path, "path", info.name);
      return info;
    },
    commands: {
      // Runs any registered BAE command (the same ones MCP tools and menus run).
      invoke: function (id, params) { return H("invoke", { id: String(id), params: params || {} }); },
    },
  };
})(globalThis);

// BAE scripting: the After Effects scripting object model (app, Project, items,
// layers, properties) over one host function, `__host(method, json) -> json`.
// Collections are read as far as the script asks for them. Every project change is a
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
  __lib.host = H;
  var version = -1, snapshot;
  function reads() {
    var current = __generation();
    if (version !== current) {
      version = current;
      snapshot = {
        items: new Map(), layers: new Map(), properties: new Map(),
        effectInfo: new Map(), parts: new Map(),
        soloed: new Map(), cameras: new Map(), audio: new Map(), mattes: new Map(),
        puppets: new Map()
      };
    }
    return snapshot;
  }
  // The lists a script counts in: the layers of a comp, the items of the project or
  // of one of its folders. Of each the members it asked for, until an edit makes a
  // member another one or changes its name or kind.
  var listed = -1, lists, FIRST = 4;
  function known() {
    var current = __lists();
    if (listed !== current) {
      listed = current;
      lists = { layers: new Map(), items: new Map(), rows: new Map(), next: FIRST };
    }
    return lists;
  }
  // Where in each long list the script was last, also before the edit.
  var places = new Map();
  // What the host tells of `method` with `args`; `paths`: the members by path, if they have one.
  function newList(method, key, args, paths) {
    return {
      method: method, key: key, args: args, length: -1, rows: [], all: null, paths: paths,
      names: null, named: 0, told: false, next: FIRST, place: places.get(key) || { last: 0 }
    };
  }
  function listOf(method, of) {
    var kept = known()[method], list = kept.get(of);
    if (!list) kept.set(of, list = newList(method, method + of, { of: of }, lists.rows));
    return list;
  }
  function layersOf(comp) { return listOf("layers", comp); }
  // The project's items; those in `folder` ("/": in none).
  function itemsOf(folder) { return listOf("items", folder); }
  // The members of something else, until the next edit: effects, masks, shape items, markers.
  function partsOf(method, path) {
    var key = method + path, parts = reads().parts, list = parts.get(key);
    if (!list) parts.set(key, list = newList(method, key, { path: path }, method === "markers" ? null : new Map()));
    return list;
  }
  // Keeps what the host said of `list` (a short one it tells whole).
  function keep(list, told) {
    var rows = told.rows, at = told.at, i;
    list.length = told.length;
    if (rows.length === told.length) {
      list.all = list.rows = rows;
    } else {
      places.set(list.key, list.place);
      for (i = 0; i < rows.length; i++) list.rows[at + i] = rows[i];
    }
    if (list.paths) {
      for (i = 0; i < rows.length; i++) {
        rows[i].index = at + i + 1;
        list.paths.set(rows[i].path, rows[i]);
      }
    }
    return rows;
  }
  // A list with no more to tell.
  function wholeList(rows) { return { length: rows.length, rows: rows, all: rows, place: { last: 0 } }; }
  // (`longKeys`: a property had more keyframes than the host tells at once.)
  var EMPTY = wholeList([]), longKeys = false;
  function ask(list, args) {
    return keep(list, H(list.method, Object.assign(args, list.args)));
  }
  // The member that is at `path`.
  function memberAt(list, path) {
    if (!list.paths.has(path)) ask(list, { member: path, count: list.next });
    return list.paths.get(path);
  }
  // (With the members it is likely to go on with.)
  function size(list) {
    if (list.length < 0) ask(list, { at: list.place.last, count: FIRST });
    return list.length;
  }
  // The member at `i`, from 0. Each time one is missing the host tells twice as many, on in the
  // direction the script goes: one that goes through them all asks only a few times.
  function member(list, i) {
    var row = list.rows[i], place = list.place;
    if (!row && i >= 0 && i % 1 === 0 && (list.length < 0 || i < list.length)) {
      var count = list.next, at = i;
      list.next *= 2;
      if (i < place.last) {
        at = Math.max(0, i + 1 - count);
        count = i + 1 - at;
      }
      ask(list, { at: at, count: count });
      row = list.rows[i];
    }
    if (row) place.last = i;
    else size(list);
    return row;
  }
  function members(list) {
    if (!list.all) ask(list, { count: 1e9 });
    return list.all;
  }
  // The first layer with that name. A script that looks for many gets them all.
  function layerNamed(comp, name) {
    var list = layersOf(comp), names = list.names || (list.names = new Map());
    if (names.has(name) || list.told) return names.get(name);
    if (!list.all && (list.length < 0 || list.named++ * 16 < list.length)) {
      var first = ask(list, { named: name })[0];
      if (!list.all) return names.set(name, first), first;
    }
    list.told = true;
    members(list).forEach(function (row) { if (!names.has(row.name)) names.set(row.name, row); });
    return names.get(name);
  }
  function itemInfo(path) {
    var items = reads().items;
    if (!items.has(path)) items.set(path, H("item", { path: path }));
    return items.get(path);
  }
  function layerInfo(path) {
    var layers = reads().layers;
    if (!layers.has(path)) layers.set(path, H("layer", { path: path }));
    return layers.get(path);
  }
  // What the lists say of a layer; with its place.
  function layerRow(path) {
    var row = known().rows.get(path);
    if (row) return row;
    var told = H("layers", { layer: path, count: lists.next });
    var list = layersOf(told.of);
    keep(list, told);
    lists.next *= 2;
    // (The layer may be elsewhere than its object says: the comp moved.)
    row = list.rows[told.place];
    lists.rows.set(path, row);
    return row;
  }
  function propInfo(p) {
    var props = reads().properties;
    if (!props.has(p._p)) props.set(p._p, new Map());
    var attrs = props.get(p._p);
    if (!attrs.has(p._a)) {
      var args = { path: p._p, attr: p._a }, key = longKeys && "keys" + p._p + "." + p._a;
      if (key && places.has(key)) args.at = places.get(key).last;
      var info = H("prop", args), told = info.keys;
      attrs.set(p._a, info);
      if (!told) {
        info.keys = EMPTY;
      } else if (told.rows.length === told.length) {
        info.keys = wholeList(told.rows);
      } else {
        longKeys = true;
        info.keys = newList("keys", "keys" + p._p + "." + p._a, { path: p._p, attr: p._a }, null);
        keep(info.keys, told);
      }
    }
    return attrs.get(p._a);
  }
  // A property's keyframes.
  function keysOf(p) { return propInfo(p).keys; }
  function cachedRead(map, key, method, args) {
    var cache = reads()[map];
    if (!cache.has(key)) cache.set(key, H(method, args));
    return cache.get(key);
  }
  function effectInfo(path) { return cachedRead("effectInfo", path, "effect", { path: path }); }
  function selection() {
    var cache = reads();
    if (!cache.selected) cache.selected = new Set(H("context").selected);
    return cache.selected;
  }
  function selectedItems() {
    var cache = reads();
    if (!cache.selectedItems) cache.selectedItems = new Set(H("context").selectedItems);
    return cache.selectedItems;
  }
  function setComment(o, v) {
    H("invoke", { id: "attr.set", params: { path: o._p, attr: "comment", value: { type: "string", value: String(v) } } });
  }
  function setLabel(o, v) {
    if (typeof v !== "number" || v % 1 !== 0) badValue("label", v + " is not an integer.");
    if (v < 0 || v > 16) badValue("label", "Value " + v + " out of range 0 to 16.");
    H("setLayer", { path: o._p, field: "label", value: v });
  }
  // The values of an enumeration, from `first` on, by BAE's words for them.
  function enumMember(name, first, words, read, write) {
    return {
      get: function () { return first + words.indexOf(read(this)); },
      set: function (v) {
        if (words[v - first] === undefined) badValue(name, NOT_AN_ENUM);
        write(this, words[v - first]);
      },
    };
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
  // `comp.selectedProperties` / `layer.selectedProperties`: those of the layers `keep` accepts,
  // layer by layer as they were selected, in each as its property tree has them, a group before
  // its members (AE 26.2.1: whatever was selected first).
  function selectedProperties(keep) {
    var context = H("context"), layers = new Map();
    function on(path) {
      var layer = layerOf(path);
      if (!layer || !keep(layer)) return null;
      if (!layers.has(layer)) layers.set(layer, { groups: new Set(), props: new Map() });
      return layers.get(layer);
    }
    context.selected.forEach(on);
    context.selectedGroups.forEach(function (path) {
      var of = on(path);
      if (of) of.groups.add(path);
    });
    selectedProps().forEach(function (p) {
      var of = on(p[0]);
      if (of) of.props.set(p[0] + "\n" + p[1], p);
    });
    var out = [];
    layers.forEach(function (of, layer) {
      if (of.groups.size || of.props.size) selectedIn(mkLayer(layer), of.groups, of.props, out);
    });
    return out;
  }
  // Groups of a layer's property tree that hold layer contents and are at no path themselves.
  var CONTAINERS = ["ADBE Root Vectors Group", "ADBE Mask Parade", "ADBE Effect Parade",
    "ADBE Text Properties", "ADBE Text Animators", "ADBE Text Selectors",
    "ADBE FreePin3 ARAP Group", "ADBE FreePin3 Mesh Group", "ADBE FreePin3 Mesh Atom",
    "ADBE FreePin3 PosPins", "ADBE FreePin3 HghtPins", "ADBE FreePin3 StarchPins"];
  // Adds the groups (shape items, masks, effects, animators, selectors, puppet pins) at the paths
  // `groups` and the properties `props` of `layer` to `out`; only the groups on the way to them
  // are opened.
  function selectedIn(layer, groups, props, out) {
    var wanted = Array.from(groups);
    props.forEach(function (p) { wanted.push(p[0]); });
    var left = wanted.length;
    (function visit(list) {
      for (var i = 0; i < list.length && left; i++) {
        var c = list[i];
        if (c instanceof Property) {
          var key = c._p + "\n" + c._a;
          if (!props.has(key)) continue;
          props.delete(key);
          out.push(c);
          left--;
          continue;
        }
        if (!(c instanceof PropertyGroup)) continue;
        var at = c._path;
        if (at !== undefined && groups.has(at)) {
          out.push(c);
          left--;
        }
        var open = at === undefined ? props.size || CONTAINERS.indexOf(c._m) >= 0
          : wanted.some(function (p) { return p === at || p.indexOf(at + "/") === 0; });
        if (open) visit(c._children());
      }
    })(layer._groups());
    // (What the tree does not show.)
    props.forEach(function (p) { out.push(new Property(p[0], p[1], p[1], p[1], null)); });
  }
  var hide = function (obj, key, value) {
    Object.defineProperty(obj, key, { value: value, enumerable: false, writable: true });
  };
  // A class's members, open to members.js; a class on `base` with such.
  function open(members) {
    for (var k in members) members[k].configurable = true;
    return members;
  }
  function derive(base, members) { return Object.create(base, open(members)); }
  var unsupported = function (what) {
    throw new Error(what + " is not supported by BAE scripting yet");
  };
  var text = function (args) {
    var out = [];
    for (var i = 0; i < args.length; i++) out.push(String(args[i]));
    return out.join(" ");
  };

  // ---- values ---------------------------------------------------------------

  // AE's words for a value a property does not take.
  function badValue(name, why) {
    throw new Error("After Effects error: Unable to set \u201c" + name + "\u201d. " + why);
  }
  var NOT_AN_ENUM = "The enum is of the incorrect type.";

  // A TextDocument is the whole text as it was read (`_doc`, with the styles
  // of every character), what it says of it (`_v`: of the first character)
  // and the fields written since (`_set`): setValue puts the first back with
  // only the written ones changed, over the whole text (AE 26.2.1).
  function TextDocument(t) {
    if (!(this instanceof TextDocument)) return new TextDocument(t);
    hide(this, "_v", {});
    hide(this, "_set", {});
    hide(this, "_doc", null);
    if (t !== undefined) this.text = t;
  }
  var textField = {
    flag: function (v) { return !!v; },
    string: function (v) { return String(v); },
    number: function (min, max) {
      return function (v, name) {
        var n = v === null ? 0 : parseFloat(v);
        if (!isFinite(n)) badValue(name, v + " is not a valid floating point number.");
        if (n < min || n > max) badValue(name, "Value " + v + " out of range " + min + " to " + max + ".");
        return n;
      };
    },
    whole: function (min, max) {
      return function (v, name) {
        if (typeof v !== "number" || v % 1 !== 0) badValue(name, v + " is not an integer.");
        if (v < min || v > max) badValue(name, "Value " + v + " out of range " + min + " to " + max + ".");
        return v;
      };
    },
    color: function (v, name) {
      if (!Array.isArray(v)) badValue(name, "Value is not an array.");
      if (v.length !== 3) badValue(name, "The color array does not have 3 values.");
      return v.map(function (c, i) {
        if (!(c >= 0 && c <= 1)) badValue(name, "Value \u201c" + c + "\u201d of element " + i + " of the color array is not between 0 and 1.");
        return Number(c);
      });
    },
    // The values of an enumeration, then those BAE's text does not have.
    oneOf: function (values, missing) {
      return function (v, name) {
        if (values.indexOf(v) >= 0) return v;
        if ((missing || []).indexOf(v) >= 0) unsupported("TextDocument." + name + " = " + v);
        badValue(name, NOT_AN_ENUM);
      };
    },
    // A setting BAE's text does not have: only the value it stands at.
    only: function (value) {
      return function (v, name) {
        if (v !== value) unsupported("TextDocument." + name + " = " + v);
        return v;
      };
    },
    pair: function (v, name) {
      if (!Array.isArray(v) || v.length !== 2 || !isFinite(v[0]) || !isFinite(v[1])) badValue(name, "Value is not an array of 2 numbers.");
      return [Number(v[0]), Number(v[1])];
    },
  };
  var CHARACTER_FIELDS = {
    font: textField.string, fontSize: textField.number(0.1, 1296),
    applyFill: textField.flag, fillColor: textField.color,
    applyStroke: textField.flag, strokeColor: textField.color, strokeWidth: textField.number(0, 1000),
    strokeOverFill: textField.flag, tracking: textField.whole(-1000, 1000),
    leading: textField.number(0, 5000), autoLeading: textField.flag,
    baselineShift: textField.number(-Infinity, Infinity),
    horizontalScale: textField.number(0, 100), verticalScale: textField.number(0, 100),
    tsume: textField.number(0, Infinity), fauxBold: textField.flag, fauxItalic: textField.flag,
    fontCapsOption: textField.oneOf([11012, 11013, 11014], [11015]),
    fontBaselineOption: textField.oneOf([11212, 11213, 11214]),
    kerning: textField.whole(-1000, 1000), autoKernType: textField.oneOf([11412, 11413, 11414]),
    ligature: textField.flag, digitSet: textField.oneOf([12012, 12014], [12013, 12015, 12016]),
    noBreak: textField.flag, lineJoinType: textField.oneOf([11812, 11813, 11814]),
    baselineDirection: textField.oneOf([11612, 11613, 11614]),
  };
  var PARAGRAPH_FIELDS = {
    justification: function (v, name) {
      // AE leaves the text as it is for MULTIPLE_JUSTIFICATIONS.
      return v === 7412 ? undefined : textField.oneOf([7413, 7414, 7415, 7416, 7417, 7418, 7419])(v, name);
    },
    startIndent: textField.number(-Infinity, Infinity), endIndent: textField.number(-Infinity, Infinity),
    firstLineIndent: textField.number(-Infinity, Infinity),
    spaceBefore: textField.number(-Infinity, Infinity), spaceAfter: textField.number(-Infinity, Infinity),
    leadingType: textField.oneOf([10812, 10813]), everyLineComposer: textField.flag, hangingRoman: textField.flag,
    direction: textField.oneOf([10212], [10213]), composerEngine: textField.oneOf([10413], [10412]),
    autoHyphenate: textField.only(false),
  };
  var TEXT_FIELDS = {
    text: textField.string, lineOrientation: textField.oneOf([13212, 13213], [13214]),
    boxTextSize: textField.pair, boxTextPos: textField.pair,
    boxInsetSpacing: textField.number(-Infinity, Infinity),
    boxVerticalAlignment: textField.oneOf([12812, 12813, 12814, 12815]),
    boxFirstBaselineAlignment: textField.oneOf([13012, 13013, 13014, 13015, 13016, 13017, 13018, 13019, 13020]),
    boxFirstBaselineAlignmentMinimum: textField.number(-Infinity, Infinity),
    boxAutoFitPolicy: textField.oneOf([13412], [13413, 13414, 13415]),
  };
  // Those a text without a box has not (AE: not to be read either).
  var BOX_FIELDS = ["boxInsetSpacing", "boxVerticalAlignment", "boxFirstBaselineAlignment",
    "boxFirstBaselineAlignmentMinimum", "boxAutoFitPolicy"];
  // What a field changes of the others.
  var textEffects = {
    leading: function (d) {
      d._v.leading = d._set.leading = Math.max(0.01, d._v.leading);
      d._v.autoLeading = false;
      delete d._set.autoLeading;
    },
    autoLeading: function (d, was) {
      if (d._v.autoLeading) {
        d._v.leading = d._v.fontSize * 1.2;
        delete d._set.leading;
      } else if (was) d.leading = 0;
      else delete d._set.autoLeading;
    },
    fontSize: function (d) { if (d._v.autoLeading) d._v.leading = d._v.fontSize * 1.2; },
    // By hand and automatic: the last one written counts.
    kerning: function (d) { d._v.autoKernType = d._set.autoKernType = 11412; },
    autoKernType: function (d) {
      d._v.kerning = 0;
      delete d._set.kerning;
    },
    fontCapsOption: function (d) { d._v.smallCaps = d._v.fontCapsOption === 11013; d._v.allCaps = d._v.fontCapsOption === 11014; },
    fontBaselineOption: function (d) {
      d._v.superscript = d._v.fontBaselineOption === 11213;
      d._v.subscript = d._v.fontBaselineOption === 11214;
    },
    boxTextSize: function (d) { if (!d._v.boxText) badValue("boxTextSize", "The text is not box text."); },
    boxTextPos: function (d) { if (!d._v.boxText) badValue("boxTextPos", "The text is not box text."); },
  };
  [TEXT_FIELDS, CHARACTER_FIELDS, PARAGRAPH_FIELDS].forEach(function (fields) {
    Object.keys(fields).forEach(function (name) {
      Object.defineProperty(TextDocument.prototype, name, {
        configurable: true,
        enumerable: true,
        get: function () {
          var v = this._v[name];
          return Array.isArray(v) ? v.slice() : v;
        },
        set: function (v) {
          v = fields[name](v, name);
          if (v === undefined) return;
          var was = this._v[name];
          this._v[name] = this._set[name] = v;
          if (textEffects[name]) textEffects[name](this, was);
        },
      });
    });
  });
  BOX_FIELDS.forEach(function (name) {
    var field = Object.getOwnPropertyDescriptor(TextDocument.prototype, name);
    var boxed = function (f) {
      return function (v) {
        if (!this._v.boxText) throw new Error("After Effects error: text document not of box type.");
        return f.call(this, v);
      };
    };
    Object.defineProperty(TextDocument.prototype, name, {
      configurable: true, enumerable: false, get: boxed(field.get), set: boxed(field.set),
    });
  });
  // A text without a stroke has no stroke color to read.
  var strokeColor = Object.getOwnPropertyDescriptor(TextDocument.prototype, "strokeColor");
  Object.defineProperty(TextDocument.prototype, "strokeColor", {
    configurable: true,
    enumerable: true,
    get: function () {
      if (this._v.applyStroke === false) return null;
      return strokeColor.get.call(this) || (this._v.applyStroke ? [0, 0, 0] : null);
    },
    set: strokeColor.set,
  });
  ["allCaps", "smallCaps", "superscript", "subscript", "boxText", "pointText", "paragraphCount"].forEach(function (name) {
    Object.defineProperty(TextDocument.prototype, name, {
      configurable: true, enumerable: true, get: function () { return this._v[name]; },
    });
  });
  function resetText(doc, fields, flag) {
    if (!reads().textDefaults) reads().textDefaults = H("textDefaults");
    for (var name in fields) {
      delete doc._set[name];
      doc._v[name] = reads().textDefaults[name];
    }
    doc._set[flag] = true;
  }
  TextDocument.prototype.resetCharStyle = function () {
    resetText(this, CHARACTER_FIELDS, "resetCharStyle");
    this._v.allCaps = this._v.smallCaps = this._v.superscript = this._v.subscript = false;
  };
  TextDocument.prototype.resetParagraphStyle = function () { resetText(this, PARAGRAPH_FIELDS, "resetParagraphStyle"); };
  TextDocument.prototype.toString = function () { return this.text; };
  TextDocument.prototype.toJSON = function () {
    var o = {};
    for (var k in this._v) o[k] = this[k];
    return o;
  };
  // For the ranges of a text (text_ranges.js): what checks a value, and the
  // text as it stands, everything written so far in it.
  __lib.text = {
    fields: Object.assign({}, CHARACTER_FIELDS, PARAGRAPH_FIELDS),
    become: function (doc, v) {
      doc._doc = v._doc;
      delete v._doc;
      doc._v = v;
      doc._set = {};
    },
    now: function (doc) {
      if (Object.keys(doc._set).length) __lib.text.become(doc, H("textWrite", toHost(doc)));
      return doc._doc;
    },
  };
  // A mask path's feather points, a list for each of what they have.
  var FEATHER = ["featherSegLocs", "featherRelSegLocs", "featherRadii", "featherInterps", "featherTensions",
    "featherTypes", "featherRelCornerAngles"];
  function Shape() {
    this.vertices = [];
    this.inTangents = [];
    this.outTangents = [];
    this.closed = false;
    for (var i = 0; i < FEATHER.length; i++) this[FEATHER[i]] = [];
  }
  function KeyframeEase(speed, influence) {
    if (!Number.isFinite(speed) || !Number.isFinite(influence) || influence < 0.1 || influence > 100)
      throw new RangeError("invalid keyframe speed or influence");
    this.speed = speed;
    this.influence = influence;
  }
  // A key's ease as read back: AE 26.2.1 reports influence 0 for a side a
  // script made Bezier, which `new KeyframeEase` does not accept.
  function readEase(speed, influence) {
    var e = Object.create(KeyframeEase.prototype);
    e.speed = speed;
    e.influence = influence;
    return e;
  }
  function MarkerValue(comment, chapter, url, frameTarget, cuePointName, parameters) {
    this.comment = String(comment || "");
    this.chapter = String(chapter || "");
    this.url = String(url || "");
    this.frameTarget = String(frameTarget || "");
    this.cuePointName = String(cuePointName || "");
    this.duration = 0;
    this.label = 0;
    this.protectedRegion = false;
    this.eventCuePoint = true;
    hide(this, "_parameters", {});
    this.setParameters(parameters);
  }
  // Names and values, all text (AE): setting them replaces those there were.
  MarkerValue.prototype.getParameters = function () { return Object.assign({}, this._parameters); };
  MarkerValue.prototype.setParameters = function (named) {
    this._parameters = {};
    if (named && typeof named === "object") for (var name in named) this._parameters[name] = String(named[name]);
  };
  var fromHost = function (v) {
    if (v && Array.isArray(v.vertices)) return Object.assign(new Shape(), v);
    if (v && typeof v === "object" && !Array.isArray(v) && typeof v.text === "string") {
      var d = new TextDocument();
      __lib.text.become(d, v);
      hide(d, "_read", d._doc);
      return d;
    }
    return v;
  };
  var toHost = function (v) {
    if (v instanceof Layer || v instanceof Item) return v._p;
    if (v instanceof TextDocument) {
      var o = { _doc: v._doc };
      for (var k in v._set) o[k] = v._set[k];
      return o;
    }
    return v === undefined ? null : v;
  };

  // ---- collections (1-based, like AE) ---------------------------------------

  // Of what `list()` returns; `extra` adds methods.
  var collection = function (list, make, extra) {
    var base = { get length() { return size(list()); } };
    for (var k in extra) Object.defineProperty(base, k, Object.getOwnPropertyDescriptor(extra, k));
    return __lib.indexed(base, function (i) {
      var row = member(list(), i - 1);
      return row && make(row);
    });
  };

  // ---- project items --------------------------------------------------------

  var TYPE_NAMES = { comp: "Composition", folder: "Folder", footage: "Footage" };

  var mkItem = function (path, type) {
    if (path === null || path === undefined) return null;
    if (!type) type = (known().rows.get(path) || itemInfo(path)).type;
    if (type === "comp") return new CompItem(path);
    if (type === "folder") return new FolderItem(path);
    return new FootageItem(path);
  };

  function itemFromRow(row) { return mkItem(row.path, row.type); }
  function itemAt(list, i) {
    var row = member(list, i - 1);
    return row && itemFromRow(row);
  }

  // AE hands out one object per item and layer (`app.project.activeItem ===
  // comp`): each class makes one wrapper per path.
  var wrappers = new Map();
  function once(obj, path, base) {
    var known = wrappers.get(path);
    if (known && known.constructor === obj.constructor) return known;
    base.call(obj, path);
    wrappers.set(path, obj);
    return obj;
  }
  // An item moved from `from` to `to`: its object and those of everything in
  // it keep working at the new path, as AE's do (the host forwards paths of
  // any other object the script still holds).
  function repath(from, to) {
    var moved = [];
    wrappers.forEach(function (obj, path) {
      if (path === from || path.indexOf(from + "/") === 0) moved.push([path, obj]);
    });
    moved.forEach(function (m) {
      var path = to + m[0].slice(from.length);
      wrappers.delete(m[0]);
      m[1]._p = path;
      wrappers.set(path, m[1]);
    });
  }

  // AE's id of an item or layer: an integer that stays through renames and
  // moves (the prim's identity in the project).
  function primId(o) {
    if (o._id === undefined) hide(o, "_id", H("primId", { path: o._p }));
    return o._id;
  }
  function byId(what, id) {
    if (typeof id !== "number" || id < 0 || id % 1 !== 0)
      throw new Error("After Effects error: Unable to call \u201c" + what + "\u201d because of parameter 1. " + id + " is not an unsigned integer.");
    return H("primById", { id: id });
  }

  function Item(path) { hide(this, "_p", path); }
  Item.prototype = {
    constructor: Item,
    _i: function () {
      if (this._p === "/") return { type: "folder", name: "Root", parent: null };
      return itemInfo(this._p);
    },
    get id() { return primId(this); },
    // BAE: the item's or layer's path in the project (`bae.commands.invoke`).
    get primPath() { return this._p; },
    get name() { return (known().rows.get(this._p) || this._i()).name; },
    set name(v) {
      if (this instanceof CompItem) H("setComp", { path: this._p, field: "name", value: String(v) });
      else H("rename", { path: this._p, name: String(v) });
    },
    get typeName() { return TYPE_NAMES[(known().rows.get(this._p) || this._i()).type]; },
    get parentFolder() {
      var p = (known().rows.get(this._p) || this._i()).parent;
      return p ? new FolderItem(p) : g.app.project.rootFolder;
    },
    // Moves the item (AE: `item.parentFolder = folder`). The project keeps
    // items by path, so this object follows the item to its new path.
    set parentFolder(folder) {
      var to = folder && folder._p !== "/" ? folder._p : null;
      repath(this._p, H("invoke", { id: "item.move", params: { items: [this._p], folder: to } }).paths[0]);
    },
    // In the Project panel.
    get selected() { return selectedItems().has(this._p); },
    set selected(v) { H("selectItem", { path: this._p, value: !!v }); },
    get comment() { return this._i().comment || ""; },
    set comment(v) { setComment(this, v); },
    get label() { return this._i().label || 0; },
    set label(v) { setLabel(this, v); },
    remove: function () { H("deleteItem", { path: this._p }); },
    toJSON: function () { return { item: this._p, name: this._p === "/" ? "Root" : H("nameOf", { path: this._p }) }; },
    toString: function () { return "[object " + this.constructor.name + "]"; },
  };

  function FolderItem(path) { return once(this, path, Item); }
  FolderItem.prototype = derive(Item.prototype, {
    constructor: { value: FolderItem },
    items: {
      get: function () {
        var self = this;
        return collection(function () { return itemsOf(self._p); }, itemFromRow, {
          addComp: function (n, w, h, pa, d, fr) {
            return g.app.project.items.addComp(n, w, h, pa, d, fr, self._p === "/" ? null : self._p);
          },
          addFolder: function (n) {
            return g.app.project.items.addFolder(n, self._p === "/" ? null : self._p);
          },
        });
      },
    },
    numItems: { get: function () { return size(itemsOf(this._p)); } },
    item: { value: function (i) { return typeof i === "number" ? itemAt(itemsOf(this._p), i) : this.items[i]; } },
  });

  function AVItem(path) { Item.call(this, path); }
  AVItem.prototype = derive(Item.prototype, {
    constructor: { value: AVItem },
    width: { get: function () { return this._i().width; } },
    height: { get: function () { return this._i().height; } },
    pixelAspect: { get: function () { return this._i().pixelAspect; } },
    duration: { get: function () { return this._i().duration; } },
    frameRate: { get: function () { return this._i().frameRate; } },
    frameDuration: { get: function () { var r = this._i().frameRate; return r > 0 ? 1 / r : 0; } },
    hasVideo: { get: function () { return true; } },
    // The comps with a layer of it, in the project's order.
    usedIn: {
      get: function () {
        return H("usedIn", { path: this._p }).map(itemFromRow);
      },
    },
    // Viewer guides: horizontal (0) or vertical (1), at a pixel.
    guides: {
      get: function () {
        return guidesOf(this).map(function (g) { return { orientationType: g[0], positionType: 0, position: g[1] }; });
      },
    },
    addGuide: {
      value: function (orientation, position) {
        if (typeof position !== "number") throw new Error("After Effects error: Unable to call \u201caddGuide\u201d because of parameter 2. The argument is not a number.");
        return setGuides(this, guidesOf(this).concat([[orientation === 1 ? 1 : 0, position]])) - 1;
      },
    },
    removeGuide: {
      value: function (index) {
        var guides = guidesOf(this);
        if (!guides[index]) throw new Error("After Effects error: There is no guide " + index + " to remove.");
        guides.splice(index, 1);
        setGuides(this, guides);
      },
    },
    setGuide: {
      value: function (position, index) {
        var guides = guidesOf(this);
        if (!guides[index]) throw new Error("After Effects error: There is no guide " + index + ".");
        guides[index][1] = Number(position);
        setGuides(this, guides);
      },
    },
  });
  function guidesOf(item) {
    var flat = item._i().guides || [], out = [];
    for (var i = 0; i + 1 < flat.length; i += 2) out.push([flat[i], flat[i + 1]]);
    return out;
  }
  function setGuides(item, guides) {
    var flat = [];
    guides.forEach(function (g) { flat.push(g[0], g[1]); });
    H("invoke", { id: "attr.set", params: { path: item._p, attr: "guides", value: { type: "float_list", value: flat } } });
    return guides.length;
  }

  function rateOf(item, field) {
    if (item._i().isStill)
      throw new Error("After Effects error: Unable to change property \u201c" + field + "\u201d of the mainSource of item \u201c" + item.name +
        "\u201d, because the footage source is a still.");
    throw new Error("After Effects error: Unable to set " + field + " directly on a FootageItem. Instead, set conformFrameRate on the item\u2019s mainSource or proxySource.");
  }
  function FootageItem(path) { return once(this, path, AVItem); }
  FootageItem.prototype = derive(AVItem.prototype, {
    constructor: { value: FootageItem },
    file: { get: function () { var f = this._i().file; return f ? new g.File(f) : null; } },
    width: { get: function () { return this._i().width; }, set: function (v) { setSolid(this, "width", v); } },
    height: { get: function () { return this._i().height; }, set: function (v) { setSolid(this, "height", v); } },
    // Footage is as long and as fast as its source says.
    duration: {
      get: function () { return this._i().duration; },
      set: function (v) {
        if (!(v >= 0 && v <= 10800)) badValue("duration", "Value " + v + " out of range 0 to 10800.");
        throw new Error("After Effects error: Unable to change the duration of item \u201c" + this.name + "\u201d, because it is not a CompItem.");
      },
    },
    frameRate: {
      get: function () { return this._i().frameRate; },
      set: function (v) {
        if (!(v >= 1 && v <= 999)) badValue("frameRate", "Value " + v + " out of range 1 to 999.");
        rateOf(this, "frameRate");
      },
    },
    frameDuration: {
      get: function () { var r = this._i().frameRate; return r > 0 ? 1 / r : 0; },
      set: function () { rateOf(this, "frameDuration"); },
    },
    pixelAspect: {
      get: function () { return this._i().pixelAspect; },
      set: function (v) {
        if (!(v >= 0.01 && v <= 100)) badValue("pixelAspect", "Value " + v + " out of range 0.01 to 100.");
        if (this._i().color) setSolid(this, "pixel_aspect", v);
        else interpret(this, { pixel_aspect: Number(v) });
      },
    },
    hasVideo: { get: function () { return this._i().hasVideo; } },
    hasAudio: { get: function () { return this._i().hasAudio; } },
    mainSource: { get: function () { return sourceOf(this); } },
    replaceWithSolid: {
      value: function (color, name, width, height, pixelAspect) {
        color = textField.color(color, "color");
        replaceItem(this, "solid", name, width, height, { pixel_aspect: Number(pixelAspect), color: color.concat([1]) });
      },
    },
    replaceWithPlaceholder: {
      value: function (name, width, height, frameRate, duration) {
        replaceItem(this, "placeholder", name, width, height, placeholder(frameRate, duration));
      },
    },
  });
  // The FootageSource of a footage item, or of an item's proxy.
  function sourceOf(item) {
    var i = item._i();
    var s = i.color ? new SolidSource() : i.kind === "placeholder" ? new PlaceholderSource() : new FileSource();
    hide(s, "_item", item);
    return s;
  }
  function inRange(call, parameter, v, min, max) {
    if (!(v >= min && v <= max))
      throw new Error("After Effects error: Unable to call \u201c" + call + "\u201d because of parameter " + parameter +
        ". Value " + v + " out of range " + min + " to " + max + ".");
  }
  // An item's proxy as footage of its own.
  g.__proxySource = function (item) {
    var proxy = { _p: item._p + "/proxy", _i: function () { return H("proxy", { path: item._p }); } };
    Object.defineProperty(proxy, "file", Object.getOwnPropertyDescriptor(FootageItem.prototype, "file"));
    return sourceOf(proxy);
  };
  function setSolid(item, name, v) {
    if (!item._i().color)
      throw new Error("After Effects error: Unable to change \u201c" + name + "\u201d of item \u201c" + item.name +
        "\u201d, because the item is neither a composition nor a solid.");
    var side = name === "width" || name === "height";
    if (side && !(v >= 1 && v <= 30000)) badValue(name, "Value " + v + " out of range 1 to 30000.");
    var params = { target: item._p };
    params[name] = side ? Math.round(v) : v;
    H("invoke", { id: "solid.set_settings", params: params });
  }
  function placeholder(frameRate, duration) {
    if (!(duration > 0)) unsupported("A still placeholder");
    return { frame_rate: Number(frameRate), duration: Math.round(duration * 705600000) };
  }
  // Project.importPlaceholder and FootageItem's replaceWith…: the item stays
  // the same one to the script, with its label and comment.
  function newItem(kind, name, width, height, more) {
    more.kind = kind;
    more.name = String(name) || (kind === "solid" ? "Solid" : "Placeholder");
    more.width = Math.round(width);
    more.height = Math.round(height);
    return H("invoke", { id: "item.new", params: more }).item;
  }
  function replaceItem(item, kind, name, width, height, more) {
    var call = kind === "solid" ? "replaceWithSolid" : "replaceWithPlaceholder";
    inRange(call, kind === "solid" ? 3 : 2, width, kind === "solid" ? 1 : 4, 30000);
    inRange(call, kind === "solid" ? 4 : 3, height, kind === "solid" ? 1 : 4, 30000);
    var label = item.label, comment = item.comment;
    more.replace = item._p;
    var to = newItem(kind, name, width, height, more);
    repath(item._p, to);
    setLabel(item, label);
    if (comment) setComment(item, comment);
  }
  // Interpret Footage, by the names `footage.interpret` has for its settings.
  function interpret(item, settings) {
    settings.items = [item._p];
    H("invoke", { id: "footage.interpret", params: settings });
  }
  var ALPHA_MODES = ["straight", "ignore", "premultiplied"];
  // FootageItem.mainSource's kinds (AE's FootageSource classes).
  function FootageSource() {}
  FootageSource.prototype = {
    constructor: FootageSource,
    get isStill() { return this._item._i().duration === 0; },
    get hasAlpha() { return this._item._i().hasAlpha === true; },
    get alphaMode() { return 5412 + ALPHA_MODES.indexOf(this._item._i().alphaMode || "straight"); },
    set alphaMode(v) {
      if (ALPHA_MODES[v - 5412] === undefined) badValue("alphaMode", NOT_AN_ENUM);
      // Footage without alpha stays as it is (AE).
      if (this.hasAlpha) interpret(this._item, { alpha_mode: ALPHA_MODES[v - 5412] });
    },
    get premulColor() { return (this._item._i().premulColor || [0, 0, 0]).slice(); },
    set premulColor(v) {
      v = textField.color(v, "premulColor");
      interpret(this._item, { premultiply_color: [v[0], v[1], v[2], 1] });
    },
    get invertAlpha() { return !!this._item._i().invertAlpha; },
    set invertAlpha(v) { if (this.hasAlpha) interpret(this._item, { invert_alpha: !!v }); },
    // 0: the file's own rate.
    get conformFrameRate() { var i = this._item._i(); return i.fileRate === null || i.fileRate === undefined ? 0 : i.frameRate; },
    set conformFrameRate(v) {
      v = Number(v);
      if (!(v >= 0 && v <= 999)) badValue("conformFrameRate", "Value " + v + " out of range 0 to 999.");
      if (this.isStill)
        throw new Error("After Effects error: Unable to change conformFrameRate, because the footage source is a still image.");
      interpret(this._item, v ? { frame_rate: v } : { use_file_frame_rate: true });
    },
    get nativeFrameRate() { return this._item._i().fileRate || this._item._i().frameRate; },
    get displayFrameRate() { return this._item._i().frameRate; },
  };
  function source(base) {
    function S() {}
    S.prototype = derive(base.prototype, { constructor: { value: S } });
    return S;
  }
  var SolidSource = source(FootageSource);
  var FileSource = source(FootageSource);
  var PlaceholderSource = source(FootageSource);
  Object.defineProperty(SolidSource.prototype, "color", {
    configurable: true,
    get: function () { return this._item._i().color.slice(); },
    set: function (v) { setSolid(this._item, "color", textField.color(v, "color").concat([1])); },
  });
  Object.defineProperty(FileSource.prototype, "file", {
    configurable: true, get: function () { return this._item.file; },
  });
  Object.defineProperty(FileSource.prototype, "loop", {
    configurable: true,
    get: function () { return this._item._i().loop; },
    set: function (v) {
      v = Number(v);
      if (!(v >= 1 && v <= 9999)) badValue("loop", "Value " + v + " out of range 1 to 9999.");
      if (this.isStill)
        throw new Error("After Effects error: Unable to change loop, because the footage source is a still image.");
      interpret(this._item, { loop_count: Math.floor(v) });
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
  function CompItem(path) { return once(this, path, AVItem); }
  var compSetter = function (field) {
    return function (v) { H("setComp", { path: this._p, field: field, value: v }); };
  };
  // Beyond what AE takes it says so, in the words it has for it.
  var compNumber = function (field, min, max, whole) {
    var set = compSetter(field);
    return function (v) {
      if (whole && v % 1 !== 0) badValue(field, v + " is not an integer.");
      if (!(v >= min && v <= max)) badValue(field, "Value " + v + " out of range " + min + " to " + max + ".");
      set.call(this, v);
    };
  };
  CompItem.prototype = derive(AVItem.prototype, {
    constructor: { value: CompItem },
    width: { get: function () { return this._i().width; }, set: compSetter("width") },
    height: { get: function () { return this._i().height; }, set: compSetter("height") },
    pixelAspect: { get: function () { return this._i().pixelAspect; }, set: compSetter("pixelAspect") },
    duration: { get: function () { return this._i().duration; }, set: compSetter("duration") },
    frameRate: { get: function () { return this._i().frameRate; }, set: compSetter("frameRate") },
    frameDuration: {
      get: function () { return this._i().frameDuration; },
      set: function (v) {
        if (!(v > 0)) badValue("frameDuration", "Value " + v + " is not a duration.");
        this.frameRate = 1 / v;
      },
    },
    preserveNestedFrameRate: { get: function () { return this._i().preserveNestedFrameRate; }, set: compSetter("preserveNestedFrameRate") },
    displayStartFrame: {
      get: function () { return Math.round(this.displayStartTime * this.frameRate); },
      set: function (v) { this.displayStartTime = Math.round(Number(v)) / this.frameRate; },
    },
    renderers: { get: function () { return ["ADBE Advanced 3d", "ADBE Calder", "ADBE Ernst"]; } },
    // AE takes any name: one it does not know is Classic 3D.
    renderer: {
      get: function () { return { advanced_3d: "ADBE Calder", cinema_4d: "ADBE Ernst" }[this._i().renderer] || "ADBE Advanced 3d"; },
      set: function (v) {
        H("setComp", { path: this._p, field: "renderer", value: { "ADBE Calder": "advanced_3d", "ADBE Ernst": "cinema_4d" }[v] || "classic_3d" });
      },
    },
    bgColor: { get: function () { return this._i().bgColor.slice(); }, set: compSetter("bgColor") },
    workAreaStart: { get: function () { return this._i().workAreaStart; }, set: compSetter("workAreaStart") },
    workAreaDuration: { get: function () { return this._i().workAreaDuration; }, set: compSetter("workAreaDuration") },
    displayStartTime: { get: function () { return this._i().displayStartTime; }, set: compSetter("displayStartTime") },
    resolutionFactor: { get: function () { return this._i().resolutionFactor.slice(); }, set: compSetter("resolutionFactor") },
    shutterAngle: { get: function () { return this._i().shutterAngle; }, set: compNumber("shutterAngle", 0, 720) },
    shutterPhase: { get: function () { return this._i().shutterPhase; }, set: compNumber("shutterPhase", -360, 360) },
    motionBlurSamplesPerFrame: { get: function () { return this._i().motionBlurSamplesPerFrame; }, set: compNumber("motionBlurSamplesPerFrame", 2, 64, true) },
    motionBlurAdaptiveSampleLimit: { get: function () { return this._i().motionBlurAdaptiveSampleLimit; }, set: compNumber("motionBlurAdaptiveSampleLimit", 16, 256, true) },
    motionBlur: { get: function () { return this._i().motionBlur; }, set: compSetter("motionBlur") },
    frameBlending: { get: function () { return this._i().frameBlending; }, set: compSetter("frameBlending") },
    draft3d: { get: function () { return this._i().draft3d; }, set: compSetter("draft3d") },
    hideShyLayers: { get: function () { return this._i().hideShyLayers; }, set: compSetter("hideShyLayers") },
    preserveNestedResolution: { get: function () { return this._i().preserveNestedResolution; }, set: compSetter("preserveNestedResolution") },
    dropFrame: { get: function () { return this._i().dropFrame; }, set: compSetter("dropFrame") },
    time: {
      get: function () { return H("compTime", { path: this._p }); },
      set: function (v) { H("setComp", { path: this._p, field: "time", value: Number(v) }); },
    },
    numLayers: { get: function () { return size(layersOf(this._p)); } },
    layers: {
      get: function () {
        var comp = this;
        var add = function (args) {
          args.comp = comp._p;
          return mkLayer(H("addLayer", args));
        };
        return collection(function () { return layersOf(comp._p); }, layerFromRow, {
          addSolid: function (color, name, w, h, pa, d) {
            return add({ kind: "solid", color: color, name: name, width: w, height: h, pixelAspect: pa, duration: d });
          },
          addText: function (t) {
            var layer = add({ kind: "text", text: t === undefined ? undefined : String(t) });
            if (t instanceof TextDocument) layer.text.sourceText.setValue(t);
            return layer;
          },
          // The box is centred on the layer's origin (AE).
          addBoxText: function (size, t) {
            var layer = this.addText(t), source = layer.text.sourceText, d = source.value;
            d._v.boxText = d._set.boxText = true;
            d.boxTextSize = [Number(size[0]), Number(size[1])];
            d.boxTextPos = [-d.boxTextSize[0] / 2, -d.boxTextSize[1] / 2];
            source.setValue(d);
            return layer;
          },
          // As the text tools for columns.
          addVerticalText: function (t) { return vertical(this.addText(t)); },
          addVerticalBoxText: function (size, t) {
            if (!Array.isArray(size)) throw new Error("After Effects error: Unable to call \u201caddVerticalBoxText\u201d because of parameter 1. Value is not an array.");
            return vertical(this.addBoxText(size, t));
          },
          addNull: function (d) { return add({ kind: "null", duration: d }); },
          addShape: function () { return add({ kind: "shape" }); },
          addCamera: function (name, center) { return add({ kind: "camera", name: name, center: center }); },
          addLight: function (name, center) { return add({ kind: "light", name: name, center: center }); },
          add: function (item, d) {
            var type = (known().rows.get(item._p) || itemInfo(item._p)).type;
            return add({ kind: type === "comp" ? "pre_comp" : "footage", source: item._p, duration: d });
          },
          byName: function (n) { return comp.layer(n); },
          precompose: function (indices, name, moveAllAttributes) {
            var layers = indices.map(function (i) {
              var row = Number.isInteger(i) && member(layersOf(comp._p), i - 1);
              if (!row) throw new RangeError("invalid layer index");
              return row.path;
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
        var row = typeof which === "number" ? member(layersOf(this._p), which - 1) :
          layerNamed(this._p, String(which));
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
    duplicate: {
      value: function () {
        return mkItem(H("invoke", { id: "item.duplicate", params: { items: [this._p] } }).items[0]);
      },
    },
    openInViewer: {
      value: function () {
        H("openComp", { path: this._p });
        return new Viewer(g.ViewerType.VIEWER_COMPOSITION);
      },
    },
    markerProperty: { get: function () { return markerProperty(this); } },
    hasAudio: { get: function () { return itemHasAudio(this); } },
    // The top camera there is at the comp's time.
    activeCamera: {
      get: function () {
        var rows = cachedRead("cameras", this._p, "cameras", { path: this._p });
        for (var i = 0; i < rows.length; i++) {
          var camera = layerFromRow(rows[i]);
          if (camera.active) return camera;
        }
        return null;
      },
    },
    frameTime: {
      get: function () { return Math.round(this.time * this.frameRate); },
      set: function (v) { this.time = Math.round(Number(v)) / this.frameRate; },
    },
  });

  // ---- properties -----------------------------------------------------------

  // AE's PropertyBase.propertyGroup(countUp): the group that many levels up
  // (1, the default: the parent; a top-level group's is its layer, a layer's
  // is null), and propertyDepth: the levels between a property and its layer
  // (0 for a layer). AE 26.2.1 takes 1 to propertyDepth + 1 and throws for
  // anything else.
  function propertyGroup(countUp) {
    var n = countUp === undefined ? 1 : countUp, depth = propertyDepth(this);
    var fail = "After Effects error: Unable to call \u201cpropertyGroup\u201d because of parameter 1. ";
    if (typeof n !== "number" || !(n >= 0) || Math.floor(n) !== n)
      throw new Error(fail + n + " is not an unsigned integer.");
    if (n < 1 || n > depth + 1)
      throw new Error(fail + "Value " + n + " out of range 1 to " + (depth + 1) + ".");
    var p = this;
    for (; n > 0 && p; n--) p = p._parent || null;
    return p || null;
  }
  function propertyDepth(p) {
    var depth = 0;
    for (; p && p._parent; p = p._parent) depth++;
    return depth;
  }
  // A property: `attr` on the prim at `path`.
  function Property(path, attr, name, matchName, parent) {
    hide(this, "_p", path);
    hide(this, "_a", attr);
    hide(this, "_n", name);
    hide(this, "_m", matchName || name);
    hide(this, "_parent", parent || null);
  }
  Property.prototype = {
    constructor: Property,
    get name() { return this._n; },
    get matchName() { return this._m; },
    get parentProperty() { return this._parent; },
    propertyGroup: propertyGroup,
    get propertyDepth() { return propertyDepth(this); },
    get propertyIndex() { return propertyIndex(this); },
    get propertyType() { return g.PropertyType.PROPERTY; },
    // Not at the value it started with, or animated (AE).
    get isModified() { return H("isModified", { path: this._p, attr: this._a }) === true; },
    // An animator's properties and a stroke's dashes come and go; the others
    // stay where they are.
    remove: function () {
      var group = this._parent && this._parent._m;
      if (group === "ADBE Text Animator Properties")
        H("invoke", { id: "attr.clear", params: { path: this._p, attr: this._a } });
      else if (group === "ADBE Vector Stroke Dashes" && this._a !== "dash_offset")
        H("invoke", { id: "attr.clear", params: { path: this._p, attr: this._a } });
      else g.__notIndexed("remove");
    },
    duplicate: function () { g.__notIndexed("duplicate"); },
    moveTo: function () { g.__notIndexed("moveTo"); },
    get isDropdownEffect() { return this._a === "param:0001" && !!this._parent && this._parent._m === "ADBE Dropdown Control"; },
    get enabled() { return true; },
    get value() { return fromHost(H("sample", { path: this._p, attr: this._a })); },
    valueAtTime: function (t, preExpression) { return fromHost(H("sample", { path: this._p, attr: this._a, time: t, preExpression: !!preExpression })); },
    setValue: function (v) { this._write(g.__within(this, "setValue", 1, v)); },
    _write: function (v) { H("set", { path: this._p, attr: this._a, value: toHost(v) }); },
    _writeAt: function (t, v, untold) {
      H("set", { path: this._p, attr: this._a, value: toHost(v), time: t, key: true, untold: untold });
    },
    setValueAtTime: function (t, v) {
      try { v = g.__within(this, "setValueAtTime", 2, v); }
      catch (e) {
        // AE has set the key before it looks at the value: it stays, with
        // the value there was.
        this.addKey(t);
        throw e;
      }
      this._writeAt(t, v);
    },
    // One after the other, up to one that is refused (AE). A plug-in that watches the
    // parameter hears of the first, then of them all at the comp's time (AE).
    setValuesAtTimes: function (times, values) {
      if (times.length !== values.length)
        g.__refuse("setValuesAtTimes", 2, "Value array does not have " + times.length + " elements.");
      for (var i = 0; i < times.length; i++)
        this._writeAt(times[i], g.__within(this, "setValuesAtTimes", 2, values[i]), i > 0);
      if (times.length > 1) H("pluginHears", { path: this._p, attr: this._a });
    },
    setValueAtKey: function (i, v) {
      var count = this.numKeys;
      if (!(i >= 1 && i <= count)) g.__refuse("setValueAtKey", 1, "Value " + i + " out of range 1 to " + count + ".");
      this._writeAt(this.keyTime(i), g.__within(this, "setValueAtKey", 2, v));
    },
    get numKeys() { return size(keysOf(this)); },
    get isTimeVarying() { return size(keysOf(this)) > 0 || this.expressionEnabled; },
    keyTime: function (i) {
      var k = member(keysOf(this), i - 1);
      if (!k) throw new RangeError("keyframe index " + i + " is out of range");
      return k.time;
    },
    keyValue: function (i) {
      var k = member(keysOf(this), i - 1);
      if (!k) throw new RangeError("keyframe index " + i + " is out of range");
      return fromHost(k.value !== null && typeof k.value === "object" ? JSON.parse(JSON.stringify(k.value)) : k.value);
    },
    addKey: function (t) { return H("addKey", { path: this._p, attr: this._a, time: t }); },
    removeKey: function (i) { H("removeKey", { path: this._p, attr: this._a, index: i }); },
    nearestKeyIndex: function (t) {
      var keys = members(keysOf(this)), best = 0, dist = Infinity;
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
      members(keysOf(this)).forEach(function (k, i) { if (k.selected) out.push(i + 1); });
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
    get expressionError() { return propInfo(this).expression ? H("expressionError", { path: this._p, attr: this._a }) : ""; },
    // A menu's items, a Dropdown Menu Control's own ones among them, and the
    // one chosen.
    get propertyParameters() {
      var own = this.isDropdownEffect && fromHost(H("sample", { path: this._p, attr: "menu_items" }));
      var items = own ? JSON.parse(own) : this._menu;
      if (!items) throw new Error("After Effects error: This property has no menu options.");
      return items.slice();
    },
    get valueText() { return this.propertyParameters[this.value - 1] || ""; },
    toJSON: function () { return { property: this._n, value: this.value }; },
  };

  var KeyframeInterpolationType = { LINEAR: 6612, BEZIER: 6613, HOLD: 6614 };
  var INTERP = {};
  INTERP[6612] = "linear";
  INTERP[6613] = "bezier";
  INTERP[6614] = "hold";

  function keyData(p, i) {
    var k = member(keysOf(p), i - 1);
    if (!k) throw new RangeError("invalid keyframe index");
    return k;
  }
  // A linear segment's speed per ease dimension (one, along the path, for
  // spatial values).
  function segmentSpeeds(a, b, dims) {
    var dt = b.time - a.time, va = [].concat(a.value), vb = [].concat(b.value);
    if (dims === 1 && va.length > 1) {
      var sum = 0;
      for (var d = 0; d < va.length; d++) sum += (vb[d] - va[d]) * (vb[d] - va[d]);
      return [Math.sqrt(sum) / dt];
    }
    return va.slice(0, dims).map(function (v, d) { return (vb[d] - v) / dt; });
  }
  function editKey(p, i, fields) {
    H("editKey", { path: p._p, attr: p._a, index: i, fields: fields });
  }
  // The keys of what does not interpolate (a checkbox) are all hold.
  function interpolationOf(p, key, field) {
    return propInfo(p).interpolates ? key["interp_" + field] : "hold";
  }
  ["In", "Out"].forEach(function (side) {
    var field = side.toLowerCase();
    Property.prototype["key" + side + "InterpolationType"] = function (i) {
      return KeyframeInterpolationType[interpolationOf(this, keyData(this, i), field).toUpperCase()];
    };
    // A key with no ease of its own reads as AE 26.2.1's: a linear side has
    // the speed of its segment (0 when the segment holds, as it does when
    // either facing side is hold, and at the ends) and 16.67% influence, a
    // hold side 0 and 16.67%. A Bezier side always has an ease here (a script
    // making a side Bezier gives it AE's 0 and 0%; auto-Bezier keys get the
    // neighbours' slope); without one it reads as the curve uses it, 0 and
    // 33.33%.
    Property.prototype["key" + side + "TemporalEase"] = function (i) {
      var k = keyData(this, i), e = k["ease_" + field];
      if (e.length) return e.map(function (v) { return readEase(v.speed, v.influence); });
      var keys = keysOf(this), type = interpolationOf(this, k, field);
      var a = side === "In" ? member(keys, i - 2) : k, b = side === "In" ? k : member(keys, i);
      var speeds = type === "linear" && a && b && a.interp_out !== "hold" && b.interp_in !== "hold"
        ? segmentSpeeds(a, b, k.dimensions) : [];
      var influence = type === "bezier" ? 100 / 3 : 100 / 6;
      return Array.from({length: k.dimensions}, function (_, d) {
        return readEase(speeds[d] || 0, influence);
      });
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
  // A Dropdown Menu Control's own menu items (`menu_items` on the effect, a
  // JSON list; Effect Controls shows them).
  Property.prototype.setPropertyParameters = function (items) {
    if (this._a !== "param:0001" || !this._parent || this._parent.matchName !== "ADBE Dropdown Control")
      throw new Error("setPropertyParameters only sets a Dropdown Menu Control's menu");
    var list = Array.prototype.map.call(items, String);
    if (!list.length) throw new RangeError("a menu needs at least one item");
    H("invoke", { id: "attr.set", params: { path: this._p, attr: "menu_items",
      value: { type: "string", value: JSON.stringify(list) } } });
    return this;
  };
  // How much of its layer an effect's layer parameter reads: 1 its source, 2 with its
  // masks, 3 with its masks and effects (the menu beside it in Effect Controls).
  // BAE's own: After Effects' scripts cannot reach that menu.
  Object.defineProperty(Property.prototype, "layerSource", {
    configurable: true,
    get: function () {
      var n = H("layerSource", { path: this._p, attr: this._a });
      return n === null ? undefined : n;
    },
    set: function (n) { H("layerSource", { path: this._p, attr: this._a, value: Number(n) }); },
  });
  Property.prototype.keyLabel = function (i) { return keyData(this, i).label; };
  Property.prototype.setLabelAtKey = function (i, label) { editKey(this, i, { label: Number(label) }); };
  Property.prototype.isInterpolationTypeValid = function (type) {
    if (!INTERP[type]) throw new RangeError("invalid keyframe interpolation");
    return type === KeyframeInterpolationType.HOLD || propInfo(this).interpolates;
  };
  Object.defineProperty(Property.prototype, "propertyValueType", {
    configurable: true,
    get: function () { return g.PropertyValueType[propInfo(this).valueType]; },
  });
  Object.defineProperty(Property.prototype, "isSpatial", {
    configurable: true,
    get: function () { return propInfo(this).spatial; },
  });
  // `position.dimensionsSeparated` (AE: on the Position property).
  Object.defineProperty(Property.prototype, "dimensionsSeparated", {
    configurable: true,
    get: function () {
      return this._a === "transform:position" &&
        fromHost(H("sample", { path: this._p, attr: "transform:separate_dimensions" })) === true;
    },
    set: function (v) {
      if (this._a !== "transform:position") throw new Error("only Position can separate dimensions");
      H("invoke", { id: "transform.separate_dimensions", params: { layers: [this._p], separated: !!v } });
    },
  });
  // Separate Dimensions (AE 26.2.1): Position is the leader of X, Y and Z
  // Position, its followers, whether or not they are separated now.
  var FOLLOWERS = ["transform:position_x", "transform:position_y", "transform:position_z"];
  Object.defineProperties(Property.prototype, open({
    isSeparationLeader: { get: function () { return this._a === "transform:position"; } },
    isSeparationFollower: { get: function () { return FOLLOWERS.indexOf(this._a) >= 0; } },
    separationDimension: {
      get: function () {
        var d = FOLLOWERS.indexOf(this._a);
        if (d < 0) throw new Error("After Effects error: Unable to get \u201cseparationDimension\u201d: the property is not a separation follower.");
        return d;
      },
    },
    separationLeader: {
      get: function () {
        if (!this.isSeparationFollower) throw new Error("After Effects error: Unable to get \u201cseparationLeader\u201d: the property is not a separation follower.");
        return this._parent.property("ADBE Position");
      },
    },
  }));
  Property.prototype.getSeparationFollower = function (dimension) {
    if (!this.isSeparationLeader) throw new Error("After Effects error: Unable to call \u201cgetSeparationFollower\u201d: the property is not a separation leader.");
    if (!FOLLOWERS[dimension]) throw new Error("After Effects error: Unable to call \u201cgetSeparationFollower\u201d because of parameter 1. Value " + dimension + " out of range 0 to 2.");
    return this._parent.property("ADBE Position_" + dimension);
  };
  Property.prototype.setTemporalEaseAtKey = function (i, incoming, outgoing) {
    var dims = keyData(this, i).dimensions;
    outgoing = outgoing === undefined ? incoming : outgoing;
    if (incoming.length !== dims || outgoing.length !== dims) throw new RangeError("invalid number of ease dimensions");
    editKey(this, i, { ease_in: incoming, ease_out: outgoing, interp_in: "bezier", interp_out: "bezier" });
  };
  function markerProperty(owner) {
    var p = Object.create(Property.prototype);
    Property.call(p, owner._p, "marker", "Marker", "ADBE Marker", owner);
    function rows() { return partsOf("markers", owner._p); }
    function at(i) {
      var row = member(rows(), i - 1);
      if (!row) throw new RangeError("invalid marker index");
      return row;
    }
    Object.defineProperty(p, "numKeys", {get: function () { return size(rows()); }});
    Object.defineProperty(p, "isModified", {get: function () { return size(rows()) > 0; }});
    p.keyTime = function (i) { return at(i).time; };
    p.keyValue = function (i) {
      var row = Object.assign({}, at(i).value), v = new MarkerValue();
      v.setParameters(row.parameters);
      delete row.parameters;
      return Object.assign(v, row);
    };
    p.setValueAtTime = function (t, v) {
      var given = v._parameters ? Object.assign({ parameters: v._parameters }, v) : v;
      H("setMarker", {path: owner._p, time: t, value: given});
    };
    p.setValueAtKey = function (i, v) { p.setValueAtTime(p.keyTime(i), v); };
    p.removeKey = function (i) { H("invoke", {id: "marker.delete", params: {markers: [at(i).path]}}); };
    p.nearestKeyIndex = function (t) {
      var best = 0, dist = Infinity;
      members(rows()).forEach(function (r, i) {
        var d = Math.abs(t - r.time);
        if (d < dist) { dist = d; best = i + 1; }
      });
      return best;
    };
    return p;
  }

  // AE's 1-based place of a property in its parent group (a layer's top
  // groups count from the layer).
  function propertyIndex(p) {
    var parent = p._parent;
    if (parent && parent._list) {
      var row = memberAt(parent._list(), p._path);
      return row ? row.index : 0;
    }
    var list = !parent ? [] : parent._children ? parent._children() : parent._groups();
    for (var i = 0; i < list.length; i++) {
      var c = list[i];
      var same = c === p || (c._path !== undefined ? c._path === p._path :
        c._a !== undefined ? c._p === p._p && c._a === p._a : c._m === p._m && c._n === p._n);
      if (same) return i + 1;
    }
    return 0;
  }
  // `moveTo(newIndex)` of a member of an indexed group (a shape item, mask,
  // effect, text animator or selector at prim `path`).
  function mover(id, key, path) {
    var move = function (newIndex) {
      var count = this._parent.numProperties;
      if (!(newIndex >= 1 && newIndex <= count) || newIndex % 1 !== 0)
        throw new Error("After Effects error: Can not move this property to index " + newIndex +
          ", because the parent property has only " + count + " child properties.");
      var params = { index: newIndex - 1 };
      params[key] = [path];
      H("invoke", { id: id, params: params });
    };
    move._moves = true;
    return move;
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
      for (var k in extra) {
        var d = Object.getOwnPropertyDescriptor(extra, k), of = Object.getOwnPropertyDescriptor(PropertyGroup.prototype, k);
        // Read only: as members.js has it for every group.
        if (d.get && !d.set && of) d.set = of.set;
        Object.defineProperty(f, k, d);
      }
    }
    return f;
  };

  // A group whose members are those of `list()`, each made by `make`.
  function listGroup(name, matchName, parent, list, make, extra) {
    var f = group(name, matchName, parent, function () { return members(list()).map(make); }, extra);
    hide(f, "_list", list);
    hide(f, "_make", make);
    return f;
  }

  // AE's classes are global constructors scripts test with instanceof.
  function PropertyGroup() {}
  PropertyGroup.prototype = {
    constructor: PropertyGroup,
    get name() { return this._n; },
    get matchName() { return this._m; },
    get parentProperty() { return this._parent; },
    propertyGroup: propertyGroup,
    get propertyDepth() { return propertyDepth(this); },
    get propertyIndex() { return propertyIndex(this); },
    get propertyType() { return g.PropertyType.INDEXED_GROUP; },
    // Shape items, masks, effects, text animators and selectors (AE selects
    // them in the Timeline; Copy and Paste work on them).
    get selected() {
      return this._path !== undefined ? H("context").selectedGroups.indexOf(this._path) >= 0
        : g.__kept.get(this, "PropertyGroup.selected", false);
    },
    set selected(v) {
      if (this._path !== undefined) H("selectGroup", { path: this._path, value: !!v });
      else g.__kept.set(this, "PropertyGroup.selected", !!v);
    },
    get numProperties() { return this._list ? size(this._list()) : this._children().length; },
    property: function (which) {
      if (this._list && typeof which === "number") {
        var row = member(this._list(), which - 1);
        return row ? this._make(row) : null;
      }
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
    // A member of a list after it, a shape group before it (AE); the new one.
    duplicate: function () {
      if (this._path === undefined || !this.moveTo._moves) g.__notIndexed("duplicate");
      var index = this.propertyIndex, parent = this._parent;
      var made = H("invoke", { id: "content.duplicate", params: { prims: [this._path] } }).prims[0];
      var at = function () {
        if (parent._list) return parent._make(memberAt(parent._list(), made));
        return parent._children().filter(function (c) { return c._path === made; })[0];
      };
      var copy = at(), to = this._m === "ADBE Vector Group" ? index : index + 1;
      if (copy.propertyIndex === to) return copy;
      copy.moveTo(to);
      return at();
    },
    moveTo: function () { g.__notIndexed("moveTo"); },
    remove: function () { g.__notIndexed("remove"); },
  };
  // The eye of a shape item, a text animator or a selector.
  function eyeOf(path) { return H("sample", { path: path, attr: "enabled" }) !== false; }
  function setEye(path, v) {
    H("invoke", { id: "attr.set", params: { path: path, attr: "enabled", value: { type: "bool", value: !!v } } });
  }
  // AE keeps a name when it is given an empty one.
  function rename(path, v) {
    if (String(v) === "") return;
    H("invoke", { id: "attr.set", params: { path: path, attr: "name", value: { type: "string", value: String(v) } } });
  }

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
  ];

  // `parent`: the group it is in, else the layer; `adapt`: a property as this
  // group has it.
  function namedProperties(layer, name, matchName, fields, parent, adapt) {
    function make(d) {
      var p = new Property(layer._p, d[2], d[0], d[1], g0);
      return adapt ? adapt(p) : p;
    }
    var g0 = group(name, matchName, parent || layer, function () {
      return fields.map(function (d) {
        var p = make(d);
        hide(p, "_alias", [d[3].toLowerCase()].concat(d[4] || []));
        return p;
      });
    }, { get propertyType() { return g.PropertyType.NAMED_GROUP; } });
    fields.forEach(function (d) {
      Object.defineProperty(g0, d[3], { get: function () { return make(d); } });
    });
    return g0;
  }

  // AE keeps a camera's or light's point of interest where others have the anchor point.
  var AIMED_TRANSFORM = [
    ["Point of Interest", "ADBE Anchor Point", "transform:point_of_interest", "pointOfInterest", ["anchor point", "adbe point of interest"]],
  ].concat(TRANSFORM.slice(1));

  // Of a layer that is the environment of others; hidden on the rest. (BAE does not keep it.)
  var ENVIRONMENT = [["Appears in Reflections", "ADBE Envir Appear in Reflect", "transform:appears_in_reflections", "appearsInReflections"]];

  function transformGroup(layer) {
    var aimed = layer instanceof CameraLayer || layer instanceof LightLayer;
    var t = namedProperties(layer, "Transform", "ADBE Transform Group", (aimed ? AIMED_TRANSFORM : TRANSFORM).concat(ENVIRONMENT), null, function (p) {
      return p._m === ENVIRONMENT[0][1] ? shownWhile(p, never, 1) : p;
    });
    // (AE's own defaults are not those of a new layer.)
    return Object.defineProperty(t, "isModified", { value: true });
  }

  var CAMERA_OPTIONS = [
    ["Zoom", "ADBE Camera Zoom", "camera:zoom", "zoom"],
    ["Depth of Field", "ADBE Camera Depth of Field", "camera:depth_of_field", "depthOfField"],
    ["Focus Distance", "ADBE Camera Focus Distance", "camera:focus_distance", "focusDistance"],
    ["Aperture", "ADBE Camera Aperture", "camera:aperture", "aperture"],
    ["Blur Level", "ADBE Camera Blur Level", "camera:blur_level", "blurLevel"],
    ["Iris Shape", "ADBE Iris Shape", "camera:iris_shape", "irisShape"],
    ["Iris Rotation", "ADBE Iris Rotation", "camera:iris_rotation", "irisRotation"],
    ["Iris Roundness", "ADBE Iris Roundness", "camera:iris_roundness", "irisRoundness"],
    ["Iris Aspect Ratio", "ADBE Iris Aspect Ratio", "camera:iris_aspect_ratio", "irisAspectRatio"],
    ["Iris Diffraction Fringe", "ADBE Iris Diffraction Fringe", "camera:iris_diffraction_fringe", "irisDiffractionFringe"],
    ["Highlight Gain", "ADBE Iris Highlight Gain", "camera:highlight_gain", "highlightGain"],
    ["Highlight Threshold", "ADBE Iris Highlight Threshold", "camera:highlight_threshold", "highlightThreshold"],
    // (Spelt so in AE.)
    ["Highlight Saturation", "ADBE Iris Hightlight Saturation", "camera:highlight_saturation", "highlightSaturation"],
  ];

  function cameraGroup(layer) {
    return namedProperties(layer, "Camera Options", "ADBE Camera Options Group", CAMERA_OPTIONS);
  }

  var MATERIAL_OPTIONS = [
    ["Casts Shadows", "ADBE Casts Shadows", "material:casts_shadows", "castsShadows"],
    ["Light Transmission", "ADBE Light Transmission", "material:light_transmission", "lightTransmission"],
    ["Accepts Shadows", "ADBE Accepts Shadows", "material:accepts_shadows", "acceptsShadows"],
    ["Accepts Lights", "ADBE Accepts Lights", "material:accepts_lights", "acceptsLights"],
    ["Shadow Color", "ADBE Shadow Color", "material:shadow_color", "shadowColor"],
    ["Appears in Reflections", "ADBE Appears in Reflections", "material:appears_in_reflections", "appearsInReflections"],
    ["Ambient", "ADBE Ambient Coefficient", "material:ambient", "ambient"],
    ["Diffuse", "ADBE Diffuse Coefficient", "material:diffuse", "diffuse"],
    ["Specular Intensity", "ADBE Specular Coefficient", "material:specular_intensity", "specularIntensity"],
    ["Specular Shininess", "ADBE Shininess Coefficient", "material:specular_shininess", "specularShininess"],
    ["Metal", "ADBE Metal Coefficient", "material:metal", "metal"],
    ["Reflection Intensity", "ADBE Reflection Coefficient", "material:reflection_intensity", "reflectionIntensity"],
    ["Reflection Sharpness", "ADBE Glossiness Coefficient", "material:reflection_sharpness", "reflectionSharpness"],
    ["Reflection Rolloff", "ADBE Fresnel Coefficient", "material:reflection_rolloff", "reflectionRolloff"],
    ["Transparency", "ADBE Transparency Coefficient", "material:transparency", "transparency"],
    ["Transparency Rolloff", "ADBE Transp Rolloff", "material:transparency_rolloff", "transparencyRolloff"],
    ["Index of Refraction", "ADBE Index of Refraction", "material:index_of_refraction", "indexOfRefraction"],
  ];

  function materialGroup(layer) {
    return namedProperties(layer, "Material Options", "ADBE Material Options Group", MATERIAL_OPTIONS);
  }

  // Hidden on a layer without sound.
  function audioGroup(layer) {
    return namedProperties(layer, "Audio", "ADBE Audio Group", [
      ["Audio Levels", "ADBE Audio Levels", "audio:levels", "audioLevels"],
    ], null, function (p) { return layer.hasAudio ? p : shownWhile(p, never, [0, 0]); });
  }
  function never() { return false; }

  // Text and shapes are extruded; the others have the group too, hidden.
  var EXTRUSION = [
    ["Bevel Style", "ADBE Bevel Styles", "geometry:bevel_style", "bevelStyle"],
    ["Bevel Direction", "ADBE Bevel Direction", "geometry:bevel_direction", "bevelDirection"],
    ["Bevel Depth", "ADBE Bevel Depth", "geometry:bevel_depth", "bevelDepth"],
    ["Hole Bevel Depth", "ADBE Hole Bevel Depth", "geometry:hole_bevel_depth", "holeBevelDepth"],
    ["Extrusion Depth", "ADBE Extrsn Depth", "geometry:extrusion_depth", "extrusionDepth"],
  ];
  var FLAT = [1, 1, 2, 100, 0];
  function extrusionGroup(layer) {
    var drawn = layer instanceof TextLayer || layer instanceof ShapeLayer;
    return namedProperties(layer, "Geometry Options", "ADBE Extrsn Options Group", EXTRUSION, null, function (p) {
      if (!drawn) return shownWhile(p, never, FLAT[EXTRUSION.map(function (d) { return d[1]; }).indexOf(p._m)]);
      return p._m === "ADBE Bevel Styles" || p._m === "ADBE Bevel Direction" ? keyless(p) : p;
    });
  }
  // The others are bent, by the Cinema 4D renderer. BAE does not draw that; it keeps what an
  // .aep says of it, there too.
  var PLANE = [
    ["Curvature", "ADBE Plane Curvature", "ae:ADBE_Plane_Options_Group:ADBE_Plane_Curvature", "curvature"],
    ["Segments", "ADBE Plane Subdivision", "ae:ADBE_Plane_Options_Group:ADBE_Plane_Subdivision", "segments"],
  ];
  function planeGroup(layer) {
    return namedProperties(layer, "Geometry Options", "ADBE Plane Options Group", PLANE, null, function (p) {
      var start = p._m === "ADBE Plane Curvature" ? 0 : 4;
      var or = function (v) { return v === null || v === undefined ? start : v; };
      return Object.defineProperties(p, {
        value: { get: function () { return or(propertyValue.call(p)); } },
        valueAtTime: { value: function () { return or(Property.prototype.valueAtTime.apply(p, arguments)); } },
        isModified: { get: function () { return p.numKeys > 0 || p.value !== start; } },
        propertyValueType: { value: 6417 },
      });
    });
  }

  // name, match name, attribute, shortcut: of a track point, as expressions have them.
  var TRACK_POINT = [
    ["Feature Center", "ADBE MTracker Pt Feature Center", "feature_center", "featureCenter"],
    ["Feature Size", "ADBE MTracker Pt Feature Size", "feature_size", "featureSize"],
    ["Search Offset", "ADBE MTracker Pt Search Ofst", "search_offset", "searchOffset"],
    ["Search Size", "ADBE MTracker Pt Search Size", "search_size", "searchSize"],
    ["Confidence", "ADBE MTracker Pt Confidence", "confidence", "confidence"],
    ["Attach Point", "ADBE MTracker Pt Attach Pt", "attach_point", "attachPoint"],
    ["Attach Point Offset", "ADBE MTracker Pt Attach Pt Ofst", "attach_offset", "attachPointOffset"],
  ];
  function trackersGroup(layer) {
    // A name the user gives, and where it is in its list.
    function own(group, path) {
      hide(group, "_path", path);
      return Object.defineProperty(group, "name", {
        get: function () { return H("nameOf", { path: path }); }, set: function (v) { rename(path, v); },
      });
    }
    var all = listGroup("Motion Trackers", "ADBE MTrackers", layer, function () { return partsOf("trackers", layer._p); }, function (t) {
      var tracker = own(listGroup(t.name, "ADBE MTracker", all, function () { return partsOf("trackPoints", t.path); }, function (p) {
        return own(namedProperties({ _p: p.path }, p.name, "ADBE MTracker Pt", TRACK_POINT, tracker), p.path);
      }), t.path);
      return tracker;
    });
    return all;
  }

  // Groups AE has and BAE keeps nothing in.
  function emptyGroup(layer, name, matchName) {
    return group(name, matchName, layer, function () { return []; });
  }
  // `p` as AE has a property that says nothing: no value to read, none to set.
  function valueless(p) {
    var none = function () {
      throw new Error("After Effects error: Can not get or set a value of this property (its matchname is \u201c" + p._m + "\u201d).");
    };
    return Object.defineProperties(p, {
      value: { get: none }, valueAtTime: { value: none }, setValue: { value: none }, setValueAtTime: { value: none },
      setValuesAtTimes: { value: none }, addKey: { value: none },
      numKeys: { value: 0 }, isModified: { value: true }, propertyValueType: { value: 6412 },
    });
  }
  // The layer's source, as Essential Graphics publishes it.
  function sourceOptionsGroup(layer) {
    var gr = group("Replace Source", "ADBE Source Options Group", layer, function () {
      return [valueless(new Property(layer._p, "source", "Item Cache Entry", "ADBE Layer Source Alternate", gr))];
    }, namedGroup);
    return gr;
  }

  var effectGroup = function (layer, e, parent) {
    var puppet = e.matchName === "ADBE FreePin3";
    var eg = group(e.name, e.matchName, parent, function () {
      // (The rest of the Puppet effect's parameters are in its group.)
      return effectInfo(e.path).params.filter(function (p) { return !puppet || p.attr < "param:0004"; }).map(function (p) {
        var made = new Property(e.path, p.attr, p.name, p.matchName, eg);
        hide(made, "_range", p.range);
        // A Dropdown Menu Control's own items count.
        if (e.matchName === "ADBE Dropdown Control" && p.attr === "param:0001")
          Object.defineProperty(made, "_range", { get: function () { return Object.assign({}, p.range, { max: made.propertyParameters.length }); } });
        hide(made, "_menu", p.menu);
        return made;
      }).concat(puppet ? [eg.arap] : []);
    }, {
      // BAE extension: point values are full-resolution pixels in this space.
      get pointSpace() { return effectInfo(e.path).pointSpace; },
      get enabled() { return effectInfo(e.path).enabled; },
      set enabled(v) { H("setEffectEnabled", { path: e.path, value: !!v }); },
      _canSetEnabled: true,
      get active() { return this.enabled; },
      get propertyType() { return g.PropertyType.NAMED_GROUP; },
      get name() { return effectInfo(e.path).name; },
      set name(v) { rename(e.path, v); },
      remove: function () { H("removeEffect", { path: e.path }); },
      moveTo: mover("effect.reorder", "effects", e.path),
    });
    hide(eg, "_path", e.path);
    if (puppet) __lib.puppetGroup(e.path, eg);
    return eg;
  };

  var effectsGroup = function (layer) {
    function effects() { return partsOf("effects", layer._p); }
    function make(e) { return effectGroup(layer, e, eg); }
    var eg = listGroup("Effects", "ADBE Effect Parade", layer, effects, make, {
      canAddProperty: function () { return true; },
      addProperty: function (matchName) {
        var path = H("applyEffect", { layer: layer._p, matchName: String(matchName) });
        return make(memberAt(effects(), path));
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

  // A mask's own attributes (they have no Property). Measured in AE 26.2.1,
  // with what each takes and refuses; a locked mask takes them all.
  function maskEnum(name, attr, tokens, first) {
    return {
      get: function () { return first + tokens.indexOf(H("sample", { path: this._path, attr: attr })); },
      set: function (v) {
        if (typeof v !== "number" || v < 0 || v % 1 !== 0) badValue(name, v + " is not an unsigned integer.");
        var token = tokens[v - first];
        if (token === undefined) badValue(name, NOT_AN_ENUM);
        H("set", { path: this._path, attr: attr, value: token });
      },
    };
  }
  function maskFlag(name, attr) {
    return {
      get: function () { return H("sample", { path: this._path, attr: attr }) === true; },
      set: function (v) {
        if (v === undefined) badValue(name, "Value is undefined.");
        H("set", { path: this._path, attr: attr, value: !!v });
      },
    };
  }

  function MaskPropertyGroup() {}
  MaskPropertyGroup.prototype = derive(PropertyGroup.prototype, {
    constructor: { value: MaskPropertyGroup },
    maskMode: maskEnum("maskMode", "mode",
      ["none", "add", "subtract", "intersect", "lighten", "darken", "difference"], 6812),
    maskMotionBlur: maskEnum("maskMotionBlur", "motion_blur", ["same_as_layer", "on", "off"], 7012),
    maskFeatherFalloff: maskEnum("maskFeatherFalloff", "feather_falloff", ["smooth", "linear"], 7212),
    inverted: maskFlag("inverted", "inverted"),
    rotoBezier: maskFlag("rotoBezier", "roto_bezier"),
    locked: maskFlag("locked", "locked"),
    color: {
      get: function () { return H("sample", { path: this._path, attr: "color" }).slice(0, 3); },
      set: function (v) {
        if (!Array.isArray(v)) badValue("color", "Value is not an array.");
        if (v.length !== 3) badValue("color", "The color array does not have 3 values.");
        // AE keeps 8 bits of each, halves rounded down.
        H("set", { path: this._path, attr: "color", value: v.map(function (c, i) {
          if (isNaN(parseFloat(c))) badValue("color", "Value \u201c" + c + "\u201d of element " + i + " of the color array is not a valid floating point number.");
          return Math.ceil(Math.max(0, Math.min(1, parseFloat(c))) * 255 - 0.5) / 255;
        }) });
      },
    },
    name: {
      get: function () { return H("nameOf", { path: this._path }); },
      set: function (v) { rename(this._path, v); },
    },
    remove: { value: function () { H("invoke", { id: "content.delete", params: { prims: [this._path] } }); } },
  });

  var masksGroup = function (layer) {
    function mask(m) {
        var mg = group(m.name, "ADBE Mask Atom", masks, function () {
          return MASK_PROPS.map(function (d) { return new Property(m.path, d[2], d[0], d[1], mg); });
        }, { moveTo: mover("content.reorder", "prims", m.path) });
        hide(mg, "_path", m.path);
        Object.setPrototypeOf(mg, MaskPropertyGroup.prototype);
        MASK_PROPS.forEach(function (d) {
          Object.defineProperty(mg, d[3], { get: function () { return new Property(m.path, d[2], d[0], d[1], mg); } });
        });
        return mg;
    }
    function rows() { return partsOf("masks", layer._p); }
    var masks = listGroup("Masks", "ADBE Mask Parade", layer, rows, mask, {
      canAddProperty: function (name) { return name === "ADBE Mask Atom" || name === "Mask"; },
      addProperty: function (name) {
        if (!masks.canAddProperty(name)) throw new Error("unknown mask type " + name);
        var path = H("invoke", {id: "mask.create", params: {layer: layer._p, kind: "rect"} }).mask;
        return mask(memberAt(rows(), path));
      }
    });
    return masks;
  };

  // ---- AE property trees: shape contents, text animators ---------------------

  var namedGroup = { get propertyType() { return g.PropertyType.NAMED_GROUP; } };
  // AE's names where the matchName does not end in it.
  var AE_NAMES = {
    "ADBE Root Vectors Group": "Contents", "ADBE Vectors Group": "Contents",
    "ADBE Vector Transform Group": "Transform", "ADBE Vector Repeater Transform": "Transform",
    "ADBE Vector Anchor": "Anchor Point", "ADBE Vector Shape": "Path",
    "ADBE Vector Stroke Width": "Stroke Width", "ADBE Vector Repeater Opacity 1": "Start Opacity",
    "ADBE Vector Repeater Opacity 2": "End Opacity", "ADBE Text Range Advanced": "Advanced",
    "ADBE Text Selector Max Amount": "Amount", "ADBE Text Range Type2": "Based On",
    "ADBE Vector Stroke Dash 1": "Dash", "ADBE Vector Stroke Gap 1": "Gap",
  };
  // "ADBE Vector Rect Size" → "Size".
  function aeName(matchName) {
    if (AE_NAMES[matchName]) return AE_NAMES[matchName];
    var words = matchName.replace(/^ADBE (Vector|Text) /, "").replace(/ 3D$/, "").split(" ");
    if (words.length > 1 && /^(Rect|Ellipse|Star|Fill|Stroke|Group|Trim|Merge|Repeater|Offset|PuckerBloat|RoundCorner|Twist|Roughen|Zigzag|Percent|Range|Selector|Levels)$/.test(words[0]))
      words.shift();
    return words.join(" ");
  }
  var aeTables = new Map();
  // BAE's AE property table for a prim type: [{ae: [matchName…], attr}].
  function aeProps(type) {
    if (!aeTables.has(type)) aeTables.set(type, H("aeProps", { type: type }));
    return aeTables.get(type);
  }
  function aeItems(parent) { return partsOf("aeItems", parent); }
  function aeItem(parent, path) { return memberAt(aeItems(parent), path); }
  // A stroke's Dashes: Add gives it a dash, a gap (10 px) or the offset (0),
  // which stay as they are when it has them.
  function dashes(path, entries, owner) {
    function entry(name) {
      return entries.filter(function (e) { return e.ae[0] === "ADBE Vector Stroke Dashes" && e.ae[1] === name; })[0];
    }
    return {
      get propertyType() { return g.PropertyType.NAMED_GROUP; },
      canAddProperty: function (name) { return !!entry(name); },
      addProperty: function (name) {
        var e = entry(name);
        if (!e) throw new Error("unknown dash " + name);
        var p = new Property(path, e.attr, aeName(name), name, owner());
        if (p.value === undefined || p.value === null)
          H("invoke", { id: "attr.set", params: { path: path, attr: e.attr, value: { type: "float", value: 10 } } });
        return p;
      },
    };
  }
  // The properties `entries` of prim `path` as AE nests them under `prefix`.
  function nested(path, entries, prefix, owner) {
    var out = [], groups = [];
    entries.forEach(function (e) {
      for (var i = 0; i < prefix.length; i++) if (e.ae[i] !== prefix[i]) return;
      var rest = e.ae.slice(prefix.length);
      if (rest.length === 1) out.push(new Property(path, e.attr, aeName(rest[0]), rest[0], owner));
      else if (groups.indexOf(rest[0]) < 0) groups.push(rest[0]);
    });
    groups.forEach(function (mn) {
      var gr = group(aeName(mn), mn, owner, function () { return nested(path, entries, prefix.concat([mn]), gr); },
        mn === "ADBE Vector Stroke Dashes" ? dashes(path, entries, function () { return gr; }) : namedGroup);
      out.push(gr);
    });
    return out;
  }

  // Shape Add menu items by AE matchName (`shape.add_item`).
  var SHAPE_ADD = {
    "ADBE Vector Group": "group", "ADBE Vector Shape - Rect": "rect",
    "ADBE Vector Shape - Ellipse": "ellipse", "ADBE Vector Shape - Star": "polystar",
    "ADBE Vector Shape - Group": "path", "ADBE Vector Graphic - Fill": "fill",
    "ADBE Vector Graphic - Stroke": "stroke", "ADBE Vector Graphic - G-Fill": "gradient_fill",
    "ADBE Vector Graphic - G-Stroke": "gradient_stroke", "ADBE Vector Filter - Merge": "merge",
    "ADBE Vector Filter - Offset": "offset", "ADBE Vector Filter - PB": "pucker_bloat",
    "ADBE Vector Filter - Repeater": "repeater", "ADBE Vector Filter - RC": "round_corners",
    "ADBE Vector Filter - Trim": "trim", "ADBE Vector Filter - Twist": "twist",
    "ADBE Vector Filter - Roughen": "wiggle_paths", "ADBE Vector Filter - Wiggler": "wiggle_transform",
    "ADBE Vector Filter - Zigzag": "zig_zag",
  };
  // A shape layer's or group's contents (`folder`); Add puts items in `owner`
  // (the layer, or the group).
  function vectorsGroup(folder, owner, parent, matchName) {
    function make(it) { return shapeItem(folder, it, vg); }
    var vg = listGroup("Contents", matchName, parent, function () { return aeItems(folder); }, make, {
      canAddProperty: function (name) { return !!SHAPE_ADD[name]; },
      addProperty: function (name) {
        if (!SHAPE_ADD[name]) throw new Error("unknown shape item " + name);
        var made = H("invoke", { id: "shape.add_item", params: { targets: [owner], item: SHAPE_ADD[name] } });
        return make(aeItem(folder, made.items[0]));
      },
    });
    // Selected, Paste puts the copied items inside it (AE).
    hide(vg, "_path", folder);
    return vg;
  }
  function shapeItem(folder, it, parent) {
    var item = group(it.name, it.matchName, parent, function () {
      var entries = aeProps(it.type);
      if (it.type === "ShapeOperator") {
        var op = String(fromHost(H("sample", { path: it.path, attr: "operator" })));
        entries = entries.filter(function (e) { return e.attr.indexOf(op + ":") === 0; });
      }
      var props = nested(it.path, entries, [], item);
      if (it.type === "ShapeGroup") props.unshift(vectorsGroup(it.path + "/contents", it.path, item, "ADBE Vectors Group"));
      return props;
    }, {
      get propertyType() { return g.PropertyType.NAMED_GROUP; },
      get name() { return aeItem(folder, it.path).name; },
      set name(v) { rename(it.path, v); },
      get enabled() { return eyeOf(it.path); },
      set enabled(v) { setEye(it.path, v); },
      _canSetEnabled: true,
      remove: function () { H("invoke", { id: "content.delete", params: { prims: [it.path] } }); },
      moveTo: mover("content.reorder", "prims", it.path),
    });
    hide(item, "_path", it.path);
    return item;
  }

  // Text animator properties: AE matchName, BAE attribute, Animate Text item.
  var ANIMATOR_PROPS = [
    ["ADBE Text Anchor Point 3D", "animator:anchor_point", "anchor_point", "Anchor Point"],
    ["ADBE Text Position 3D", "animator:position", "position", "Position"],
    ["ADBE Text Scale 3D", "animator:scale", "scale", "Scale"],
    ["ADBE Text Skew", "animator:skew", "skew", "Skew"],
    ["ADBE Text Skew Axis", "animator:skew_axis", "skew", "Skew Axis"],
    ["ADBE Text Rotation", "animator:rotation", "rotation", "Rotation"],
    ["ADBE Text Opacity", "animator:opacity", "opacity", "Opacity"],
    ["ADBE Text Fill Color", "animator:fill_color", "fill_rgb", "Fill Color"],
    ["ADBE Text Fill Hue", "animator:fill_hue", "fill_hue", "Fill Hue"],
    ["ADBE Text Fill Saturation", "animator:fill_saturation", "fill_saturation", "Fill Saturation"],
    ["ADBE Text Fill Brightness", "animator:fill_brightness", "fill_brightness", "Fill Brightness"],
    ["ADBE Text Fill Opacity", "animator:fill_opacity", "fill_opacity", "Fill Opacity"],
    ["ADBE Text Stroke Color", "animator:stroke_color", "stroke_rgb", "Stroke Color"],
    ["ADBE Text Stroke Hue", "animator:stroke_hue", "stroke_hue", "Stroke Hue"],
    ["ADBE Text Stroke Saturation", "animator:stroke_saturation", "stroke_saturation", "Stroke Saturation"],
    ["ADBE Text Stroke Brightness", "animator:stroke_brightness", "stroke_brightness", "Stroke Brightness"],
    ["ADBE Text Stroke Opacity", "animator:stroke_opacity", "stroke_opacity", "Stroke Opacity"],
    ["ADBE Text Stroke Width", "animator:stroke_width", "stroke_width", "Stroke Width"],
    ["ADBE Text Track Type", "animator:tracking_type", "tracking_type", "Tracking Type"],
    ["ADBE Text Tracking Amount", "animator:tracking", "tracking", "Tracking Amount"],
    ["ADBE Text Line Spacing", "animator:line_spacing", "line_spacing", "Line Spacing"],
    ["ADBE Text Line Anchor", "animator:line_anchor", "line_anchor", "Line Anchor"],
    ["ADBE Text Character Offset", "animator:character_offset", "character_offset", "Character Offset"],
    ["ADBE Text Character Replace", "animator:character_value", "character_value", "Character Value"],
    ["ADBE Text Blur", "animator:blur", "blur", "Blur"],
  ];
  var SELECTOR_KINDS = {
    "ADBE Text Selector": "range", "ADBE Text Wiggly Selector": "wiggly",
    "ADBE Text Expressible Selector": "expression",
  };
  function animatorsGroup(layer, parent) {
    var folder = layer._p + "/animators";
    function make(it) { return animatorGroup(folder, it, ag); }
    var ag = listGroup("Animators", "ADBE Text Animators", parent, function () { return aeItems(folder); }, make, {
      canAddProperty: function (name) { return name === "ADBE Text Animator"; },
      addProperty: function (name) {
        if (name !== "ADBE Text Animator") throw new Error("unknown text animator property " + name);
        return make(aeItem(folder, H("addTextAnimator", { layer: layer._p })));
      },
    });
    return ag;
  }
  function animatorGroup(folder, it, parent) {
    var an = group(it.name, "ADBE Text Animator", parent, function () {
      return [selectorsGroup(it.path, an), animatorProperties(folder, it.path, an)];
    }, {
      get propertyType() { return g.PropertyType.NAMED_GROUP; },
      get name() { return aeItem(folder, it.path).name; },
      set name(v) { rename(it.path, v); },
      get enabled() { return eyeOf(it.path); },
      set enabled(v) { setEye(it.path, v); },
      _canSetEnabled: true,
      remove: function () { H("invoke", { id: "prim.delete", params: { path: it.path } }); },
      moveTo: mover("content.reorder", "prims", it.path),
    });
    hide(an, "_path", it.path);
    return an;
  }
  function animatorProperties(folder, animator, parent) {
    var ap = group("Properties", "ADBE Text Animator Properties", parent, function () {
      var has = aeItem(folder, animator).attrs;
      return ANIMATOR_PROPS.filter(function (d) { return has.indexOf(d[1]) >= 0; }).map(function (d) {
        return new Property(animator, d[1], d[3], d[0], ap);
      });
    }, {
      get propertyType() { return g.PropertyType.NAMED_GROUP; },
      canAddProperty: function (name) { return ANIMATOR_PROPS.some(function (d) { return d[0] === name; }); },
      addProperty: function (name) {
        var d = ANIMATOR_PROPS.filter(function (d) { return d[0] === name; })[0];
        if (!d) throw new Error("unknown text animator property " + name);
        H("invoke", { id: "text.animate", params: { animator: animator, property: d[2] } });
        return new Property(animator, d[1], d[3], d[0], ap);
      },
    });
    return ap;
  }
  function selectorsGroup(animator, parent) {
    var sg = group("Selectors", "ADBE Text Selectors", parent, function () {
      return members(aeItems(animator)).filter(function (it) { return it.type === "TextSelector"; }).map(function (it) {
        return selectorGroup(animator, it, sg);
      });
    }, {
      canAddProperty: function (name) { return !!SELECTOR_KINDS[name]; },
      addProperty: function (name) {
        if (!SELECTOR_KINDS[name]) throw new Error("unknown text selector " + name);
        var made = H("invoke", { id: "text.add_selector", params: { animator: animator, selector: SELECTOR_KINDS[name] } });
        return selectorGroup(animator, aeItem(animator, made.path), sg);
      },
    });
    return sg;
  }
  // A Range Selector's Index Start / End / Offset: its range in units when
  // Units is Index (BAE keeps one range in the selector's units). AE hides
  // them under Percentage, where they read 0 and refuse values.
  var SELECTOR_INDEX = [
    ["ADBE Text Index Start", "start", "Start"],
    ["ADBE Text Index End", "end", "End"],
    ["ADBE Text Index Offset", "offset", "Offset"],
  ];
  var propertyValue = Object.getOwnPropertyDescriptor(Property.prototype, "value").get;
  function hidden(what) {
    throw new Error("After Effects error: Can not \u201c" + what + "\u201d with this property, because the property or a parent property is hidden.");
  }
  function indexProperty(selector, d, parent) {
    var p = new Property(selector, d[1], d[2], d[0], parent);
    var shown = function () {
      return fromHost(H("sample", { path: selector, attr: "units", preExpression: true })) === 2;
    };
    var unlessHidden = function (f) {
      return function () {
        if (!shown()) hidden("set value");
        return f.apply(p, arguments);
      };
    };
    Object.defineProperties(p, {
      value: { get: function () { return shown() ? propertyValue.call(p) : 0; } },
      canSetExpression: { get: shown },
      setValue: { value: unlessHidden(Property.prototype.setValue) },
      setValueAtTime: { value: unlessHidden(Property.prototype.setValueAtTime) },
    });
    return p;
  }
  function selectorGroup(animator, it, parent) {
    var sel = group(it.name, it.matchName, parent, function () {
      // AE's Expression Selector: Based On and the Amount its expression drives.
      if (it.matchName === "ADBE Text Expressible Selector") {
        return [
          new Property(it.path, "based_on", "Based On", "ADBE Text Range Type2", sel),
          new Property(it.path, "expression_amount", "Amount", "ADBE Text Expressible Amount", sel),
        ];
      }
      var props = nested(it.path, aeProps("TextSelector"), [], sel);
      if (it.matchName === "ADBE Text Selector") {
        props.splice.apply(props, [3, 0].concat(SELECTOR_INDEX.map(function (d) {
          return indexProperty(it.path, d, sel);
        })));
      }
      return props;
    }, {
      get propertyType() { return g.PropertyType.NAMED_GROUP; },
      get enabled() { return eyeOf(it.path); },
      set enabled(v) { setEye(it.path, v); },
      _canSetEnabled: true,
      remove: function () { H("invoke", { id: "prim.delete", params: { path: it.path } }); },
      moveTo: mover("content.reorder", "prims", it.path),
    });
    hide(sel, "_path", it.path);
    return sel;
  }

  // A property that does not vary over time (AE).
  function keyless(p) {
    var refuse = function () {
      throw new Error("After Effects error: Can not perform any keyframe operations on this property, because canVaryOverTime is false.");
    };
    var set = function () { throw new Error("After Effects error: Can not set expression or expressionEnabled on this property."); };
    return Object.defineProperties(p, {
      setValueAtTime: { value: refuse }, setValuesAtTimes: { value: refuse }, addKey: { value: refuse },
      expression: { get: function () { return ""; }, set: set },
      expressionEnabled: { get: function () { return false; }, set: set },
    });
  }

  // Text \u25b8 Path Options. The path is a mask of the layer, by its place from 1;
  // 0 is none: then AE hides the others, which read as they start and refuse
  // changes. They start again when the text leaves its path.
  var PATH_OPTIONS = [
    ["Path", "ADBE Text Path", "text:path", "path"],
    ["Reverse Path", "ADBE Text Reverse Path", "text:reverse_path", "reversePath"],
    ["Perpendicular To Path", "ADBE Text Perpendicular To Path", "text:perpendicular_to_path", "perpendicularToPath"],
    ["Force Alignment", "ADBE Text Force Align Path", "text:force_alignment", "forceAlignment"],
    ["First Margin", "ADBE Text First Margin", "text:first_margin", "firstMargin"],
    ["Last Margin", "ADBE Text Last Margin", "text:last_margin", "lastMargin"],
  ];
  function pathOption(layer, p) {
    var on = function () { return H("sample", { path: layer._p, attr: "text:path" }); };
    if (p._a === "text:path") return Object.defineProperties(keyless(p), {
      isModified: { get: function () { return on() > 0; } },
      setValue: { value: function (v) {
        var masks = layer.property("ADBE Mask Parade").numProperties;
        if (v === undefined) g.__refuse("setValue", 1, "Value is undefined.");
        if (typeof v !== "number" || v < 0 || v % 1 !== 0) g.__refuse("setValue", 1, v + " is not an unsigned integer.");
        if (v > masks) g.__refuse("setValue", 1, "Value " + v + " out of range 0 to " + masks + ".");
        this._write(v);
      } },
    });
    return shownWhile(p, function () { return on() > 0; }, p._a === "text:perpendicular_to_path" ? 1 : 0);
  }
  // `p` while `on()`; else as AE has a property it hides: at `start`, with no keyframe and no
  // expression, and it refuses changes.
  function shownWhile(p, on, start) {
    var members = { canSetExpression: { get: function () { return !!on(); } } };
    [["value", start], ["numKeys", 0], ["expression", ""], ["expressionEnabled", false], ["isModified", false],
     ["propertyValueType", Array.isArray(start) ? 6416 : 6417]].forEach(function (m) {
      var own = Object.getOwnPropertyDescriptor(Property.prototype, m[0]);
      members[m[0]] = { get: function () { return on() ? own.get.call(p) : m[1]; } };
      if (own.set) members[m[0]].set = function (v) {
        if (!on()) hidden("set expression");
        own.set.call(p, v);
      };
    });
    members.valueAtTime = { value: function () {
      return on() ? Property.prototype.valueAtTime.apply(p, arguments) : start;
    } };
    [["setValue", "set value"], ["setValueAtTime", "set value at time"], ["setValuesAtTimes", "set value at times"],
     ["addKey", "addKey"]].forEach(function (m) {
      members[m[0]] = { value: function () {
        if (!on()) hidden(m[1]);
        return Property.prototype[m[0]].apply(p, arguments);
      } };
    });
    return Object.defineProperties(p, members);
  }
  // Text \u25b8 More Options (AE's fifth, Variable Font Spacing, is not in BAE).
  var MORE_OPTIONS = [
    ["Anchor Point Grouping", "ADBE Text Anchor Point Option", "text:anchor_grouping", "anchorPointGrouping"],
    ["Grouping Alignment", "ADBE Text Anchor Point Align", "text:grouping_alignment", "groupingAlignment"],
    ["Fill & Stroke", "ADBE Text Render Order", "text:fill_and_stroke", "fillANdStroke"],
    ["Inter-Character Blending", "ADBE Text Character Blend Mode", "text:character_blend", "interCharacterBlending"],
  ];

  var textGroup = function (layer) {
    var options = {
      pathOption: function () {
        return namedProperties(layer, "Path Options", "ADBE Text Path Options", PATH_OPTIONS, tg, function (p) { return pathOption(layer, p); });
      },
      moreOption: function () {
        return namedProperties(layer, "More Options", "ADBE Text More Options", MORE_OPTIONS, tg, function (p) {
          return p._a === "text:grouping_alignment" ? p : keyless(p);
        });
      },
    };
    var tg = group("Text", "ADBE Text Properties", layer, function () {
      return [new Property(layer._p, "text:source", "Source Text", "ADBE Text Document", tg),
        options.pathOption(), options.moreOption(), animatorsGroup(layer, tg)];
    }, { get propertyType() { return g.PropertyType.NAMED_GROUP; }, get isModified() { return true; } });
    for (var name in options) Object.defineProperty(tg, name, { get: options[name] });
    Object.defineProperty(tg, "sourceText", {
      get: function () { return new Property(layer._p, "text:source", "Source Text", "ADBE Text Document", tg); },
    });
    return tg;
  };

  // Layer ▸ Layer Styles as AE's "ADBE Layer Styles" group: Blending Options
  // and every style, each on or off (`enabled`); AE scripts cannot add one.
  var styleTable = null;
  function layerStylesGroup(layer) {
    if (!styleTable) styleTable = H("layerStyleTable");
    var state = function () { return H("layerStyles", { layer: layer._p }); };
    var field = function (f, parent) {
      var p = new Property(layer._p + "/layer_styles", f.attr, f.name, f.matchName, parent);
      Object.defineProperties(p, {
        value: { get: function () { return H("layerStyleField", { layer: layer._p, attr: f.attr }); } },
        _write: { value: function (v) { H("setLayerStyleField", { layer: layer._p, attr: f.attr, value: v }); } },
      });
      return p;
    };
    var ls = group("Layer Styles", "ADBE Layer Styles", layer, function () {
      var blending = styleTable.blending;
      var options = group("Blending Options", "ADBE Blend Options Group", ls, function () {
        var advanced = group("Advanced Blending", "ADBE Adv Blend Group", options, function () {
          return blending.advanced.map(function (f) { return field(f, advanced); });
        }, namedGroup);
        return blending.top.map(function (f) { return field(f, options); }).concat([advanced]);
      }, namedGroup);
      return [options].concat(styleTable.styles.map(function (st) {
        var sg = group(st.name, st.token + "/enabled", ls, function () {
          return st.fields.map(function (f) { return field(f, sg); });
        }, {
          get propertyType() { return g.PropertyType.NAMED_GROUP; },
          get enabled() { var now = state(); return now.enabled && now.on[st.token]; },
          set enabled(v) { H("setLayerStyles", { layer: layer._p, style: st.token, on: !!v }); },
          _canSetEnabled: true,
        });
        return sg;
      }));
    }, {
      get propertyType() { return g.PropertyType.NAMED_GROUP; },
      get enabled() { return state().enabled; },
      set enabled(v) { H("setLayerStyles", { layer: layer._p, enabled: !!v }); },
      addProperty: function (name) {
        throw new Error("After Effects error: Can not add a property with name \u201c" + name + "\u201d to this PropertyGroup, because this propertyGroup is neither an INDEXED_GROUP nor a text animator property group.");
      },
    });
    return ls;
  }

  // ---- layers ---------------------------------------------------------------

  function layerFromRow(row) { return mkLayer(row.path, row.kind); }
  function vertical(layer) {
    var source = layer.text.sourceText, d = source.value;
    d.lineOrientation = 13213;
    d.baselineDirection = 11613;
    source.setValue(d);
    return layer;
  }
  var mkLayer = function (path, kind) {
    if (path === null || path === undefined) return null;
    if (kind === undefined) kind = (known().rows.get(path) || layerInfo(path)).kind;
    if (kind === "text") return new TextLayer(path);
    if (kind === "shape") return new ShapeLayer(path);
    if (kind === "camera") return new CameraLayer(path);
    if (kind === "light") return new LightLayer(path);
    return new AVLayer(path);
  };

  var layerSetter = function (field) {
    return function (v) { H("setLayer", { path: this._p, field: field, value: toHost(v) }); };
  };

  // A layer's groups as AE 26.2.1 counts them, whatever it shows of them: name, match name, what
  // makes it; `true`: its members are found from the layer too.
  var MARKER = ["Marker", "ADBE Marker", function (l) { return markerProperty(l); }];
  var MASKS = ["Masks", "ADBE Mask Parade", function (l) { return masksGroup(l); }];
  var EFFECTS = ["Effects", "ADBE Effect Parade", function (l) { return effectsGroup(l); }];
  var PLACE = ["Transform", "ADBE Transform Group", function (l) { return transformGroup(l); }, true];
  var STYLES = ["Layer Styles", "ADBE Layer Styles", function (l) { return layerStylesGroup(l); }, true];
  var SOLIDITY = ["Geometry Options", "ADBE Extrsn Options Group", extrusionGroup];
  var MATERIAL = ["Material Options", "ADBE Material Options Group", materialGroup, true];
  var AUDIO = ["Audio", "ADBE Audio Group", audioGroup, true];
  var SETS = ["Sets", "ADBE Layer Sets", function (l) { return emptyGroup(l, "Sets", "ADBE Layer Sets"); }];
  function drawnGroups(first) { return [MARKER, first, MASKS, EFFECTS, PLACE, STYLES, SOLIDITY, MATERIAL, AUDIO, SETS]; }
  var GROUPS = {
    text: drawnGroups(["Text", "ADBE Text Properties", function (l) { return textGroup(l); }, true]),
    shape: drawnGroups(["Contents", "ADBE Root Vectors Group", contentsGroup, true]),
    camera: [MARKER, PLACE, ["Camera Options", "ADBE Camera Options Group", cameraGroup, true]],
    light: [MARKER, PLACE, ["Light Options", "ADBE Light Options Group", function (l) { return l.lightOption; }, true]],
  };
  var OTHER_GROUPS = [MARKER, ["Time Remap", "ADBE Time Remapping", timeRemap],
    ["Motion Trackers", "ADBE MTrackers", trackersGroup], MASKS, EFFECTS, PLACE, STYLES,
    ["Geometry Options", "ADBE Plane Options Group", planeGroup], SOLIDITY, MATERIAL, AUDIO,
    ["Data", "ADBE Data Group", function (l) { return emptyGroup(l, "Data", "ADBE Data Group"); }],
    ["Essential Properties", "ADBE Layer Overrides", function (l) { return __lib.essentialGroup(l); }], SETS,
    ["Replace Source", "ADBE Source Options Group", sourceOptionsGroup]];
  function contentsGroup(layer) {
    return vectorsGroup(layer._p + "/contents", layer._p, layer, "ADBE Root Vectors Group");
  }

  var AUTO_ORIENT = { off: 4212, along_path: 4213, towards_point_of_interest: 4214 };
  function Layer(path) { hide(this, "_p", path); }
  Layer.prototype = {
    constructor: Layer,
    _i: function () { return layerInfo(this._p); },
    get name() { return (known().rows.get(this._p) || this._i()).name; },
    set name(v) { H("setLayer", { path: this._p, field: "name", value: String(v) }); },
    get index() { return layerRow(this._p).index; },
    get layerStyle() { return this._group("ADBE Layer Styles"); },
    get autoOrient() { return AUTO_ORIENT[this._i().autoOrient || "off"]; },
    set autoOrient(v) {
      for (var mode in AUTO_ORIENT) {
        if (AUTO_ORIENT[mode] === v) {
          H("invoke", { id: "layer.auto_orient", params: { layers: [this._p], mode: mode } });
          return;
        }
      }
      if (v === g.AutoOrientType.CHARACTERS_TOWARD_CAMERA) unsupported("AutoOrientType.CHARACTERS_TOWARD_CAMERA");
      throw new Error("After Effects error: Unable to set \u201cautoOrient\u201d. The enum is of the incorrect type.");
    },
    get id() { return primId(this); },
    get matchName() { return this._layerMatchName; },
    propertyGroup: propertyGroup,
    get propertyDepth() { return 0; },
    // BAE: the item's or layer's path in the project (`bae.commands.invoke`).
    get primPath() { return this._p; },
    get inPoint() { return this._i().inPoint; },
    set inPoint(v) { layerSetter("inPoint").call(this, v); },
    get outPoint() { return this._i().outPoint; },
    set outPoint(v) { layerSetter("outPoint").call(this, v); },
    get startTime() { return this._i().startTime; },
    set startTime(v) { layerSetter("startTime").call(this, v); },
    get stretch() { return this._i().stretch; },
    set stretch(v) {
      // (AE makes 1 of what is nearer to 0.)
      if (!(v >= -9900 && v <= 9900)) badValue("stretch", "Value " + v + " out of range -9900 to 9900.");
      if (v > -1 && v < 1) v = v < 0 ? -1 : 1;
      H("invoke", { id: "layer.time_stretch", params: { layers: [this._p], stretch: Number(v) } });
    },
    get enabled() { return this._i().enabled; },
    set enabled(v) { layerSetter("enabled").call(this, !!v); },
    get solo() { return this._i().solo; },
    set solo(v) { layerSetter("solo").call(this, !!v); },
    get shy() { return this._i().shy; },
    set shy(v) { layerSetter("shy").call(this, !!v); },
    get locked() { return this._i().locked; },
    set locked(v) { layerSetter("locked").call(this, !!v); },
    get label() { return this._i().label; },
    set label(v) { setLabel(this, v); },
    get selected() { return selection().has(this._p); },
    set selected(v) { layerSetter("selected").call(this, !!v); },
    get nullLayer() { return this._i().kind === "null"; },
    get hasVideo() { var k = this._i().kind; return k !== "camera" && k !== "light" && k !== "audio"; },
    get isNameSet() { return this.isNameFromSource !== true; },
    // The comp's time.
    get time() { return this.containingComp.time; },
    get active() { return this.activeAtTime(this.time); },
    get comment() { return this._i().comment || ""; },
    set comment(v) { H("setLayer", { path: this._p, field: "comment", value: String(v) }); },
    get containingComp() { return new CompItem(this._i().comp); },
    get parent() { return mkLayer(this._i().parent); },
    set parent(l) { layerSetter("parent").call(this, l ? l : null); },
    // A layer has groups, and none can be added.
    canAddProperty: function () { return false; },
    addProperty: function (name) {
      if (name === undefined) throw new Error("After Effects error: Unable to call \u201caddProperty\u201d because the call requires 1 parameter.");
      throw new Error("After Effects error: Can not add a property with name \u201c" + name + "\u201d to this PropertyGroup, because this propertyGroup is neither an INDEXED_GROUP nor a text animator property group.");
    },
    setParentWithJump: function (l) { layerSetter("parentJump").call(this, l ? l : null); },
    activeAtTime: function (t) { return shownAt(this, t); },
    // The part from `time` on is a new layer above this one, and selected.
    splitLayer: function (time) {
      var i = this._i();
      if (!(time > i.inPoint && time < i.outPoint))
        throw new Error("After Effects error: Unable to call \u201csplitLayer\u201d because of parameter 1. The layer is not active at " + time +
          ". The value should be between " + i.inPoint + " and " + i.outPoint + ".");
      var made = H("invoke", { id: "layer.split", params: { layers: [this._p], time: Math.round(time * 705600000) } });
      var later = mkLayer((made.paths || made.layers)[0]);
      this.selected = false;
      later.selected = true;
      return later;
    },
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
    _table: function () { return GROUPS[this._i().kind] || OTHER_GROUPS; },
    _groups: function () {
      return this._table().map(function (of) { return of[2](this); }, this);
    },
    // The group with that match name; AE has null where there is none.
    _group: function (matchName) {
      var of = this._table().filter(function (of) { return of[1] === matchName; })[0];
      return of ? of[2](this) : null;
    },
    get numProperties() { return this._table().length; },
    property: function (which) {
      var table = this._table(), i;
      if (typeof which === "number") return table[which - 1] ? table[which - 1][2](this) : null;
      var key = String(which).toLowerCase();
      for (i = 0; i < table.length; i++)
        if (table[i][0].toLowerCase() === key || table[i][1].toLowerCase() === key) return table[i][2](this);
      // Lenient: transform properties and Source Text directly on the layer.
      for (i = 0; i < table.length; i++) {
        if (!table[i][3] || table[i] === AUDIO && !this.hasAudio) continue;
        var p = table[i][2](this).property(which);
        if (p) return p;
      }
      return null;
    },
    // `layer("opacity")` (AE 26.2.1; the native engine calls this).
    _called: function (which) { return this.property(which); },
    get transform() { return transformGroup(this); },
    get audio() { return this._group("ADBE Audio Group"); },
    get geometryOption() { return this._group("ADBE Plane Options Group") || this._group("ADBE Extrsn Options Group"); },
    get motionTracker() { return this._group("ADBE MTrackers"); },
    get marker() { return markerProperty(this); },
    get selectedProperties() {
      var self = this._p;
      return selectedProperties(function (layer) { return layer === self; });
    },
    get effect() { return this._group("ADBE Effect Parade"); },
    get Effects() { return this.effect; },
    get mask() { return this._group("ADBE Mask Parade"); },
    get Masks() { return this.mask; },
    applyPreset: function (file) {
      if (!file) throw new Error("Layer.applyPreset: a preset File is required");
      H("applyPreset", { layer: this._p, path: String(file.fsName || file) });
    },
    copyToComp: function (comp) { H("copyLayersToComp", { layers: [this._p], comp: comp._p, keepNames: true }); },
    // A layer moved or deleted later in the script (the completion value of
    // a precompose script) is reported by path, with a null name.
    toJSON: function () { return { layer: this._p, name: H("nameOf", { path: this._p }) }; },
    toString: function () { return "[object " + this.constructor.name + "]"; },
  };
  // Transform properties directly on the layer (`layer.position`), as AE allows.
  TRANSFORM.concat([AIMED_TRANSFORM[0]]).forEach(function (d) {
    // (Open: `shortcuts` has others for two of them. A plug-in's script is strict about that.)
    Object.defineProperty(Layer.prototype, d[3], {
      configurable: true,
      get: function () { return this.transform[d[3]]; },
    });
  });

  // Within the layer's time, and not left out by the solo switches of others.
  // A solo counts among the layers of its kind: pictures, lights, cameras, sounds.
  function soloKind(i) { return i.kind === "camera" || i.kind === "light" ? i.kind : "picture"; }
  // Which kinds have one on solo, asked once until the next edit.
  function soloed(comp) { return cachedRead("soloed", comp, "soloed", { path: comp }); }
  function shownAt(layer, t) {
    var i = layer._i();
    if (i.kind === "audio" || !i.enabled || !(t >= i.inPoint && t < i.outPoint)) return false;
    return i.solo || !soloed(i.comp)[soloKind(i)];
  }
  function heardAt(layer, t) {
    var i = layer._i();
    if (!(layer.audioEnabled && layer.hasAudio) || !(t >= i.inPoint && t < i.outPoint)) return false;
    return i.solo || !soloed(i.comp).audio;
  }
  function itemHasAudio(item) {
    if (item instanceof FootageItem) return item._i().hasAudio;
    return cachedRead("audio", item._p, "hasAudio", { path: item._p });
  }
  // Hidden while time remapping is off.
  function timeRemap(layer) {
    var p = new Property(layer._p, "time_remap", "Time Remap", "ADBE Time Remapping", layer);
    return layer.timeRemapEnabled ? p : shownWhile(p, never, 0);
  }
  function AVLayer(path) { return once(this, path, Layer); }
  var MATTES = { none: 5012, alpha: 5013, alpha_inverted: 5014, luma: 5015, luma_inverted: 5016 };
  var matteName = function (type) {
    for (var k in MATTES) if (MATTES[k] === type) return k;
    throw new Error("After Effects error: Unable to set \u201ctrackMatteType\u201d. The enum is of the incorrect type.");
  };
  function matteOf(layer) { return cachedRead("mattes", layer._p, "trackMatte", { path: layer._p }); }
  var setMatte = function (layer, type, source) {
    H("invoke", { id: "layer.set_track_matte", params: { layers: [layer._p], matte: matteName(type), source: source } });
  };
  AVLayer.prototype = derive(Layer.prototype, {
    constructor: { value: AVLayer },
    materialOption: { get: function () { return materialGroup(this); } },
    trackMatteType: {
      get: function () { return MATTES[matteOf(this).type || "none"]; },
      set: function (v) { setMatte(this, v, null); },
    },
    hasTrackMatte: { get: function () { return matteOf(this).layer !== null; } },
    isTrackMatte: { get: function () { return matteOf(this).isMatte; } },
    trackMatteLayer: {
      get: function () { var l = matteOf(this).layer; return l ? mkLayer(l) : null; },
    },
    setTrackMatte: { value: function (layer, type) { setMatte(this, type, layer._p); } },
    removeTrackMatte: { value: function () { setMatte(this, MATTES.none, null); } },
    source: { get: function () { var s = this._i().source; return s ? mkItem(s) : null; } },
    replaceSource: {
      value: function (item, fixExpressions) {
        if (arguments.length < 2) throw new Error("After Effects error: Unable to call \u201creplaceSource\u201d because 2 parameters are required.");
        if (!(item instanceof CompItem || item instanceof FootageItem))
          throw new Error("After Effects error: Unable to call \u201creplaceSource\u201d because of parameter 1. " + item + " is not of the correct type.");
        if (!this.source) throw new Error("After Effects error: The layer has no source.");
        H("invoke", { id: "layer.replace_source", params: { layers: [this._p], source: item._p } });
      },
    },
    threeDLayer: { get: function () { return this._i().threeD; }, set: function (v) { layerSetter("threeD").call(this, !!v); } },
    adjustmentLayer: { get: function () { return this._i().adjustment; }, set: function (v) { layerSetter("adjustment").call(this, !!v); } },
    motionBlur: { get: function () { return this._i().motionBlur; }, set: function (v) { layerSetter("motionBlur").call(this, !!v); } },
    collapseTransformation: { get: function () { return this._i().collapseTransformation; }, set: function (v) { layerSetter("collapseTransformation").call(this, !!v); } },
    audioEnabled: { get: function () { return this._i().audioEnabled; }, set: function (v) { layerSetter("audioEnabled").call(this, !!v); } },
    hasAudio: { get: function () { var s = this.source; return !!s && itemHasAudio(s); } },
    audioActive: { get: function () { return this.audioActiveAtTime(this.time); } },
    audioActiveAtTime: { value: function (t) { return heardAt(this, t); } },
    // BAE gives a new layer its source's name.
    isNameFromSource: { get: function () { var s = this.source; return !this._i().nameSet && (this.nullLayer || !!s && s.name === this.name); } },
    canSetCollapseTransformation: { get: function () {
      return ["solid", "null", "footage", "pre_comp", "adjustment"].indexOf(this._i().kind) >= 0;
    } },
    environmentLayer: { get: function () { return this._i().environmentLayer; }, set: function (v) { layerSetter("environmentLayer").call(this, !!v); } },
    quality: enumMember("quality", 4612, ["wireframe", "draft", "best"],
      function (l) { return l._i().quality; }, function (l, v) { layerSetter("quality").call(l, v); }),
    samplingQuality: enumMember("samplingQuality", 4812, ["bilinear", "bicubic"],
      function (l) { return l._i().sampling; }, function (l, v) { layerSetter("sampling").call(l, v); }),
    frameBlendingType: enumMember("frameBlendingType", 4012, ["off", "frame_mix", "pixel_motion"],
      function (l) { return l._i().frameBlending; }, function (l, v) { layerSetter("frame_blending").call(l, v); }),
    frameBlending: { get: function () { return this._i().frameBlending !== "off"; } },
    canSetTimeRemapEnabled: { get: function () { return this._i().canTimeRemap; } },
    timeRemapEnabled: {
      get: function () { return this._i().timeRemapEnabled; },
      set: function (v) {
        if (!this.canSetTimeRemapEnabled)
          throw new Error("After Effects error: Can not set timeRemapEnabled on layer \u201c" + this.name + "\u201d. Check layer.canSetTimeRemapEnabled before setting.");
        if (!!v !== this.timeRemapEnabled) layerSetter("timeRemapEnabled").call(this, !!v);
      },
    },
    timeRemap: { get: function () { return this._group("ADBE Time Remapping"); } },
    effectsActive: { get: function () { return this._i().effectsActive; }, set: function (v) { layerSetter("effectsActive").call(this, !!v); } },
    preserveTransparency: { get: function () { return this._i().preserveTransparency; }, set: function (v) { layerSetter("preserveTransparency").call(this, !!v); } },
    guideLayer: { get: function () { return this._i().guideLayer; }, set: function (v) { layerSetter("guideLayer").call(this, !!v); } },
    blendingMode: { get: function () { return this._i().blendingMode; }, set: function (v) { layerSetter("blendingMode").call(this, String(v)); } },
    width: { get: function () { var s = this.source; return s ? s.width : this.containingComp.width; } },
    sourcePointToComp: {
      value: function (point) { return H("layerPoint", { path: this._p, point: point, toComp: true }); },
    },
    compPointToSource: {
      value: function (point) { return H("layerPoint", { path: this._p, point: point, toComp: false }); },
    },
    sourceRectAtTime: {
      value: function (t, includeExtents) {
        var r = H("sourceRect", { path: this._p, time: t, extents: !!includeExtents });
        return { top: r[1], left: r[0], width: r[2], height: r[3] };
      },
    },
    height: { get: function () { var s = this.source; return s ? s.height : this.containingComp.height; } },
  });

  function TextLayer(path) { return once(this, path, AVLayer); }
  TextLayer.prototype = derive(AVLayer.prototype, {
    constructor: { value: TextLayer },
    text: { get: function () { return textGroup(this); } },
    sourceText: { get: function () { return textGroup(this).sourceText; } },
    threeDPerChar: { get: function () { return this._i().threeDPerChar; }, set: function (v) { layerSetter("threeDPerChar").call(this, !!v); } },
  });

  function ShapeLayer(path) { return once(this, path, AVLayer); }
  ShapeLayer.prototype = derive(AVLayer.prototype, {
    constructor: { value: ShapeLayer },
    content: { get: function () { return contentsGroup(this); } },
  });
  function CameraLayer(path) { return once(this, path, Layer); }
  CameraLayer.prototype = derive(Layer.prototype, {
    constructor: { value: CameraLayer },
    cameraOption: { get: function () { return cameraGroup(this); } },
  });
  CAMERA_OPTIONS.forEach(function (d) {
    Object.defineProperty(CameraLayer.prototype, d[3], {
      get: function () { return this.cameraOption[d[3]]; },
    });
  });
  function LightLayer(path) { return once(this, path, Layer); }
  var LIGHT_OPTIONS = [
    ["Source", "ADBE Light Env Atom", "light:source", "source"],
    ["Background Visible", "ADBE Light Backgd Visible", "light:background_visible", "backgroundVisible"],
    ["Background Opacity", "ADBE Light Backgd Opacity", "light:background_opacity", "backgroundOpacity"],
    ["Background Blur", "ADBE Light Backgd Blur", "light:background_blur", "backgroundBlur"],
    ["Intensity", "ADBE Light Intensity", "light:intensity", "intensity"],
    ["Color", "ADBE Light Color", "light:color", "color"],
    ["Cone Angle", "ADBE Light Cone Angle", "light:cone_angle", "coneAngle"],
    ["Cone Feather", "ADBE Light Cone Feather 2", "light:cone_feather", "coneFeather"],
    ["Falloff", "ADBE Light Falloff Type", "light:falloff", "falloff"],
    ["Radius", "ADBE Light Falloff Start", "light:radius", "radius"],
    ["Falloff Distance", "ADBE Light Falloff Distance", "light:falloff_distance", "falloffDistance"],
    ["Casts Shadows", "ADBE Casts Shadows", "light:casts_shadows", "castsShadows"],
    ["Shadow Darkness", "ADBE Light Shadow Darkness", "light:shadow_darkness", "shadowDarkness"],
    ["Shadow Diffusion", "ADBE Light Shadow Diffusion", "light:shadow_diffusion", "shadowDiffusion"],
  ];
  LightLayer.prototype = derive(Layer.prototype, {
    constructor: { value: LightLayer },
    lightOption: { get: function () { return namedProperties(this, "Light Options", "ADBE Light Options Group", LIGHT_OPTIONS); } },
    lightType: {
      get: function () {
        var type = H("sample", { path: this._p, attr: "light:type" });
        return g.LightType[type.toUpperCase()];
      },
      set: function (v) {
        var key = Object.keys(g.LightType).find(function (k) { return g.LightType[k] === v; });
        if (!key) throw new RangeError("Invalid LightType");
        H("set", { path: this._p, attr: "light:type", value: key.toLowerCase() });
      },
    },
    lightSource: {
      get: function () {
        var index = this.lightOption.source.value;
        return index ? this.containingComp.layer(index) : null;
      },
      set: function (layer) {
        if (layer && (!layer.hasVideo || layer.threeDLayer || layer.containingComp._p !== this.containingComp._p))
          throw new RangeError("Expected a 2D video layer in this composition");
        this.lightOption.source.setValue(layer ? layer.index : 0);
      },
    },
  });
  LIGHT_OPTIONS.forEach(function (d) {
    if (d[3] !== "source") Object.defineProperty(LightLayer.prototype, d[3], {
      get: function () { return this.lightOption[d[3]]; },
    });
  });
  // The rest of what AE 26.2.1 has on a layer itself: `layer.zRotation`, `layer.ambient`,
  // `layer.audioLevels`; and what has a name of one word by that (`layer.Position`).
  function shortcuts(cls, names) {
    Object.keys(names).forEach(function (name) {
      Object.defineProperty(cls.prototype, name, { configurable: true, get: names[name] });
    });
  }
  function aimedAt() { return this.transform.property("ADBE Anchor Point"); }
  function also(name) { return function () { return this[name]; }; }
  shortcuts(Layer, {
    anchorPoint: aimedAt, pointOfInterest: aimedAt, zRotation: also("rotation"), Transform: also("transform"),
    Position: also("position"), Scale: also("scale"), Rotation: also("rotation"), Orientation: also("orientation"),
    Opacity: also("opacity"), Marker: also("marker"),
  });
  shortcuts(AVLayer, { audioLevels: function () { return this.audio.audioLevels; }, Audio: also("audio") });
  shortcuts(TextLayer, { Text: also("text") });
  shortcuts(ShapeLayer, { Contents: also("content") });
  MATERIAL_OPTIONS.forEach(function (d) {
    var material = {};
    material[d[3]] = function () { return materialGroup(this)[d[3]]; };
    if (d[3] !== "appearsInReflections") shortcuts(AVLayer, material);
  });
  // What AE 26.2.1 refuses on a locked layer; a script changes everything
  // else of it: properties, keyframes, effects, masks, text, shapes, markers,
  // the other switches.
  function refuseLocked(proto, members, methods) {
    var locked = function (layer, what, name) {
      if (layer.locked)
        throw new Error("After Effects error: Unable to " + what + " \u201c" + name + "\u201d on layer \u201c" + layer.name + "\u201d, because the layer is locked.");
    };
    members.split(" ").forEach(function (name) {
      var d = Object.getOwnPropertyDescriptor(proto, name), set = d.set;
      d.set = function (v) {
        locked(this, "set property", name);
        set.call(this, v);
      };
      Object.defineProperty(proto, name, d);
    });
    methods.split(" ").forEach(function (name) {
      var method = proto[name];
      if (method) proto[name] = function () {
        locked(this, "call method", name);
        return method.apply(this, arguments);
      };
    });
  }
  refuseLocked(Layer.prototype, "name comment startTime inPoint outPoint stretch parent",
    "remove moveToBeginning moveToEnd moveBefore moveAfter setParentWithJump");
  refuseLocked(AVLayer.prototype, "threeDLayer adjustmentLayer guideLayer blendingMode preserveTransparency " +
    "effectsActive collapseTransformation environmentLayer timeRemapEnabled trackMatteType", "");
  refuseLocked(TextLayer.prototype, "threeDPerChar", "");
  // Layer.matchName (AE 26.2.1: solids, nulls and pre-comps are AV layers).
  [[AVLayer, "ADBE AV Layer"], [TextLayer, "ADBE Text Layer"], [ShapeLayer, "ADBE Vector Layer"],
   [CameraLayer, "ADBE Camera Layer"], [LightLayer, "ADBE Light Layer"]].forEach(function (c) {
    Object.defineProperty(c[0].prototype, "_layerMatchName", { value: c[1] });
  });

  // ---- project and app ------------------------------------------------------

  function Project() {}
  function Application() {}
  var project = {
    get items() {
      return collection(function () { return itemsOf(null); }, itemFromRow, {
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
    get numItems() { return size(itemsOf(null)); },
    item: function (i) { return typeof i === "number" ? itemAt(itemsOf(null), i) : this.items[i]; },
    importPlaceholder: function (name, width, height, frameRate, duration) {
      inRange("importPlaceholder", 2, width, 4, 30000);
      inRange("importPlaceholder", 3, height, 4, 30000);
      return new FootageItem(newItem("placeholder", name, width, height, placeholder(frameRate, duration)));
    },
    itemByID: function (id) { var p = byId("itemByID", id); return p ? mkItem(p) : null; },
    layerByID: function (id) { var p = byId("layerByID", id); return p ? mkLayer(p) : null; },
    layerByPath: function (path) { return mkLayer(path); },
    get rootFolder() { return new FolderItem("/"); },
    get activeItem() {
      var c = H("context").activeComp;
      return c ? new CompItem(c) : null;
    },
    get selection() { return Array.from(selectedItems()).map(function (p) { return mkItem(p); }); },
    get file() { return null; },
    get bitsPerChannel() { return H("projectSettings").bitsPerChannel; },
    set bitsPerChannel(v) {
      if (typeof v !== "number" || v < 0 || v % 1 !== 0)
        throw new Error("After Effects error: Unable to set \u201cbitsPerChannel\u201d. " + v + " is not an unsigned integer.");
      if (v !== 8 && v !== 16 && v !== 32)
        throw new Error("After Effects error: Unable to set \u201cbitsPerChannel\u201d. Value is " + v + ". It can only be 8, 16 or 32.");
      H("setProjectSettings", { bitsPerChannel: v });
    },
    get linearBlending() { return H("projectSettings").linearBlending; },
    set linearBlending(v) { H("setProjectSettings", { linearBlending: !!v }); },
    // 0: Adobe's, 1: OCIO.
    get colorManagementSystem() { return H("projectSettings").ocio ? 1 : 0; },
    set colorManagementSystem(v) {
      if (v !== 0 && v !== 1) badValue("colorManagementSystem", NOT_AN_ENUM);
      H("setProjectSettings", { ocio: v === 1 });
    },
    get ocioConfigurationFile() { return H("projectSettings").ocioConfiguration; },
    set ocioConfigurationFile(v) { H("setProjectSettings", { ocioConfiguration: String(v) }); },
    get workingSpace() { return H("projectSettings").workingSpace; },
    // One it does not know is None to AE too, without a word.
    set workingSpace(v) {
      if (v === undefined) throw new Error("After Effects error: Unable to set \u201cworkingSpace\u201d. Value is undefined.");
      var name = String(v);
      H("setProjectSettings", { workingSpace: name });
      if (name !== "" && name !== "None" && this.workingSpace !== name)
        g.console.log(g.app.isoLanguage === "zh_CN" ? "Project.workingSpace：BAE 没有工作空间“" + name + "”，设成了“无”。"
          : "Project.workingSpace: BAE has no working space “" + name + "”; it is None now.");
    },
    get workingGamma() { return H("projectSettings").workingGamma; },
    // (AE 26.2.1 takes "2.2" and 2.2000001 too.)
    set workingGamma(v) {
      var g = Number(v);
      if (isNaN(g)) throw new Error("After Effects error: Unable to set \u201cworkingGamma\u201d. " + v + " is not a number.");
      var near = [2.2, 2.4].filter(function (k) { return Math.abs(k - g) < 1e-6; })[0];
      if (!near)
        throw new Error("After Effects error: Unable to set \u201cworkingGamma\u201d. Value is " + g.toFixed(2) + ". It can only be 2.2 or 2.4.");
      H("setProjectSettings", { workingGamma: near });
    },
    get linearizeWorkingSpace() { return H("projectSettings").linearizeWorkingSpace; },
    set linearizeWorkingSpace(v) { H("setProjectSettings", { linearizeWorkingSpace: !!v }); },
    get timeDisplayType() { return H("projectSettings").timeDisplay === "frames" ? 2013 : 2012; },
    set timeDisplayType(v) {
      if (v !== 2012 && v !== 2013) badValue("timeDisplayType", NOT_AN_ENUM);
      H("setProjectSettings", { timeDisplay: v === 2013 ? "frames" : "timecode" });
    },
    get expressionEngine() { return H("projectSettings").expressionEngine === "extendscript" ? "extendscript" : "javascript-1.0"; },
    set expressionEngine(v) {
      if (v !== "extendscript" && v !== "javascript-1.0") badValue("expressionEngine", "No engine exists for match name " + v + ".");
      H("setProjectSettings", { expressionEngine: v === "extendscript" ? v : "javascript" });
    },
    // Software, or the GPU this computer has.
    get gpuAccelType() { return H("projectSettings").gpu ? app.availableGPUAccelTypes[0] : 1816; },
    set gpuAccelType(v) {
      if ([1812, 1813, 1814, 1815, 1816].indexOf(v) < 0) badValue("gpuAccelType", NOT_AN_ENUM);
      H("setProjectSettings", { gpu: v !== 1816 });
    },
    importFile: function () { unsupported("Project.importFile"); },
    // AE: the project closes after the script (an empty untitled one stays);
    // CloseOptions say what happens to unsaved changes.
    close: function (options) {
      var changes = { 1212: "discard", 1213: "ask", 1214: "save" }[options];
      if (!changes) throw new Error("After Effects error: Unable to call \u201cclose\u201d because of parameter 1. The enum is of the incorrect type.");
      H("application", { op: "closeProject", args: { changes: changes } });
      return true;
    },
    save: function () { unsupported("Project.save"); },
  };
  Object.setPrototypeOf(project, Project.prototype);

  // Anonymous correlation ID for this script engine, never persisted.
  var welcomeSession;
  var app = {
    get project() { return project; },
    // Scripts check the After Effects version they run in: BAE answers as the
    // After Effects it matches (26.2.1); bae.version is BAE's own.
    get version() { return "26.2.1x2"; },
    get isoLanguage() { return H("locale"); },
    get language() { return this.isoLanguage === "zh_CN" ? g.Language.CHINESE : g.Language.ENGLISH; },
    // CCX welcome pages can query the local host without an IMS identity.
    getCCXUserJSONData: function () {
      var locale = this.isoLanguage;
      if (!welcomeSession) {
        welcomeSession = "xxxxxxxx-xxxx-4xxx-yxxx-xxxxxxxxxxxx".replace(/[xy]/g, function (digit) {
          var n = Math.floor(Math.random() * 16);
          return (digit === "x" ? n : (n & 3) | 8).toString(16);
        });
      }
      // No cloud sections or Adobe recent files are shared with a panel.
      return JSON.stringify({
        hostID: "AEFT", appId: "AEFT", appVersion: this.version,
        localeID: locale, language: locale.split("_")[0], appLocale: locale, appUILocale: locale,
        sessionGUID: welcomeSession, tabs: [{type: "recentfile", list: []}]
      });
    },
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
    scheduleTask: function (source, delay, repeat) {
      return H("scheduleTask", {source: String(source), delay: Math.max(0, Math.floor(Number(delay))), repeat: !!repeat});
    },
    cancelTask: function (id) { H("cancelTask", {id: Number(id)}); },
  };
  Object.setPrototypeOf(app, Application.prototype);

  // ---- globals --------------------------------------------------------------

  Object.defineProperty(app, "effects", {
    configurable: true,
    get: function () {
      var cache = reads();
      if (!cache.effectList) cache.effectList = H("effectList");
      return cache.effectList;
    },
  });
  Object.defineProperty(app, "activeViewer", {
    configurable: true,
    get: function () {
      return app.project.activeItem instanceof CompItem ? new Viewer(g.ViewerType.VIEWER_COMPOSITION) : null;
    },
  });
  g.app = app;
  // Whether this engine still has tasks of app.scheduleTask to run.
  g.__tasksLeft = function () { return H("tasksLeft", {}) === true; };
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
  g.LightType = Object.freeze({ PARALLEL: 4412, SPOT: 4413, POINT: 4414, AMBIENT: 4415, ENVIRONMENT: 4416 });
  g.FrameBlendingType = Object.freeze({ NO_FRAME_BLEND: 4012, FRAME_MIX: 4013, PIXEL_MOTION: 4014 });
  g.TimeDisplayType = Object.freeze({ TIMECODE: 2012, FRAMES: 2013 });
  g.FramesCountType = Object.freeze({ FC_START_0: 2612, FC_START_1: 2613, FC_TIMECODE_CONVERSION: 2614 });
  g.FeetFramesFilmType = Object.freeze({ MM16: 2412, MM35: 2413 });
  g.FootageTimecodeDisplayStartType = Object.freeze({ FTCS_USE_SOURCE_MEDIA: 2212, FTCS_START_0: 2213 });
  g.CloseOptions = Object.freeze({ DO_NOT_SAVE_CHANGES: 1212, PROMPT_TO_SAVE_CHANGES: 1213, SAVE_CHANGES: 1214 });
  g.ParagraphJustification = Object.freeze({ MULTIPLE_JUSTIFICATIONS: 7412, LEFT_JUSTIFY: 7413, RIGHT_JUSTIFY: 7414, CENTER_JUSTIFY: 7415, FULL_JUSTIFY_LASTLINE_LEFT: 7416, FULL_JUSTIFY_LASTLINE_RIGHT: 7417, FULL_JUSTIFY_LASTLINE_CENTER: 7418, FULL_JUSTIFY_LASTLINE_FULL: 7419 });
  // Measured in AE 26.2.
  g.ParagraphDirection = Object.freeze({ DIRECTION_LEFT_TO_RIGHT: 10212, DIRECTION_RIGHT_TO_LEFT: 10213 });
  g.AutoKernType = Object.freeze({ NO_AUTO_KERN: 11412, METRIC_KERN: 11413, OPTICAL_KERN: 11414 });
  g.LineJoinType = Object.freeze({ LINE_JOIN_MITER: 11812, LINE_JOIN_ROUND: 11813, LINE_JOIN_BEVEL: 11814 });
  g.BaselineDirection = Object.freeze({ BASELINE_WITH_STREAM: 11612, BASELINE_VERTICAL_ROTATED: 11613, BASELINE_VERTICAL_CROSS_STREAM: 11614 });
  g.FontBaselineOption = Object.freeze({ FONT_NORMAL_BASELINE: 11212, FONT_FAUXED_SUPERSCRIPT: 11213, FONT_FAUXED_SUBSCRIPT: 11214 });
  g.FontCapsOption = Object.freeze({ FONT_NORMAL_CAPS: 11012, FONT_SMALL_CAPS: 11013, FONT_ALL_CAPS: 11014, FONT_ALL_SMALL_CAPS: 11015 });
  g.LineOrientation = Object.freeze({ HORIZONTAL: 13212, VERTICAL_RIGHT_TO_LEFT: 13213, VERTICAL_LEFT_TO_RIGHT: 13214 });
  g.BoxAutoFitPolicy = Object.freeze({ NONE: 13412, HEIGHT_CURSOR: 13413, HEIGHT_PRECISE_BOUNDS: 13414, HEIGHT_BASELINE: 13415 });
  g.BoxVerticalAlignment = Object.freeze({ TOP: 12812, CENTER: 12813, BOTTOM: 12814, JUSTIFY: 12815 });
  g.BoxFirstBaselineAlignment = Object.freeze({ MINIMUM_VALUE_ROMAN: 13012, ASCENT: 13013, CAP_HEIGHT: 13014, LEADING: 13015, X_HEIGHT: 13016, EM_BOX: 13017, LEGACY_METRIC: 13018, MINIMUM_VALUE_ASIAN: 13019, TYPO_ASCENT: 13020 });
  g.LeadingType = Object.freeze({ ROMAN_LEADING_TYPE: 10812, JAPANESE_LEADING_TYPE: 10813 });
  g.ComposerEngine = Object.freeze({ LATIN_CJK_ENGINE: 10412, UNIVERSAL_TYPE_ENGINE: 10413 });
  g.DigitSet = Object.freeze({ DEFAULT_DIGITS: 12012, ARABIC_DIGITS: 12013, HINDI_DIGITS: 12014, FARSI_DIGITS: 12015, ARABIC_DIGITS_RTL: 12016 });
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
  g.BridgeTalk = {
    appName: "aftereffects",
    get appLocale() { return app.isoLanguage; },
    appVersion: app.version,
    appSpecifier: "aftereffects-" + parseInt(app.version, 10)
  };
  g.FolderItem = FolderItem;
  g.AVItem = AVItem;
  g.FootageItem = FootageItem;
  g.FootageSource = FootageSource;
  g.SolidSource = SolidSource;
  g.FileSource = FileSource;
  g.PlaceholderSource = PlaceholderSource;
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
  // QuickJS does not provide ExtendScript's source form of an object.
  if (typeof Object.prototype.toSource === "undefined") {
    var toSource = function () { return g.uneval(Object(this)); };
    Object.defineProperty(Object.prototype, "toSource", {
      value: toSource, writable: true, configurable: true
    });
    g.uneval = function (item) {
      var seen = new Set();
      function source(v) {
        if (v === undefined) return "(void 0)";
        if (typeof v === "string") return JSON.stringify(v);
        if (v === null || typeof v !== "object" || v instanceof RegExp) return String(v);
        if (seen.has(v)) return "{}";
        if (typeof v.toSource === "function" && v.toSource !== toSource) return v.toSource();
        if (v instanceof Date) return "(new Date(" + v.getTime() + "))";
        if (v instanceof String || v instanceof Number || v instanceof Boolean)
          return "(new " + v.constructor.name + "(" + source(v.valueOf()) + "))";
        seen.add(v);
        var text;
        if (Array.isArray(v)) text = "[" + v.map(source).join(", ") + "]";
        else {
          text = "{" + Object.keys(v).map(function (key) {
            var name = /^(?:[a-zA-Z_$][\w$]*|0|[1-9]\d*)$/.test(key) ? key : JSON.stringify(key);
            return name + ":" + source(v[key]);
          }).join(", ") + "}";
          if (seen.size === 1) text = "(" + text + ")";
        }
        seen.delete(v);
        return text;
      }
      return source(item);
    };
  }

  // QuickJS: match ExtendScript's locale lookup and numbered substitutions.
  if (typeof g.localize === "undefined") g.localize = function (value) {
    if (value && typeof value === "object") {
      var locale = g.$.locale, lang = locale.split("_")[0];
      value = value[locale] !== undefined ? value[locale] : value[lang] !== undefined ? value[lang] : value.en;
    }
    var args = arguments;
    return String(value).replace(/^\$\$\$\/[^=]*=/, "").replace(/%([1-9])/g, function (match, n) {
      return n < args.length ? String(args[n]) : match;
    });
  };
  g.alert = function (msg) { H("alert", { text: String(msg) }); };
  // ExtendScript's clearOutput(): empties the run's console log.
  g.clearOutput = function () { H("clearOutput"); };
  // No modal questions during a run: confirm answers "no", prompt the default.
  g.confirm = function (msg) { H("log", { text: "confirm: " + String(msg) + " → false" }); return false; };
  g.prompt = function (msg, def) { return def === undefined ? null : def; };
  var log = function () { H("log", { text: text(arguments) }); };
  g.console = { log: log, info: log, warn: log, error: log, debug: log };
  var localeOverride;
  // The native engine has its own `$`, AE's.
  if (typeof $ === "undefined") g.$ = {
    writeln: log,
    write: log,
    sleep: function () {},
    global: g,
    get os() { return H("os"); },
    get locale() { return localeOverride || app.isoLanguage; },
    set locale(value) { localeOverride = value === app.isoLanguage ? "" : String(value); },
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
  Object.assign(__lib, {
    group: group, namedGroup: namedGroup, item: mkItem, hide: hide, cachedRead: cachedRead, rename: rename,
    keyless: keyless, valueless: valueless,
  });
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
      // Locks hold, as they do there.
      invoke: function (id, params) { return H("invoke", { id: String(id), params: params || {}, own: true }); },
    },
  };
})(globalThis);

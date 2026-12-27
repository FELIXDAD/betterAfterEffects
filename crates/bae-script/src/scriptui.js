// ScriptUI objects live in the script runtime. Only the visible control tree
// crosses the host boundary, so callbacks retain their original closures.
(function (g) {
  "use strict";
  // The palettes a script has shown, in that order, and the panel it is docked in.
  var next = 0, windows = [], palettes = [], docked = null;
  var CONTROLS = /^(panel|tabbedpanel|tab|group|button|iconbutton|image|statictext|edittext|checkbox|radiobutton|dropdownlist|listbox|treeview|scrollbar|slider|progressbar)$/;

  // ---- images ----------------------------------------------------------------
  // A source is PNG bytes in a string (as scripts embed their icons), a path or a
  // File. Each gets a number; a tree sends the sources the host has not had yet.
  var imageIds = new Map(), imageList = [], imagesSent = 0;
  function imageSource(v) {
    if (typeof v === "object" && typeof v.fsName === "string") return { path: v.fsName };
    var s = String(v);
    if (s.charCodeAt(0) === 0x89 && s.substr(1, 3) === "PNG") return { data: s };
    return { path: s };
  }
  function imageId(v) {
    if (v === undefined || v === null) return null;
    var src = imageSource(v), key = src.data !== undefined ? "d" + src.data : "p" + src.path;
    if (!imageIds.has(key)) { imageIds.set(key, imageList.length); imageList.push(src); }
    return imageIds.get(key);
  }
  function ScriptUIImage(normal, disabled, pressed, rollover) {
    this.normal = normal;
    this.disabled = disabled;
    this.pressed = pressed;
    this.rollover = rollover;
  }
  // The states of an `image`/`icon` value: a ScriptUI image, or one source.
  function imageStates(v) {
    if (v === undefined || v === null || v === "") return null;
    var image = v instanceof ScriptUIImage ? v : new ScriptUIImage(v);
    var states = { normal: imageId(image.normal) };
    ["disabled", "pressed", "rollover"].forEach(function (k) {
      if (image[k] !== undefined && image[k] !== null) states[k] = imageId(image[k]);
    });
    return states;
  }

  // ---- graphics: the colors of a control ---------------------------------------
  function Graphics() {
    this.backgroundColor = null;
    this.foregroundColor = null;
    this.disabledBackgroundColor = null;
    this.disabledForegroundColor = null;
    this.font = null;
  }
  Graphics.prototype.BrushType = { SOLID_COLOR: 0, THEME_COLOR: 1 };
  Graphics.prototype.PenType = { SOLID_COLOR: 0, THEME_COLOR: 1 };
  Graphics.prototype.newBrush = function (type, color) { return { type: type, color: color }; };
  Graphics.prototype.newPen = function (type, color, lineWidth) {
    return { type: type, color: color, lineWidth: lineWidth };
  };
  // A solid brush or pen's color as [r, g, b, a] (0–1).
  function solid(paint) {
    if (!paint || paint.type !== 0 || !Array.isArray(paint.color)) return null;
    var c = paint.color;
    return [Number(c[0]) || 0, Number(c[1]) || 0, Number(c[2]) || 0, c.length > 3 ? Number(c[3]) : 1];
  }

  function Control(type, parent, text, options) {
    this.id = ++next;
    this.type = type.toLowerCase();
    this.parent = parent;
    // AE makes any other value a string (`add("edittext", b, 1)` shows "1").
    this.text = text === undefined || text === null || Array.isArray(text) ? "" : String(text);
    this.name = options && options.name || "";
    this.children = [];
    this.enabled = true;
    this.visible = true;
    this.orientation = this.type === "group" ? "row" : "column";
    this.alignChildren = this.type === "group" ? ["left", "center"] : ["left", "top"];
    // AE's spacing and margins; a panel without a parent is the docked root.
    var win = /^(dialog|palette|window)$/.test(this.type);
    this.spacing = win ? 15 : 10;
    this.margins = this.type === "group" ? 0 : win ? 15 : this.type !== "panel" ? 0 : parent ? [15, 10, 15, 10] : 5;
    this.layout = new LayoutManager(this);
    this.preferredSize = {width: -1, height: -1};
    this.minimumSize = {width: 0, height: 0};
    this.value = this.type === "checkbox" || this.type === "radiobutton" ? false : 0;
    this.items = [];
    this.minvalue = 0;
    this.maxvalue = 100;
    this._selection = null;
    this.properties = options || {};
    this.helpTip = "";
    this.image = null;
    var items = Array.isArray(text) ? text : this.properties.items;
    if (Array.isArray(items)) items.forEach(function (s) { this.add("item", s); }, this);
  }
  Object.defineProperty(Control.prototype, "icon", {
    get: function () { return this.image; },
    set: function (v) { this.image = v; }
  });
  Object.defineProperty(Control.prototype, "graphics", {
    get: function () { return this._graphics || (this._graphics = new Graphics()); }
  });
  Control.prototype.addEventListener = function (type, handler) {
    var listeners = this._listeners || (this._listeners = {});
    (listeners[type] || (listeners[type] = [])).push(handler);
  };
  Control.prototype.removeEventListener = function (type, handler) {
    var list = this._listeners && this._listeners[type];
    if (list) this._listeners[type] = list.filter(function (h) { return h !== handler; });
  };
  Object.defineProperty(Control.prototype, "window", {
    get: function () {
      var root = this;
      while (root.parent) root = root.parent;
      return root;
    }
  });
  // As if the user did it: a click on a checkbox or radio button changes it first (AE 26.2.1).
  Control.prototype.notify = function (event) {
    if (!event) event = /^(button|iconbutton|checkbox|radiobutton)$/.test(this.type) ? "onClick" : "onChange";
    if (event === "onClick" && this.type === "checkbox") this.value = !this.value;
    else if (event === "onClick" && this.type === "radiobutton") pick(this);
    else if (event === "onChange" && /^(button|iconbutton|checkbox|radiobutton)$/.test(this.type)) return;
    if (typeof this[event] === "function") this[event]();
    if (event === "onClick") listen(this, "click", g.ScriptUI.environment.keyboardState);
  };
  // A radio button that is on turns the others of its group off.
  function pick(button) {
    button.parent.children.forEach(function (other) { if (other.type === button.type) other.value = other === button; });
  }
  function listRoot(item) {
    while (item.type === "node") item = item.parent;
    return item;
  }
  function rows(owner, visibleOnly) {
    var result = [];
    owner.items.forEach(function (item) {
      result.push(item);
      if (item.type === "node" && (item.expanded || !visibleOnly)) result = result.concat(rows(item, visibleOnly));
    });
    return result;
  }
  Control.prototype.find = function (text) {
    var all = rows(this, false);
    for (var i = 0; i < all.length; i++) if (all[i].text === text) return all[i];
    return null;
  };
  function reindex(owner) {
    owner.items.forEach(function (item, i) { item.index = i; });
    var root = listRoot(owner);
    // Run the setter again to drop removed rows and preserve item identity.
    var selected = root.selection;
    if (selected) root.selection = selected;
  }
  Control.prototype.remove = function (what) {
    var list = /^(listbox|dropdownlist|treeview|node)$/.test(this.type);
    var entries = list ? this.items : this.children;
    var i = typeof what === "number" ? what : entries.indexOf(what);
    if (typeof what === "string") {
      for (var k = 0; k < entries.length; k++) if ((list ? entries[k].text : entries[k].name) === what) { i = k; break; }
    }
    if (i < 0 || i >= entries.length) return;
    var removed = entries.splice(i, 1)[0];
    if (list) reindex(this);
    else {
      if (this[removed.name] === removed) delete this[removed.name];
      if (this.selection === removed) this.selection = entries[0] || null;
    }
  };
  // Another choice in a list is told to the script, whoever made it: the user, the script itself,
  // or the row that is gone (AE 26.2.1; no other control tells of a value the script has set).
  var LISTS = /^(dropdownlist|listbox|treeview)$/;
  function alike(a, b) {
    a = [].concat(a || []);
    b = [].concat(b || []);
    return a.length === b.length && !a.some(function (item, i) { return item !== b[i]; });
  }
  Object.defineProperty(Control.prototype, "selection", {
    get: function () { return this._selection; },
    set: function (v) {
      var entries = this.type === "tabbedpanel" ? this.children : this.type === "treeview" ? rows(this, false) : this.items;
      var values = Array.isArray(v) ? v : [v];
      var selected = entries.filter(function (entry, i) {
        return entry.type !== "separator" && (values.indexOf(i) >= 0 || values.indexOf(entry) >= 0);
      });
      var was = this._selection;
      this._selection = selected.length && this.properties.multiselect ? selected : selected[0] || null;
      if (LISTS.test(this.type) && typeof this.onChange === "function" && !alike(was, this._selection)) this.onChange();
    }
  });
  // An item of a list is its number in calculations, and its text in a sentence (AE 26.2.1).
  function itemNumber() { return this.index; }
  function itemText() { return this.text; }
  function addItem(owner, type, text, index) {
    var item = type === "node" ? new Control(type, owner, text) : { type: type, text: String(text), parent: owner };
    if (type === "node") {
      var expanded = false;
      Object.defineProperty(item, "expanded", {
        get: function () { return expanded; },
        set: function (value) {
          if (expanded === !!value) return;
          expanded = !!value;
          var tree = listRoot(owner), tell = expanded ? tree.onExpand : tree.onCollapse;
          if (typeof tell === "function") tell.call(tree, item);
        }
      });
    }
    item.subItems = [];
    if (type !== "node") {
      Object.defineProperty(item, "valueOf", { value: itemNumber });
      Object.defineProperty(item, "toString", { value: itemText });
    }
    for (var i = 1; i < owner.properties.numberOfColumns; i++) item.subItems.push({ text: "" });
    var root = listRoot(owner);
    Object.defineProperty(item, "selected", {
      get: function () {
        var s = root.selection;
        return Array.isArray(s) ? s.indexOf(item) >= 0 : s === item;
      },
      set: function (value) {
        if (this.selected === !!value) return;
        if (root.properties.multiselect) {
          var selected = root.selection || [];
          root.selection = value ? selected.concat([item]) : selected.filter(function (other) { return other !== item; });
        } else root.selection = value ? item : null;
      }
    });
    if (typeof index === "number" && index >= 0 && index < owner.items.length) {
      owner.items.splice(index, 0, item);
      reindex(owner);
    } else {
      item.index = owner.items.length;
      owner.items.push(item);
    }
    return item;
  }
  function choose(control, index, keys) {
    var items = control.type === "treeview" ? rows(control, true) : control.items;
    var item = items[index];
    if (control.properties.multiselect && keys.shift && control._anchor) {
      var anchor = items.indexOf(control._anchor);
      if (anchor >= 0) {
        control.selection = items.slice(Math.min(anchor, index), Math.max(anchor, index) + 1);
        return;
      }
    }
    if (control.properties.multiselect && (keys.ctrl || keys.meta)) item.selected = !item.selected;
    else control.selection = item;
    control._anchor = item;
  }
  // ScriptUI resource strings are data, not executable JavaScript.
  // A named child has a type before its braces: "go: Button {text:'Go'}".
  function resource(parent, source) {
    var at = 0;
    function take(re) {
      var m = re.exec(source.slice(at));
      if (!m) return null;
      at += m[0].length;
      return m[1];
    }
    function need(re) {
      var value = take(re);
      if (value === null) throw new Error("invalid ScriptUI resource at " + at);
      return value;
    }
    function value(depth) {
      if (depth > 64) throw new Error("ScriptUI resource nested too deeply");
      var quoted = take(/^\s*("(?:[^"\\]|\\.)*"|'(?:[^'\\]|\\.)*')/);
      if (quoted !== null) return quoted.slice(1, -1).replace(/\\(.)/g, function (_, c) {
        return c === "n" ? "\n" : c === "r" ? "\r" : c === "t" ? "\t" : c;
      });
      if (take(/^\s*(\[)/)) {
        var list = [];
        while (!take(/^\s*(\])/)) {
          list.push(value(depth + 1));
          take(/^\s*(,)/);
        }
        return list;
      }
      var token = take(/^\s*([$\w.-]+)/);
      if (!take(/^\s*(\{)/)) {
        if (token === null) throw new Error("expected a ScriptUI value at " + at);
        if (token === "true" || token === "false") return token === "true";
        return isNaN(Number(token)) ? token : Number(token);
      }
      var fields = Object.create(null);
      while (!take(/^\s*(\})/)) {
        var key = need(/^\s*([$\w]+)\s*:/);
        fields[key] = value(depth + 1);
        take(/^\s*(,)/);
      }
      return token ? {kind: token, fields: fields} : fields;
    }
    function build(owner, spec) {
      var fields = spec.fields;
      var c = owner ? owner.add(spec.kind, fields.bounds, fields.text, fields.properties)
        : new Window(spec.kind, fields.text, fields.bounds, fields.properties);
      Object.keys(fields).forEach(function (key) {
        var v = fields[key];
        if (key === "__proto__") return;
        if (v && v.kind && v.fields) c[key] = build(c, v);
        else if (key === "items" && Array.isArray(v)) v.forEach(function (text) { c.add("item", text); });
        else if (key !== "properties" && key !== "text" && key !== "bounds") c[key] = v;
      });
      return c;
    }
    var spec = value(0);
    if (!spec || !spec.kind || /\S/.test(source.slice(at))) throw new Error("invalid ScriptUI resource");
    return build(parent, spec);
  }

  Control.prototype.removeAll = function () {
    this.items.length = 0;
    // (Only a dropdown tells of the choice that is gone with all its items.)
    if (this.type !== "dropdownlist") this._selection = null;
    reindex(this);
  };
  Control.prototype.add = function (type, bounds, text, options, maximum) {
    if (typeof type === "string" && type.indexOf("{") >= 0) return resource(this, type);
    type = String(type).toLowerCase();
    if (type === "item" || type === "node" || type === "separator") return addItem(this, type, bounds, text);
    if (!CONTROLS.test(type)) throw new Error("unknown ScriptUI control " + type);
    var picture = type === "iconbutton" || type === "image";
    var child = type === "panel" ? new Panel(text, this, options) : new Control(type, this, picture ? "" : text, options);
    if (picture) child.image = text;
    if (bounds) child.bounds = bounds;
    if (type === "slider" || type === "scrollbar" || type === "progressbar") {
      child.value = Number(text) || 0;
      child.minvalue = Number(options) || 0;
      child.maxvalue = maximum === undefined ? 100 : Number(maximum);
    }
    this.children.push(child);
    if (type === "tab" && !this.selection) this.selection = child;
    if (child.name) this[child.name] = child;
    return child;
  };
  // AE places a container's children only when asked: layout.layout(), or a
  // window's first show(). 1 is the automatic layout, which leaves alone a
  // container whose bounds the script set; 2 recalculates every container.
  function LayoutManager(container) { this._container = container; }
  LayoutManager.prototype.layout = function (recalculate) {
    this._container._layout = Math.max(this._container._layout || 0, recalculate ? 2 : 1);
    arrange(this._container, recalculate ? 2 : 1);
  };
  LayoutManager.prototype.resize = function () { this.layout(false); };

  // ---- sizes ----
  // The window lays itself out when it is shown. A script that asks where something is, or how
  // large, hears before that what AE makes of it (26.2.1 on a Mac, to a few pixels):
  // `size`, `location`, `bounds` and `windowBounds` are undefined until the first layout.
  function textWidth(text) {
    var most = 0;
    String(text).split("\n").forEach(function (line) {
      for (var i = 0, w = 0; i < line.length; i++) {
        var c = line.charAt(i);
        w += c > "\u2e7f" ? 12 : /[ijl.,:;'|! ]/.test(c) ? 3 : /[ftrI()\[\]-]/.test(c) ? 4 : /[mMW%@]/.test(c) ? 11.4 : /[A-Zw]/.test(c) ? 8 : /[0-9]/.test(c) ? 7.1 : 6.4;
      }
      most = Math.max(most, w);
    });
    return Math.round(most);
  }
  function lines(text, width) {
    var n = 0;
    String(text).split("\n").forEach(function (line) {
      var at = 0;
      n++;
      line.split(" ").forEach(function (word) {
        var w = textWidth(word + " ");
        if (at && at + w > width) { n++; at = 0; }
        at += w;
      });
    });
    return n;
  }
  // [width, height] of a control by itself.
  function natural(c) {
    var w = textWidth(c.text);
    switch (c.type) {
      case "button": return [Math.max(80, w + 28), 31];
      case "iconbutton": return [37, 37];
      case "image": return [0, 0];
      case "checkbox": case "radiobutton": return [w + 28, 23];
      case "edittext":
        var chars = c.characters || c.properties.characters;
        return c.properties.multiline ? [w + 32, 62] : [chars ? Math.round(chars * 6.4) + 22 : w ? w + 13 : 31, 27];
      case "slider": case "progressbar": return [100, 17];
      case "scrollbar": return [120, 16];
      case "dropdownlist": return [Math.max(42, 33 + Math.max.apply(null, [0].concat(c.items.map(function (i) { return textWidth(i.text); })))), 27];
      case "listbox": case "treeview":
        return [Math.max(20, 14 + Math.max.apply(null, [0].concat(c.items.map(function (i) { return textWidth(i.text); })))), Math.max(35, 26 + 20 * c.items.length)];
      default:
        // Several lines are 200 wide at most, broken between words.
        return c.properties.multiline ? [Math.min(200, w), 18 * (1 + lines(c.text, 200))] : [w, 19];
    }
  }
  function edges(node) { return Array.isArray(node.margins) ? node.margins : [node.margins, node.margins, node.margins, node.margins]; }
  function limited(node, size) {
    return [0, 1].map(function (i) {
      var side = i ? "height" : "width";
      var of = function (d, or) { return d ? Number(d[i] !== undefined ? d[i] : d[side]) : or; };
      return Math.min(Math.max(size[i], of(node.minimumSize, 0)), of(node.maximumSize, Infinity));
    });
  }
  function given(node) {
    var b = rect(node._bounds);
    return node._size || (b ? [b[2], b[3]] : null);
  }
  // How large `node` wants to be. A size the script gave holds; a container's not when all are
  // recalculated (`mode` 2).
  function wanted(node, mode) {
    var container = CONTAINERS.test(node.type), m = edges(node), size = [0, 0], main = node.orientation === "row" ? 0 : 1;
    if (container) {
      node.children.forEach(function (c, i) {
        var s = wanted(c, mode);
        size[1 - main] = Math.max(size[1 - main], s[1 - main]);
        size[main] = stacked(node) ? Math.max(size[main], s[main]) : size[main] + s[main] + (i ? node.spacing : 0);
      });
      size = [size[0] + m[0] + m[2], size[1] + m[1] + m[3] + (node.type === "tabbedpanel" ? 34 : 0)];
    } else size = natural(node);
    if (container && mode === 2) node._size = null;
    var asked = preferred(node), fixed = given(node);
    if (asked) size = [asked[0] || size[0], asked[1] || size[1]];
    return node._wanted = fixed && !(container && mode === 2) ? fixed.slice() : limited(node, size);
  }
  function stacked(node) { return node.orientation === "stack" || node.type === "tabbedpanel"; }
  // Where a child goes on an axis (0: across, 1: down): "left", "center", "right", "fill" …
  function side(node, child, axis) {
    var a = child.alignment || node.alignChildren, word = Array.isArray(a) ? a[axis] : a;
    return (axis ? /^(top|center|bottom|fill)$/ : /^(left|center|right|fill)$/).test(word) ? word : "";
  }
  function place(node, x, y, width, height, mode) {
    node._box = [x, y, width, height];
    if (!CONTAINERS.test(node.type) || mode === 1 && node.parent && node._bounds) return;
    var m = edges(node), main = node.orientation === "row" ? 0 : 1, stack = stacked(node), at = m[main];
    var inside = [width - m[0] - m[2], height - m[1] - m[3]], left = inside[main], filling = 0;
    node.children.forEach(function (c, i) {
      left -= c._wanted[main] + (i ? node.spacing : 0);
      if (side(node, c, main) === "fill") filling++;
    });
    node.children.forEach(function (c) {
      var size = c._wanted.slice(), from = [];
      [0, 1].forEach(function (axis) {
        var word = side(node, c, axis), row = axis === main && !stack;
        if (word === "fill") size[axis] = Math.max(0, row ? Math.round(size[axis] + left / filling) : inside[axis]);
        var room = inside[axis] - size[axis];
        from[axis] = row ? at : m[axis] + (word === "center" ? Math.round(room / 2) : /right|bottom/.test(word) ? room : 0);
      });
      place(c, from[0], from[1], size[0], size[1], mode);
      if (!stack) at += size[main] + node.spacing;
    });
  }
  function arrange(node, mode) {
    var size = wanted(node, mode), b = rect(node._bounds) || node._box || [0, 0];
    if (mode === 1 && b.length === 4) size = [b[2], b[3]];
    place(node, b[0], b[1], size[0], size[1], mode);
  }
  // `size`, `location` and `bounds`: numbers by name and by place, which change the control when
  // they are set.
  var NAMES = { size: ["width", "height"], location: ["x", "y"], bounds: ["left", "top", "right", "bottom", "x", "y", "width", "height"] };
  function boxOf(c) { return c._box || rect(c._bounds) || (c._size ? [undefined, undefined].concat(c._size) : null); }
  function move(c, name, v) {
    var b = (boxOf(c) || [0, 0, 0, 0]).map(function (n) { return n || 0; });
    v = Number(v);
    if (name === "x" || name === "y") b[name === "x" ? 0 : 1] = v;
    else if (name === "width" || name === "height") b[name === "width" ? 2 : 3] = v;
    else if (name === "right" || name === "bottom") b[name === "right" ? 2 : 3] = v - b[name === "right" ? 0 : 1];
    else {
      var i = name === "left" ? 0 : 1;
      b[i + 2] += b[i] - v;
      b[i] = v;
    }
    if (c._box) c._box = b;
    if (/x|y|left|top/.test(name) && !c._bounds) return;
    if (c._bounds) c._bounds = [b[0], b[1], b[0] + b[2], b[1] + b[3]];
    else c._size = [b[2], b[3]];
  }
  Object.keys(NAMES).forEach(function (what) {
    var names = NAMES[what], count = what === "bounds" ? 4 : 2;
    Object.defineProperty(Control.prototype, what, {
      configurable: true,
      get: function () {
        var c = this, b = boxOf(c), o = {};
        if (!b || b[what === "size" ? 2 : 0] === undefined) return undefined;
        function read(name) {
          var b = boxOf(c), i = { x: 0, y: 1, left: 0, top: 1, width: 2, height: 3 }[name];
          return i !== undefined ? b[i] : name === "right" ? b[0] + b[2] : b[1] + b[3];
        }
        names.forEach(function (name, i) {
          var d = { get: function () { return read(name); }, set: function (v) { move(c, name, v); } };
          Object.defineProperty(o, name, d);
          if (i < count) Object.defineProperty(o, i, d);
        });
        Object.defineProperty(o, "length", { value: count });
        Object.defineProperty(o, "toString", { value: function () { return names.slice(0, count).map(read).join(","); } });
        return o;
      },
      set: function (v) {
        if (what === "bounds") {
          this._bounds = v;
          var b = rect(v);
          if (this._box && b) this._box = b;
          return;
        }
        for (var i = 0; v && i < 2; i++) move(this, names[i], v[i] !== undefined ? v[i] : v[names[i]]);
      }
    });
  });
  // In the window's own coordinates.
  Object.defineProperty(Control.prototype, "windowBounds", {
    configurable: true,
    get: function () {
      var b = boxOf(this) || [0, 0, 0, 0], x = 0, y = 0;
      for (var c = this; c.parent; c = c.parent) {
        var at = boxOf(c) || [0, 0];
        x += at[0] || 0;
        y += at[1] || 0;
      }
      return { left: x, top: y, right: x + b[2], bottom: y + b[3], x: x, y: y, width: b[2], height: b[3] };
    }
  });
  function Panel(text, parent, options) { Control.call(this, "panel", parent || null, text, options); }
  Panel.prototype = Object.create(Control.prototype);
  Panel.prototype.constructor = Panel;
  function Window(type, title, bounds, options) {
    if (typeof type === "string" && type.indexOf("{") >= 0) return resource(null, type);
    Control.call(this, type, null, title, options);
    if (bounds) this.bounds = bounds;
    if (!/^(dialog|palette|window)$/.test(this.type)) throw new Error("unknown ScriptUI window type");
    windows.push(this);
  }
  Window.prototype = Object.create(Control.prototype);
  Window.prototype.constructor = Window;
  Window.prototype.center = function () {};
  Window.prototype.close = Panel.prototype.close = function (result) {
    this._result = result === undefined ? 0 : Number(result);
    this.visible = false;
  };
  // [left, top, width, height] of bounds: [l, t, r, b], {x, y, width, height}
  // or {left, top, right, bottom}.
  function rect(b) {
    if (!b) return null;
    if (b.width !== undefined) return [Number(b.x) || 0, Number(b.y) || 0, Number(b.width), Number(b.height)];
    var l = b.left !== undefined ? b : { left: b[0], top: b[1], right: b[2], bottom: b[3] };
    if (l.right === undefined) return null;
    return [Number(l.left), Number(l.top), l.right - l.left, l.bottom - l.top];
  }
  function preferred(node) {
    var p = node.preferredSize;
    if (!p) return null;
    var w = Number(p[0] !== undefined ? p[0] : p.width), h = Number(p[1] !== undefined ? p[1] : p.height);
    // A negative dimension asks for the control's natural size.
    return w > 0 || h > 0 ? [w > 0 ? w : 0, h > 0 ? h : 0] : null;
  }
  var CONTAINERS = /^(dialog|palette|window|panel|tabbedpanel|tab|group)$/;
  // `mode` is the layout that reached this node (see LayoutManager). Without
  // one, children sit at their bounds and those without bounds are not shown.
  function snapshot(node, nodes, mode) {
    nodes[node.id] = node;
    mode = Math.max(mode, node._layout || 0);
    var box = rect(node._bounds), container = CONTAINERS.test(node.type);
    var flow = container && (mode === 2 || mode === 1 && (!box || !node.parent));
    var margins = Array.isArray(node.margins) ? node.margins : Array(4).fill(node.margins);
    var listeners = node._listeners || {}, gr = node._graphics;
    var props = node.properties || {};
    var tabs = node.type === "tabbedpanel", tree = node.type === "treeview";
    var items = tabs ? node.children : tree ? rows(node, true) : node.items;
    var selection = node.selection;
    return {id: node.id, type: node.type, text: String(node.text), enabled: !!node.enabled,
      orientation: node.orientation, alignChildren: node.alignChildren, margins: margins, spacing: node.spacing,
      value: node.value, min: node.minvalue, max: node.maxvalue,
      items: items.map(function (i) {
        if (i.type === "separator") return null;
        if (tree) {
          var depth = 0;
          for (var p = i.parent; p !== node; p = p.parent) depth++;
          return {text: i.text, depth: depth, expanded: i.expanded};
        }
        return i.subItems ? [i.text].concat(i.subItems.map(function (cell) { return cell.text; })).join("  ") : i.text;
      }),
      selection: Array.isArray(selection) ? selection.map(function (i) { return items.indexOf(i); })
        : selection && items.indexOf(selection),
      multiline: !!props.multiline, readonly: !!props.readonly, password: !!props.noecho,
      translate: !!node._translate,
      icon: imageStates(node.image), tip: String(node.helpTip || ""),
      size: node._size || preferred(node) || (box && !(flow && mode === 2) ? [box[2], box[3]] : null),
      at: box && [box[0], box[1]], flow: flow,
      border: node.type === "panel" && !!node.parent && props.borderStyle !== "none",
      justify: node.justify || props.justify || null, characters: node.characters || props.characters || null,
      flat: props.style === "toolbutton", toggle: !!props.toggle,
      background: gr ? solid(gr.backgroundColor) : null, foreground: gr ? solid(gr.foregroundColor) : null,
      hover: !!((listeners.mouseover && listeners.mouseover.length) || (listeners.mouseout && listeners.mouseout.length)),
      children: node.children.filter(function (c) { return c.visible && (tabs ? c === node.selection : flow || rect(c._bounds)); })
        .map(function (c) { return snapshot(c, nodes, flow ? mode : 0); })
    };
  }
  // The image sources the host has not had yet ({number: source}).
  function newImages() {
    var out = {};
    for (; imagesSent < imageList.length; imagesSent++) out[imagesSent] = imageList[imagesSent];
    return out;
  }
  function listen(c, type, event) {
    var list = c._listeners && c._listeners[type];
    if (!list) return;
    var e = { type: type, target: c, currentTarget: c, shiftKey: event.shiftKey, altKey: event.altKey,
      ctrlKey: event.ctrlKey, metaKey: event.metaKey, button: 0, detail: 1, eventPhase: 2 };
    list.slice().forEach(function (h) { h.call(c, e); });
  }
  function describe(e) {
    if (!(e instanceof Error)) return "Error: " + String(e);
    // ExtendScript errors carry their line; QuickJS's name it in the stack.
    var line = typeof e.line === "number" ? [null, e.line] : /script:(\d+)/.exec(e.stack || "");
    return (e.name || "Error") + (line ? " at line " + line[1] : "") + ": " + e.message;
  }
  // Waits for what the user does with `root` and the other windows there are: until a dialog is
  // closed, else until the last palette is. `error`: one to tell with the window.
  function interact(root, error) {
    if (typeof __uiWait !== "function") throw new Error("ScriptUI needs an interactive script host");
    var dialog = root.type === "dialog";
    function open() {
      palettes = palettes.filter(function (w) { return w.visible; });
      if (!root.visible && !dialog && palettes.length) root = palettes[0];
      return root.visible;
    }
    root.visible = true;
    if (error === undefined) error = null;
    while (open()) {
      var nodes = {}, tree = snapshot(root, nodes, 0);
      var others = palettes.concat(docked && docked.visible ? [docked] : []).filter(function (w) { return w !== root; });
      if (others.length) tree.others = others.map(function (w) { return snapshot(w, nodes, 0); });
      tree.images = newImages();
      // A callback error is reported for that event; the window stays usable, as in AE.
      if (error !== null) { tree.error = error; error = null; }
      var event = JSON.parse(__uiWait(JSON.stringify(tree)));
      if (event.close) { (nodes[event.id] || root).close(2); continue; }
      if (event.task !== undefined) {
        try { (0, eval)(event.task); } catch (e) {
          if (!open()) throw e;
          error = describe(e);
        }
        continue;
      }
      var keys = event.modifiers || {};
      g.ScriptUI.environment.keyboardState = { shiftKey: !!keys.shift, altKey: !!keys.alt,
        ctrlKey: !!keys.ctrl, metaKey: !!keys.meta, keyName: null };
      var c = nodes[event.id];
      if (!c || !c.enabled) continue;
      if (event.kind === "mouseover" || event.kind === "mouseout") {
        try { listen(c, event.kind, g.ScriptUI.environment.keyboardState); } catch (e) {
          if (!open()) throw e;
          error = describe(e);
        }
        continue;
      }
      if (c.type === "iconbutton" && c.properties && c.properties.toggle) c.value = !c.value;
      if (c.type === "edittext") {
        // Typing is onChanging; onChange comes on Enter or focus loss after an edit.
        c.text = event.value;
        if (event.kind === "onChanging") c._edited = true;
        else if (event.kind === "onChange" && !c._edited) continue;
        else c._edited = false;
      }
      else if (c.type === "tabbedpanel") c.selection = event.value;
      else if (c.type === "checkbox" || c.type === "radiobutton" || c.type === "slider" || c.type === "scrollbar") c.value = event.value;
      if (c.type === "radiobutton" && c.value) pick(c);
      var fn = c[event.kind];
      // (The choice, or the branch, itself tells the script.)
      if (event.kind === "onExpand" || event.kind === "onCollapse") {
        fn = function () { rows(c, true)[event.value].expanded = event.kind === "onExpand"; };
      }
      if (event.kind === "onChange" && LISTS.test(c.type)) {
        fn = function () { if (c.type === "dropdownlist") c.selection = event.value; else choose(c, event.value, keys); };
      }
      var clicks = event.kind === "onClick" && c._listeners && c._listeners.click && c._listeners.click.length;
      if (typeof fn === "function" || clicks) {
        try {
          if (typeof fn === "function") fn.call(c);
          if (clicks) listen(c, "click", g.ScriptUI.environment.keyboardState);
        } catch (e) {
          if (!open()) throw e;
          error = describe(e);
        }
      }
      else if (event.kind === "onClick" && c.type === "button") {
        var name = (c.name || c.text).toLowerCase();
        if (name === "ok" || name === "cancel") c.window.close(name === "ok" ? 1 : 2);
      }
    }
    return root._result;
  }
  Panel.prototype.show = function () {
    this.visible = true;
    this.layout.layout(false);
  };
  Window.prototype.show = function () {
    this.layout.layout(false);
    if (typeof this.onShow === "function") this.onShow();
    if (this.type === "dialog") return interact(this);
    if (palettes.indexOf(this) < 0) palettes.push(this);
    this.visible = true;
  };
  Control.prototype.show = function () { this.visible = true; };
  Control.prototype.hide = function () { this.visible = false; };
  // The window of that type and title the script has made, open or not (AE 26.2.1).
  Window.find = function (type, title) {
    return windows.filter(function (w) { return w.type === type && w.text === String(title); })[0] || null;
  };
  g.Window = Window;
  g.Panel = Panel;
  g.ScriptUI = {
    newImage: function (normal, disabled, pressed, rollover) {
      return new ScriptUIImage(normal, disabled, pressed, rollover);
    },
    newFont: function (name, style, size) { return { name: String(name), style: style, size: size }; },
    environment: { keyboardState: { shiftKey: false, altKey: false, ctrlKey: false, metaKey: false, keyName: null } },
    FontStyle: { REGULAR: 0, BOLD: 1, ITALIC: 2, BOLDITALIC: 3 }
  };
  // The tasks of app.scheduleTask run where the functions are that they call: a
  // script without windows (any more) waits here for those that are to come.
  function runTasks(error) {
    while (g.__tasksLeft()) {
      var tree = { type: "background" };
      if (error !== null) { tree.error = error; error = null; }
      var event = JSON.parse(__uiWait(JSON.stringify(tree)));
      if (event.task === undefined) continue;
      try { (0, eval)(event.task); } catch (e) { error = describe(e); }
    }
    if (error !== null) throw new Error(error);
  }
  // The script has ended, with `error` (or null). False: there is no window and no
  // task, so nobody has told the error.
  g.__finishUI = function (panel, error) {
    docked = panel && panel.children.length ? panel : null;
    var root = docked || palettes.filter(function (w) { return w.visible; })[0] || null;
    if (!root && !g.__tasksLeft()) return false;
    if (root) { interact(root, error); error = null; }
    runTasks(error);
    return true;
  };
  // confirm/prompt windows; the host translates the default title and the buttons.
  g.__scriptQuestion = function (type, message, initial, title) {
    var dialog = new Window("dialog", title ? String(title) : type === "prompt" ? "Prompt" : "Confirm");
    dialog._translate = !title;
    dialog.add("statictext", undefined, String(message));
    var field = type === "prompt" ? dialog.add("edittext", undefined, String(initial || "")) : null;
    var row = dialog.add("group");
    row.add("button", undefined, "OK", {name: "ok"})._translate = true;
    row.add("button", undefined, "Cancel", {name: "cancel"})._translate = true;
    var ok = dialog.show() === 1;
    return field ? (ok ? field.text : null) : ok;
  };
})(globalThis);

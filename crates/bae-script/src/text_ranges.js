// Parts of a TextDocument (AE 24.3): `characterRange`, `paragraphRange` and
// `composedLineRange`. What a script writes on one is in the document at once,
// and in the project with `setValue`. A range is two places in the text, which
// stay when the text changes; `-1` is its end. Measured in AE 26.2.1.
(function (g) {
  "use strict";
  var H = __lib.host, text = __lib.text;
  function fail(why) { throw new Error("After Effects error: " + why); }
  function badCall(method, parameter, why) {
    fail("Unable to call \u201c" + method + "\u201d because of parameter " + parameter + ". " + why);
  }
  function outside(what) { fail("The " + what + " range is out of bounds of the TextDocument."); }
  function unsigned(method, parameter, v) {
    if (typeof v !== "number" || v % 1 !== 0 || v < 0) badCall(method, parameter, v + " is not an unsigned integer.");
    return v;
  }
  // The start and end of a call; without an end, one.
  function ends(method, args) {
    if (args.length < 1 || args.length > 2)
      fail("Unable to call \u201c" + method + "\u201d because the call requires between 1 and 2 parameters.");
    var start = unsigned(method, 1, args[0]), end = args.length < 2 ? start + 1 : args[1];
    if (end === undefined) badCall(method, 2, "Value is undefined.");
    if (typeof end !== "number" || end % 1 !== 0) badCall(method, 2, end + " is not an integer.");
    return [start, end];
  }
  // A new TextDocument is of no layer: AE has no ranges of it.
  function ofLayer(doc) {
    if (!doc._doc) fail("Unable to set value as it is not associated with a layer.");
  }

  // `ends(doc)`: where it is now, as positions, or nothing when the text has no
  // such place any more.
  function range(cls, doc, called, at) {
    var r = Object.create(cls.prototype);
    Object.defineProperties(r, { _d: { value: doc }, _at: { value: at }, _s: { value: cls.name + "(" + called.join(",") + ")" } });
    return r;
  }
  function placed(r) { return r._at() || outside(r._what); }
  function part(r) {
    var at = placed(r);
    return { _doc: text.now(r._d), _range: at };
  }
  function change(r, set) { text.become(r._d, H("textWrite", Object.assign(part(r), set))); }
  function define(cls, what, extra) {
    Object.defineProperty(cls.prototype, "_what", { value: what });
    var own = Object.assign({
      characterStart: function () { return placed(this)[0]; },
      characterEnd: function () { return placed(this)[1]; },
      isRangeValid: function () { return !!this._at(); },
    }, extra);
    Object.keys(own).forEach(function (name) { member(cls, name, own[name]); });
    cls.prototype.toString = function () { return this._s; };
    g[cls.name] = cls;
  }
  function member(cls, name, get, set) {
    Object.defineProperty(cls.prototype, name, {
      configurable: true, enumerable: true, get: get,
      set: set || function () { fail("Unable to set \u201c" + name + "\u201d. It is a readOnly attribute."); },
    });
  }
  function none(name) { return function () { throw new Error(name + " has no constructor."); }; }
  function named(name) { return Object.defineProperty(none(name), "name", { value: name }); }
  var CharacterRange = named("CharacterRange"), ParagraphRange = named("ParagraphRange"),
    ComposedLineRange = named("ComposedLineRange");

  // ---- characters -----------------------------------------------------------

  function characters(doc, called) {
    return range(CharacterRange, doc, called, function () {
      var length = doc.text.length, end = called[1] === -1 ? length : called[1];
      return called[0] <= end && end <= length ? [called[0], end] : null;
    });
  }
  define(CharacterRange, "character index");
  // What the range is alike in; of the rest, and of automatic kerning and
  // leading, AE says nothing (undefined).
  function said(r) {
    var at = part(r), key = at._doc + "|" + at._range;
    if (r._key !== key) {
      Object.defineProperty(r, "_key", { value: key, writable: true, configurable: true });
      Object.defineProperty(r, "_said", { value: H("textRead", at), writable: true, configurable: true });
    }
    return r._said;
  }
  Object.keys(text.fields).forEach(function (name) {
    member(CharacterRange, name, function () { return said(this)[name]; }, function (v) {
      placed(this);
      v = text.fields[name](v, name);
      if (v === undefined) return;
      var set = {};
      set[name] = v;
      if (name === "leading") set.leading = Math.max(0.01, v);
      if (name === "autoLeading" && !v) {
        if (said(this).autoLeading === false) return;
        set = { leading: 0.01 };
      }
      change(this, set);
    });
  });
  ["allCaps", "smallCaps", "superscript", "subscript"].forEach(function (name) {
    member(CharacterRange, name, function () { return said(this)[name]; });
  });
  // The font by its other names, as the TextDocument has it.
  function font(r) {
    var name = said(r).font;
    if (name === undefined) return undefined;
    var doc = new g.TextDocument();
    doc._v.font = name;
    return doc.fontObject;
  }
  member(CharacterRange, "fontObject", function () { return font(this); }, function (v) {
    var doc = new g.TextDocument();
    doc.fontObject = v;
    this.font = doc.font;
  });
  [["fontFamily", "familyName"], ["fontStyle", "styleName"], ["fontLocation", "location"]].forEach(function (n) {
    member(CharacterRange, n[0], function () { var f = font(this); return f && f[n[1]]; });
  });
  member(CharacterRange, "text", function () {
    var at = placed(this);
    return this._d.text.slice(at[0], at[1]);
  }, function (v) {
    placed(this);
    if (v === undefined) fail("Unable to set \u201ctext\u201d. Value is undefined.");
    change(this, { text: String(v) });
  });
  // The other range's characters and their styles; the paragraphs stay as they are.
  CharacterRange.prototype.pasteFrom = function (from) {
    if (arguments.length !== 1) fail("Unable to call \u201cpasteFrom\u201d because the call requires 1 parameter.");
    if (!(from instanceof CharacterRange)) badCall("pasteFrom", 1, from + " is not of the correct type.");
    var source = part(from);
    text.become(this._d, H("textPaste", Object.assign(part(this), { from: source })));
  };
  CharacterRange.prototype.resetCharStyle = function () { change(this, { resetCharStyle: true }); };
  CharacterRange.prototype.resetParagraphStyle = function () { change(this, { resetParagraphStyle: true }); };

  // ---- paragraphs and lines -------------------------------------------------

  function paragraphs(doc) {
    var s = doc.text, starts = [0], out = [], i;
    for (i = 0; i < s.length; i++)
      if (s[i] === "\n" || s[i] === "\r" && s[i + 1] !== "\n") starts.push(i + 1);
    for (i = 0; i < starts.length; i++) out.push([starts[i], i + 1 < starts.length ? starts[i + 1] : s.length]);
    return out;
  }
  // The lines are those of the text as it was read (AE); it may have become
  // shorter since.
  function lines(doc) {
    ofLayer(doc);
    if (!doc._lines) Object.defineProperty(doc, "_lines", { value: H("textLines", { _doc: doc._read }) });
    var length = doc.text.length;
    return doc._lines.map(function (l) { return [Math.min(l[0], length), Math.min(l[1], length)]; });
  }
  function spanning(list, start, end) {
    return start < end && end <= list.length ? [list[start][0], list[end - 1][1]] : null;
  }
  define(ParagraphRange, "paragraph index");
  define(ComposedLineRange, "composed line index");
  [ParagraphRange, ComposedLineRange].forEach(function (cls) {
    cls.prototype.characterRange = function () {
      if (arguments.length) fail("Unable to call \u201ccharacterRange\u201d because the call requires 0 parameters.");
      return characters(this._d, placed(this));
    };
  });
  function containing(method, list, what) {
    return function (at) {
      ofLayer(this);
      if (arguments.length !== 1) fail("Unable to call \u201c" + method + "\u201d because the call requires 1 parameter.");
      unsigned(method, 1, at);
      if (at > this.text.length) fail("The character index is out of bounds of the TextDocument.");
      var all = list(this), found = all[all.length - 1];
      for (var i = 0; i < all.length; i++) if (at < all[i][1]) { found = all[i]; break; }
      return { start: found[0], end: found[1] };
    };
  }
  Object.assign(g.TextDocument.prototype, {
    characterRange: function () {
      var called = ends("characterRange", arguments), r = characters(this, called);
      ofLayer(this);
      placed(r);
      return r;
    },
    paragraphRange: function () {
      var called = ends("paragraphRange", arguments), doc = this;
      ofLayer(doc);
      var r = range(ParagraphRange, doc, called, function () {
        var all = paragraphs(doc);
        return spanning(all, called[0], called[1] === -1 ? all.length : called[1]);
      });
      placed(r);
      return r;
    },
    composedLineRange: function () {
      var called = ends("composedLineRange", arguments), doc = this;
      var r = range(ComposedLineRange, doc, called, function () {
        var all = lines(doc), end = called[1] === -1 ? all.length : called[1];
        // Past the last one it is one line (AE).
        return called[0] < all.length && spanning(all, called[0], end > all.length ? called[0] + 1 : end);
      });
      placed(r);
      return r;
    },
    paragraphCharacterIndexesAt: containing("paragraphCharacterIndexesAt", paragraphs),
    composedLineCharacterIndexesAt: containing("composedLineCharacterIndexesAt", lines),
  });
  Object.defineProperty(g.TextDocument.prototype, "composedLineCount", {
    configurable: true, enumerable: true, get: function () { return this._doc ? lines(this).length : undefined; },
  });
})(globalThis);

// The installed fonts and those the project uses (AE 24): `app.fonts`, the
// Font objects of a TextDocument, `project.usedFonts` and `replaceFont`.
(function (g) {
  "use strict";
  var H = __lib.host, all = null, byName = new Map(), ids = new Map(), byId = [];
  function wrong(member, v) {
    throw new Error("After Effects error: Unable to " + member + " " + v + " is not of the correct type.");
  }
  // A face: the same object every time a script asks for it.
  function Font() {}
  function font(face) {
    var known = byName.get(face.postScriptName);
    if (known) return known;
    known = new Font();
    byId.push(known);
    Object.defineProperty(known, "_face", { value: face });
    ids.set(known, byId.length);
    byName.set(face.postScriptName, known);
    return known;
  }
  var MEMBERS = {
    fontID: function () { return ids.get(this); },
    // Variable fonts are used as they stand.
    designAxesData: none, designVector: none, designVectorIsDefault: none, otherFontsWithSameDict: none
  };
  function none() {}
  ["postScriptName", "familyName", "styleName", "fullName", "nativeFamilyName", "nativeStyleName", "nativeFullName",
    "location", "version", "technology", "type", "hasDesignAxes", "isSubstitute", "isFromAdobeFonts", "familyPrefix"
  ].forEach(function (name) { MEMBERS[name] = function () { return this._face[name]; }; });
  function getters(o, members) {
    Object.keys(members).forEach(function (name) {
      Object.defineProperty(o, name, { configurable: true, enumerable: true, get: members[name] });
    });
  }
  getters(Font.prototype, MEMBERS);
  Font.prototype.hasSameDict = function (other) { return other === this; };
  // The font a text names; one that is not installed is a substitute.
  function named(name) { return byName.get(name) || font(H("fonts", { name: name })); }
  function used() { return H("usedFonts"); }
  function Fonts() {}
  getters(Fonts.prototype, {
    allFonts: function () {
      all = all || H("fonts", {}).map(function (family) { return family.map(font); });
      return all.map(function (family) { return family.slice(); });
    },
    missingOrSubstitutedFonts: function () {
      return used().map(function (u) { return named(u.font); }).filter(function (f) { return f.isSubstitute; });
    },
    fontsWithDefaultDesignAxes: function () {
      return [].concat.apply([], this.allFonts).filter(function (f) { return f.hasDesignAxes; });
    },
    fontsDuplicateByPostScriptName: function () { return []; },
    favoriteFontFamilyList: function () { return []; },
    mruFontFamilyList: function () { return []; },
    fontServerRevision: function () { return 1; }
  });
  Fonts.prototype.getFontsByPostScriptName = function (name) {
    var f = named(String(name));
    return f.isSubstitute || f.postScriptName !== String(name) ? [] : [f];
  };
  Fonts.prototype.getFontsByFamilyNameAndStyleName = function (family, style) {
    return H("fonts", { family: String(family) }).map(font).filter(function (f) {
      return f.familyName === String(family) && f.styleName === String(style);
    });
  };
  Fonts.prototype.getFontByID = function (id) { return byId[id - 1]; };
  Fonts.prototype.pollForAndPushNonSystemFontFoldersChanges = function () { return false; };
  g.Font = Font;
  var fonts = new Fonts();
  getters(g.app, { fonts: function () { return fonts; } });

  // A TextDocument's font by its other names, and as an object.
  getters(g.TextDocument.prototype, {
    fontFamily: function () { return this.fontObject.familyName; },
    fontStyle: function () { return this.fontObject.styleName; },
    fontLocation: function () { return this.fontObject.location; }
  });
  Object.defineProperty(g.TextDocument.prototype, "fontObject", {
    configurable: true, enumerable: true,
    get: function () { return named(this.font); },
    set: function (v) {
      if (!(v instanceof Font)) wrong("set \u201cfontObject\u201d.", v);
      this.font = v.postScriptName;
    }
  });

  getters(g.app.project, {
    usedFonts: function () { return used().map(function (u) { return { font: named(u.font), usedAt: u.usedAt }; }); }
  });
  g.app.project.replaceFont = function (from, to) {
    [from, to].forEach(function (f, i) {
      if (!(f instanceof Font)) wrong("call \u201creplaceFont\u201d because of parameter " + (i + 1) + ".", f);
    });
    return H("replaceFont", { from: from.postScriptName, to: to.postScriptName });
  };
})(globalThis);

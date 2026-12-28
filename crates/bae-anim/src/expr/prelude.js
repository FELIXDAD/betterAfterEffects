// AE expression library for bae-anim. Evaluated once per QuickJS runtime.
//
// Host functions (implemented in Rust, see expr/mod.rs) live on `__h`:
//   __h.prop(c, l, prim, attr, t, pre) -> number[]   property value at comp time t
//   __h.vel(c, l, prim, attr, t, pre) -> number[]    AE velocity (see velocityAtTime)
//   __h.keys(c, l, prim, attr) -> {time, value}[]   in composition-time order
//   __h.layerIndex(c, nameOrIndex) -> number         0-based layer index or -1
//   __h.layerInfo(c, l) -> object                    path, name, inPoint, ... (__layerInfo)
//   __h.compInfo(c) -> object                        name, width, height, ... (__compInfo)
//   __h.compByName(name) -> number                   comp id or -1
//   __h.effect(c, l, nameOrIndex) -> object|null     effect path, active and layerControl
//   __h.param(c, l, effectPath, nameOrIndex) -> string|null   param attr name
//   __h.puppet(c, l, effectPath) -> object|null      a Puppet effect's engine (legacy) and pins
//                                                    (path, name, kind, mesh), top first
//   __h.mask(c, l, nameOrIndex) -> object|undefined  mask path, name, index, inverted
//   __h.tracker(c, l, nameOrIndex) -> object|undefined  motion tracker name, index, points
//                                                    (path, name)
//   __h.master(c, l, nameOrIndex) -> object|null     an Essential Property: own (the layer's
//                                                    attr) or the comp's (c, l, prim, attr)
//   __h.xform(c, l, t, kind, point) -> number[]      0 toComp 1 fromComp 2 toCompVec 3 fromCompVec
//                                                    4 toWorld 5 fromWorld 6 toWorldVec 7 fromWorldVec
//   __h.seed(c, l, prim, attr) -> number             stable per-property random seed
// `__now` is the expression's current comp time (seconds); posterizeTime changes it.

"use strict";
var __now = 0;

// AE random(), seedRandom() and wiggle() are deterministic. Only calls
// to the JS runtime's own random source need conservative invalidation.
Math.random = (function (draw) {
  return function random() { __h.untracked(); return draw(); };
})(Math.random);

// AE 26's messages (JavaScript engine) for names that do not resolve.
function __missing(what, name, orDeleted) {
  __h.untracked();
  return new Error(what + " named \u2018" + name + "\u2019 is missing or does not exist. It may have been renamed, moved, " +
    (orDeleted ? "or deleted" : "deleted") + ", or the name may have been mistyped");
}
function __noMember(name, cls) {
  __h.untracked();
  return new Error("property or method named \u2018" + name + "\u2019 in Class \u2018" + cls + "\u2019 is missing or does not exist. " +
    "It may have been renamed, moved, deleted, or the name may have been mistyped");
}

// ---- iteration (destructuring, spread, for…of) with AE's (V8's) errors ----
// AE's layers, comps, property groups and properties are functions: never
// iterable, and V8 calls their type "function".
function __aeFunction(v) {
  return typeof v === "function" || v instanceof Property || v instanceof Comp ||
    v instanceof __Transform || v instanceof MarkerProperty || v instanceof __TextAnimator ||
    v instanceof __TextSelector || (v instanceof String && typeof v.valueAtTime === "function");
}
// V8's call site from the value alone.
function __typeSite(v) {
  if (v === null) return "object null";
  if (__aeFunction(v)) return "function";
  var t = typeof v;
  if (t === "number" || t === "boolean") return t + " " + String(v);
  return t === "string" ? t + ' "' + v + '"' : t;
}
// `v` where it is iterated; `how` and `site` (from the rewrite) pick V8's
// wording for the site when it cannot be.
function __iter(v, how, site) {
  if (v != null && !__aeFunction(v) && typeof v[Symbol.iterator] === "function") return v;
  if (how === 3) site = __typeSite(v);
  else if (how === 4) site = String(v);
  throw new TypeError(site + (how === 1 ? " is not a function or its return value is not iterable"
    : how === 2 || how === 3 ? " is not iterable (cannot read property Symbol(Symbol.iterator))"
    : " is not iterable"));
}
// A spread argument of a call.
function __spreadArgs(v) {
  if (v == null) throw new TypeError(v + " is not iterable (cannot read property " + v + ")");
  if (!__aeFunction(v) && typeof v[Symbol.iterator] === "function") return v;
  throw new TypeError("Spread syntax requires ...iterable[Symbol.iterator] to be a function");
}

// ---- vector arithmetic (operator rewriting targets, AE semantics) ----
// Property objects stand for their value in arithmetic and library calls (AE).
function __val(a) {
  if (a === undefined) throw new Error("Undefined value used in expression (could be an out of range array subscript?)");
  if (a instanceof Property) return a.value;
  if (a !== null && typeof a === "object" && a.__isKey) return a.value;
  // `text.sourceText` (a String carrying the property's methods) is its text.
  if (a instanceof String) return a.valueOf();
  return a;
}
function __isArr(a) { return Array.isArray(a); }
// A value with the properties in its arrays read too (`[radius, radius]`).
function __deepVal(a) {
  a = __val(a);
  return __isArr(a) ? a.map(__deepVal) : a;
}
function __isNum(a) { return typeof a === "number" || typeof a === "boolean"; }
function $bm_sum(a, b) {
  a = __val(a); b = __val(b);
  if (__isNum(a) && __isNum(b)) return a + b;
  if (typeof a === "string" || typeof b === "string") return a + b;
  if (__isArr(a) && __isNum(b)) { a = a.slice(0); a[0] += b; return a; }
  if (__isNum(a) && __isArr(b)) { b = b.slice(0); b[0] = a + b[0]; return b; }
  if (__isArr(a) && __isArr(b)) {
    var n = Math.max(a.length, b.length), out = new Array(n);
    for (var i = 0; i < n; i++) out[i] = (i < a.length ? a[i] : 0) + (i < b.length ? b[i] : 0);
    return out;
  }
  return a + b;
}
function $bm_sub(a, b) {
  a = __val(a); b = __val(b);
  if (__isNum(a) && __isNum(b)) return a - b;
  if (__isArr(a) && __isNum(b)) { a = a.slice(0); a[0] -= b; return a; }
  if (__isNum(a) && __isArr(b)) { return b.map(function (x, i) { return (i === 0 ? a : 0) - x; }); }
  if (__isArr(a) && __isArr(b)) {
    var n = Math.max(a.length, b.length), out = new Array(n);
    for (var i = 0; i < n; i++) out[i] = (i < a.length ? a[i] : 0) - (i < b.length ? b[i] : 0);
    return out;
  }
  return a - b;
}
// AE's array operators report their errors without "Error: " (`[2,4] / 0`);
// mul() and div() keep it.
function __arithError(message, operator) {
  var e = new Error(message);
  if (operator) Object.defineProperty(e, "__bare", { value: true });
  return e;
}
function __mul(a, b, operator) {
  a = __val(a); b = __val(b);
  if (__isNum(a) && __isNum(b)) return a * b;
  if (__isArr(a) && __isNum(b)) return a.map(function (x) { return x * b; });
  if (__isNum(a) && __isArr(b)) return b.map(function (x) { return a * x; });
  // Two vectors do not multiply (AE).
  if (__isArr(a) && __isArr(b)) throw __arithError("one argument to mul() must be a scalar", operator);
  return a * b;
}
function $bm_mul(a, b) { return __mul(a, b, true); }
function $bm_div(a, b) {
  a = __val(a); b = __val(b);
  if (__isArr(a) || __isArr(b)) return __div(a, b, true);
  return a / b;
}
// % is JavaScript's, also for vectors ([5,7] % 3 is NaN in AE).
function $bm_mod(a, b) {
  a = __val(a); b = __val(b);
  return a % b;
}
function $bm_neg(a) {
  a = __val(a);
  if (__isArr(a)) return a.map(function (x) { return -x; });
  return -a;
}

// ---- vector math ----
function add(a, b) { return $bm_sum(a, b); }
function sub(a, b) { return $bm_sub(a, b); }
function mul(a, b) { return __mul(a, b, false); }
// div() wants a scalar divisor and refuses a division by zero (AE).
function __div(a, b, operator) {
  a = __val(a); b = __val(b);
  if (__isArr(b)) throw __arithError("second argument to div() must be a scalar", operator);
  var r = __isArr(a) ? a.map(function (x) { return x / b; }) : a / b;
  if (__isArr(r) ? r.some(function (x) { return !isFinite(x); }) : !isFinite(r)) {
    throw __arithError("invalid numeric result (divide by zero?)", operator);
  }
  return r;
}
function div(a, b) { return __div(a, b, false); }
function clamp(v, lo, hi) {
  v = __val(v); lo = __val(lo); hi = __val(hi);
  function bound(x, l, h) { return Math.min(Math.max(x, Math.min(l, h)), Math.max(l, h)); }
  if (!__isArr(v) && !__isArr(lo) && !__isArr(hi)) return bound(v, lo, hi);
  var n = Math.max(__isArr(v) ? v.length : 0, __isArr(lo) ? lo.length : 0, __isArr(hi) ? hi.length : 0);
  // A scalar limit of a vector is [limit, 0, 0 …] (AE: clamp([1,5],0,2) is [1,0]).
  function at(a, i) { return __isArr(a) ? (i < a.length ? a[i] : 0) : (__isArr(v) && i > 0 ? 0 : a); }
  var out = new Array(n);
  for (var i = 0; i < n; i++) out[i] = bound(at(v, i), at(lo, i), at(hi, i));
  return out;
}
function dot(a, b) {
  a = __val(a); b = __val(b);
  var s = 0;
  for (var i = 0; i < Math.min(a.length, b.length); i++) s += a[i] * b[i];
  return s;
}
function cross(a, b) {
  a = __val(a); b = __val(b);
  if (!(a.length === 2 || a.length === 3) || !(b.length === 2 || b.length === 3)) {
    throw new Error("argument to cross() must be either 2d or 3d");
  }
  var az = a.length > 2 ? a[2] : 0, bz = b.length > 2 ? b[2] : 0;
  return [a[1] * bz - az * b[1], az * b[0] - a[0] * bz, a[0] * b[1] - a[1] * b[0]];
}
function length(a, b) {
  a = __val(a);
  if (b !== undefined) a = $bm_sub(a, b);
  if (__isNum(a)) return Math.abs(a);
  var s = 0;
  for (var i = 0; i < a.length; i++) s += a[i] * a[i];
  return Math.sqrt(s);
}
function normalize(a) {
  a = __val(a);
  var l = length(a);
  // A zero vector gives NaNs (AE).
  return a.map(function (x) { return x / l; });
}
function lookAt(from, to) {
  from = __val(from); to = __val(to);
  var d = normalize($bm_sub(to, from));
  // Decompose the upright look direction in AE's X-Y-Z Orientation order.
  var x = d[0], y = d[1], z = d[2], horizontal = Math.hypot(x, z);
  if (horizontal === 0) return [y === 0 ? 0 : (y > 0 ? -90 : 90), 0, 0];
  return [radiansToDegrees(Math.atan2(-y, z)), radiansToDegrees(Math.asin(clamp(x, -1, 1))),
          radiansToDegrees(Math.atan2(x * y, z))];
}
function degreesToRadians(d) { return d * Math.PI / 180; }
function radiansToDegrees(r) { return r * 180 / Math.PI; }

// ---- interpolation (AE: ease = smoothstep, easeIn/easeOut = Hermite with one unit tangent) ----
function __interp(shape, args) {
  var t, tMin, tMax, v1, v2;
  if (args.length <= 3) { t = args[0]; tMin = 0; tMax = 1; v1 = args[1]; v2 = args[2]; }
  else { t = args[0]; tMin = args[1]; tMax = args[2]; v1 = args[3]; v2 = args[4]; }
  t = __val(t); tMin = __val(tMin); tMax = __val(tMax); v1 = __val(v1); v2 = __val(v2);
  // An empty range gives the first value (AE: linear(0.5, 0, 0, 10, 20) is 10).
  if (tMax === tMin) return v1;
  if (tMin > tMax) { var x = tMin; tMin = tMax; tMax = x; }
  var f = (t - tMin) / (tMax - tMin);
  f = Math.min(Math.max(f, 0), 1);
  var p = shape(f);
  return $bm_sum(v1, $bm_mul($bm_sub(v2, v1), p));
}
function linear() { return __interp(function (f) { return f; }, arguments); }
function ease() { return __interp(function (f) { return f * f * (3 - 2 * f); }, arguments); }
function easeIn() { return __interp(function (f) { return f * f * (2 - f); }, arguments); }
function easeOut() { return __interp(function (f) { return f * (1 + f - f * f); }, arguments); }

// ---- color ----
function __color4(c, fn) {
  c = __val(c);
  if (!__isArr(c) || c.length !== 4) throw new Error("argument 1 to " + fn + "() must be of dimension 4");
  return c;
}
function rgbToHsl(c) {
  c = __color4(c, "rgbToHsl");
  function unit(x) { return Math.min(Math.max(x, 0), 1); }
  var r = unit(c[0]), g = unit(c[1]), b = unit(c[2]), a = c[3];
  var max = Math.max(r, g, b), min = Math.min(r, g, b), h = 0, s = 0, l = (max + min) / 2;
  if (max !== min) {
    var d = max - min;
    s = l > 0.5 ? d / (2 - max - min) : d / (max + min);
    if (max === r) h = (g - b) / d + (g < b ? 6 : 0);
    else if (max === g) h = (b - r) / d + 2;
    else h = (r - g) / d + 4;
    h /= 6;
  }
  return [h, s, l, a];
}
function hslToRgb(c) {
  c = __color4(c, "hslToRgb");
  // AE clamps hue, saturation and lightness to 0–1 (a hue of 1.5 is red).
  function unit(x) { return Math.min(Math.max(x, 0), 1); }
  var h = unit(c[0]), s = unit(c[1]), l = unit(c[2]), a = c[3];
  if (s === 0) return [l, l, l, a];
  function hue(p, q, t) {
    if (t < 0) t += 1;
    if (t > 1) t -= 1;
    if (t < 1 / 6) return p + (q - p) * 6 * t;
    if (t < 1 / 2) return q;
    if (t < 2 / 3) return p + (q - p) * (2 / 3 - t) * 6;
    return p;
  }
  var q = l < 0.5 ? l * (1 + s) : l + s - l * s, p = 2 * l - q;
  return [hue(p, q, h + 1 / 3), hue(p, q, h), hue(p, q, h - 1 / 3), a];
}
function hexToRgb(hex) {
  hex = __val(hex);
  if (typeof hex !== "string") throw new Error("Bad argument");
  hex = hex.replace(/^(#|0x)/i, "");
  if (!/^[0-9a-f]*$/i.test(hex)) throw new Error("Bad argument");
  // More than 6 digits: the last 8 are RRGGBBAA (AE: "FF80008" is 0F F8 00 08).
  if (hex.length > 6) {
    var v = parseInt(hex.slice(-8), 16);
    return [(v >>> 24) / 255, ((v >>> 16) & 255) / 255, ((v >>> 8) & 255) / 255, (v & 255) / 255];
  }
  var n = parseInt(hex.slice(0, 6), 16);
  var a = hex.length >= 8 ? parseInt(hex.slice(6, 8), 16) / 255 : 1;
  return [((n >> 16) & 255) / 255, ((n >> 8) & 255) / 255, (n & 255) / 255, a];
}

// ---- deterministic random (AE's generator and ranges; the seed differs from AE's) ----
function __Rng(seed) { this.s = seed >>> 0; }
__Rng.prototype.next = function () {
  // AE 26 uniform draws are successive unsigned LCG states divided by UINT32_MAX.
  this.s = (Math.imul(this.s, 1664525) + 1013904223) >>> 0;
  return this.s / 4294967295;
};
function __hash(a, b) {
  var h = (a | 0) ^ Math.imul((b | 0) + 0x9e3779b9, 0x85ebca6b);
  h = Math.imul(h ^ (h >>> 13), 0xc2b2ae35);
  return (h ^ (h >>> 16)) >>> 0;
}
// The generator is seeded on the first random() of an evaluation (most
// expressions draw none): null until then.
var __rng = null, __gauss = null, __rngBase = 1, __offset = 0, __timeless = false;
var __seedBits = new DataView(new ArrayBuffer(8));
function __numberSeed(x) {
  if ((x | 0) === x) return x;
  __seedBits.setFloat64(0, x);
  return __hash(__seedBits.getUint32(0), __seedBits.getUint32(4));
}
function __offsetSeed(seed) { return __offset === 0 ? seed >>> 0 : __hash(seed, __offset); }
function __resetRandom(seed) { __rngBase = seed >>> 0; __offset = 0; __timeless = false; __rng = null; __gauss = null; }
function __R() { if (__rng === null) __reseed(); return __rng; }
function __reseed() {
  var tick = __timeless ? 0 : __numberSeed(__now);
  var seed = __hash(__offsetSeed(__rngBase), tick);
  __rng = new __Rng(seed);
  // gaussRandom's own generator: AE's gaussRandom() leaves random()'s draws alone.
  __gauss = new __Rng(__hash(seed, 0x6a09e667));
}
function seedRandom(seed, timeless) {
  __offset = __numberSeed(Number(__val(seed)));
  __timeless = !!timeless;
  __reseed();
}
// One bound: draw() × max; two: max + draw() × (min − max) (AE: random(10, 20)
// is 20 − 10 × random()).
function __drawRange(draw, a, b) {
  if (a === undefined) return draw();
  a = __val(a);
  if (b === undefined) { b = a; a = 0; } else { var min = a; a = __val(b); b = min; }
  function component(v, i) { return __isArr(v) ? (i < v.length ? v[i] : 0) : v; }
  if (!__isArr(a) && !__isArr(b)) return a + draw() * (b - a);
  var result = new Array(Math.max(__isArr(a) ? a.length : 0, __isArr(b) ? b.length : 0));
  for (var i = 0; i < result.length; i++) {
    var lo = component(a, i);
    result[i] = lo + draw() * (component(b, i) - lo);
  }
  return result;
}
function __uniform() { return __R().next(); }
// AE's bell curve: mean 0.5, standard deviation 0.25 (95% within 0–1).
function __gaussian() {
  if (__rng === null) __reseed();
  __gauss.next(); var a = __gauss.s;
  __gauss.next(); var b = __gauss.s;
  return 0.5 + 0.25 * Math.sqrt(-2 * Math.log((a + 1) / 4294967296)) * Math.cos(2 * Math.PI * b / 4294967296);
}
function random(a, b) { return __drawRange(__uniform, a, b); }
function gaussRandom(a, b) { return __drawRange(__gaussian, a, b); }
// AE's noise (Rust: expr/noise.rs).
function noise(v) {
  v = __val(v);
  if (!__isArr(v)) v = [v];
  if (v.length < 1 || v.length > 3) throw new Error("argument to noise() must be of dimension 1, 2, or 3");
  return __h.noise(v);
}

// ---- number formatting (AE's V8 has ICU's Intl; AE 26.2.1 outputs) ----
var Intl = (function () {
  // Separators and where a currency goes, by language; others format as English.
  var LANG = {
    en: { group: ",", decimal: ".", after: false, percent: "%" },
    de: { group: ".", decimal: ",", after: true, percent: " %" },
    fr: { group: " ", decimal: ",", after: true, percent: " %" },
  };
  // Currency symbols (en, de, fr) and fraction digits other than 2.
  var SYMBOL = { USD: ["$", "$", "$US"], EUR: ["€", "€", "€"], JPY: ["¥", "¥", "JPY"],
                 GBP: ["£", "£", "£GB"] };
  var NARROW = { USD: "$", EUR: "€", JPY: "¥", GBP: "£" };
  var CURRENCY_DIGITS = { JPY: 0 };
  // The shortest decimal digits of |x| and where the point goes in them.
  function decimal(x) {
    var m = /^(\d+)(?:\.(\d+))?(?:e([+-]\d+))?$/.exec(String(Math.abs(x)));
    var digits = m[1] + (m[2] || "");
    return { digits: digits, point: m[1].length + (m[3] ? +m[3] : 0) };
  }
  // Rounded half away from zero to `frac` fraction digits.
  function round(d, frac) {
    var keep = d.point + frac;
    if (keep < 0) return { digits: "0", point: 1 };
    if (d.digits.length <= keep) return d;
    var digits = d.digits.slice(0, keep).split("").map(Number);
    if (+d.digits[keep] >= 5) {
      var i = digits.length - 1;
      while (i >= 0 && digits[i] === 9) digits[i--] = 0;
      if (i < 0) { digits.unshift(1); return { digits: digits.join(""), point: d.point + 1 }; }
      digits[i]++;
    }
    return { digits: digits.join("") || "0", point: d.point };
  }
  function NumberFormat(locales, options) {
    if (!(this instanceof NumberFormat)) return new NumberFormat(locales, options);
    var o = options || {};
    var tag = String((Array.isArray(locales) ? locales[0] : locales) || "en-US");
    this.__lang = LANG[tag.split("-")[0].toLowerCase()] ? tag.split("-")[0].toLowerCase() : "en";
    this.__style = o.style || "decimal";
    this.__currency = o.currency === undefined ? undefined : String(o.currency).toUpperCase();
    if (this.__style === "currency" && this.__currency === undefined) {
      throw new TypeError("Currency code is required with currency style.");
    }
    this.__display = o.currencyDisplay || "symbol";
    var cd = this.__currency in CURRENCY_DIGITS ? CURRENCY_DIGITS[this.__currency] : 2;
    var minDefault = this.__style === "currency" ? cd : 0;
    var maxDefault = this.__style === "currency" ? cd : this.__style === "percent" ? 0 : 3;
    var min = o.minimumFractionDigits, max = o.maximumFractionDigits;
    if (min !== undefined && max !== undefined && +min > +max) throw new RangeError("maximumFractionDigits value is out of range.");
    this.__min = min !== undefined ? +min : max !== undefined ? Math.min(minDefault, +max) : minDefault;
    this.__max = max !== undefined ? +max : Math.max(maxDefault, this.__min);
    this.__int = o.minimumIntegerDigits === undefined ? 1 : +o.minimumIntegerDigits;
    var g = o.useGrouping;
    this.__grouping = g === undefined ? "auto" : g === true ? "always" : g ? String(g) : false;
  }
  NumberFormat.prototype.format = function (value) {
    var x = Number(value), lang = LANG[this.__lang];
    var negative = x < 0 || (x === 0 && 1 / x < 0);
    var body;
    if (isNaN(x)) {
      body = "NaN"; negative = false;
    } else if (!isFinite(x)) {
      body = "∞";
    } else {
      var d = decimal(x);
      if (this.__style === "percent") d = { digits: d.digits, point: d.point + 2 };
      d = round(d, this.__max);
      while (d.point <= 0) d = { digits: "0" + d.digits, point: d.point + 1 };
      var whole = d.digits.slice(0, d.point), frac = d.digits.slice(d.point);
      while (whole.length < d.point) whole += "0";
      whole = whole.replace(/^0+(?=\d)/, "");
      while (whole.length < this.__int) whole = "0" + whole;
      while (frac.length > this.__min && frac[frac.length - 1] === "0") frac = frac.slice(0, -1);
      while (frac.length < this.__min) frac += "0";
      var group = this.__grouping && !(this.__grouping === "min2" && whole.length < 5);
      if (group) whole = whole.replace(/\B(?=(\d{3})+$)/g, lang.group);
      body = whole + (frac ? lang.decimal + frac : "");
    }
    if (this.__style === "percent") body += lang.percent;
    if (this.__style === "currency") {
      var c = this.__currency;
      var sym = this.__display === "code" ? c
        : this.__display === "narrowSymbol" ? NARROW[c] || c
        : (SYMBOL[c] || [c, c, c])[["en", "de", "fr"].indexOf(this.__lang)];
      body = lang.after ? body + " " + sym
        : this.__display === "code" || /^[A-Z]/.test(sym) ? sym + " " + body : sym + body;
    }
    return (negative ? "-" : "") + body;
  };
  return { NumberFormat: NumberFormat };
})();
Number.prototype.toLocaleString = function (locales, options) {
  return new Intl.NumberFormat(locales, options).format(this);
};

// ---- time ----
function __compId() { return __env_c; }
var __env_c = 0;
function timeToFrames(t, fps, isDuration) {
  if (t === undefined || fps === undefined) {
    var c = __compInfo(__env_c);
    if (t === undefined) t = __now + c.displayStartTime;
    if (fps === undefined) fps = 1 / c.frameDuration;
  }
  var f = __val(t) * __val(fps);
  var near = Math.round(f);
  if (Math.abs(f - near) <= 4 * Number.EPSILON * Math.max(1, Math.abs(f))) f = near;
  return isDuration && f > 0 ? Math.ceil(f) : Math.floor(f);
}
function framesToTime(frames, fps) {
  if (fps === undefined) fps = 1 / __compInfo(__env_c).frameDuration;
  return __val(frames) / __val(fps);
}
function __pad(n, w) { var s = String(Math.floor(Math.abs(n))); while (s.length < w) s = "0" + s; return s; }
function __timecode(frames, base, drop, hourDigits) {
  var total = Math.abs(frames);
  // Skip two frame labels per minute at 29.97, four at 59.94, except each tenth minute.
  var skip = drop && (base === 30 || base === 60) ? base / 15 : 0;
  if (skip) {
    var minute = 60 * base - skip, ten = 600 * base - 9 * skip;
    total += 9 * skip * Math.floor(total / ten) + skip * Math.max(0, Math.floor((total % ten - skip) / minute));
  }
  var sep = skip ? ";" : ":", seconds = Math.floor(total / base);
  return (frames < 0 ? "-" : "") + __pad(Math.floor(seconds / 3600), hourDigits) + sep + __pad(Math.floor(seconds / 60) % 60, 2) +
    sep + __pad(seconds % 60, 2) + sep + __pad(total % base, Math.max(2, String(base - 1).length));
}
function timeToTimecode(t, timecodeBase, isDuration) {
  if (timecodeBase === undefined) timecodeBase = 30;
  return __timecode(timeToFrames(t, timecodeBase, isDuration), timecodeBase, false, 2);
}
function timeToCurrentFormat(t, fps, isDuration, ntscDropFrame) {
  if (fps === undefined || ntscDropFrame === undefined) {
    var c = __compInfo(__env_c);
    if (fps === undefined) fps = 1 / c.frameDuration;
    if (ntscDropFrame === undefined) ntscDropFrame = c.ntscDropFrame;
  }
  var frames = timeToFrames(t, fps, isDuration);
  if (__h.projectInfo().displayFrames) return String(frames);
  var ntsc = Math.abs(fps - 29.97) < 0.01 || Math.abs(fps - 59.94) < 0.01;
  return __timecode(frames, Math.round(fps), ntsc && ntscDropFrame, 1);
}
function timeToNTSCTimecode(t, ntscDropFrame, isDuration) {
  return __timecode(timeToFrames(t, 30000 / 1001, isDuration), 30, ntscDropFrame, 2);
}
function timeToFeetAndFrames(t, fps, framesPerFoot, isDuration) {
  if (framesPerFoot === undefined) framesPerFoot = 16;
  var total = timeToFrames(t, fps, isDuration);
  // C's "%04d+%02d" of a truncated division (AE: -1 s at 30 fps is "-001+-14").
  var feet = Math.trunc(total / framesPerFoot), frames = total - feet * framesPerFoot;
  function pad(n, w) { return n < 0 ? "-" + __pad(-n, w - 1) : __pad(n, w); }
  return pad(feet, 4) + "+" + pad(frames, String(framesPerFoot - 1).length);
}

// ---- project and footage (AE: thisProject, colorDepth, footage(name)) ----
function __project() {
  var p = __h.projectInfo();
  return { fullPath: p.fullPath, bitsPerChannel: p.bitsPerChannel, linearBlending: p.linearBlending };
}
function Footage(f) {
  this.name = f.name; this.width = f.width; this.height = f.height; this.duration = f.duration;
  this.frameDuration = f.frameDuration; this.pixelAspect = f.pixelAspect; this.ntscDropFrame = f.ntscDropFrame;
  if (f.dataFormat) { this.__fmt = f.dataFormat; this.__dataId = f.dataId; }
}
// Parsed `sourceData` per data item, kept while the item's data is unchanged.
var __dataCache = {};
function __dataPath(p) {
  if (typeof p === "number") return [p];
  if (!(p instanceof Array)) throw new Error("dataValue: the data path must be an array of indices");
  return p.map(function (i) { return Number(i); });
}
Footage.prototype = {
  toString: function () { return "[object Footage]"; },
  // Data-driven footage: JSON, CSV, TSV, mgJSON (AE 15+).
  __data: function () { if (!this.__fmt) throw new Error("Footage is not a data file"); },
  get sourceText() { this.__data(); return __h.dataText(this.name); },
  get sourceData() {
    this.__data();
    var c = __dataCache[this.name];
    if (!c || c.id !== this.__dataId) {
      var text = __h.dataText(this.name);
      var v = (this.__fmt === "json" || this.__fmt === "mgjson") ? JSON.parse(text) : undefined;
      c = __dataCache[this.name] = { id: this.__dataId, v: v };
    }
    return c.v;
  },
  dataValue: function (p) { this.__data(); return __h.dataValue(this.name, __dataPath(p), __now); },
  dataKeyCount: function (p) { this.__data(); return __h.dataKeys(this.name, __dataPath(p), undefined, undefined, "count"); },
  dataKeyTimes: function (p, t0, t1) { this.__data(); return __h.dataKeys(this.name, __dataPath(p), t0, t1, "times"); },
  dataKeyValues: function (p, t0, t1) { this.__data(); return __h.dataKeys(this.name, __dataPath(p), t0, t1, "values"); },
};
function footage(name) {
  __h.untracked();
  var f = __h.footage(String(name));
  if (!f) throw new Error("couldn\u2019t find footage named \u2018" + name + "\u2019");
  return new Footage(f);
}

// ---- evaluation entry (called from Rust) ----
// Comp and layer facts by comp id, for one scope (Rust calls __newScope when
// another begins): they do not change while it lasts, and comp ids are the
// scope's.
var __comps = [], __layers = [];
function __newScope() { __comps = []; __layers = []; }
function __compInfo(c) { return __comps[c] || (__comps[c] = __h.compInfo(c)); }
function __layerInfo(c, l) {
  var layers = __layers[c];
  if (layers === undefined) {
    // Dense (QuickJS keeps such arrays fast): a slot per layer.
    layers = __layers[c] = [];
    for (var n = __compInfo(c).numLayers; layers.length < n;) layers.push(null);
  }
  return layers[l] || (layers[l] = __h.layerInfo(c, l));
}
function __call(fn, c, l, prim, attr, t, seed, v) {
  var saveNow = __now, saveC = __env_c, saveRng = __rng, saveGauss = __gauss, saveBase = __rngBase,
    saveOffset = __offset, saveTl = __timeless;
  __now = t;
  __env_c = c;
  __resetRandom(seed);
  try {
    var r = fn(c, l, prim, attr, t, v);
    // A Source Text expression may end with a text style (AE 17.0+).
    if (r instanceof TextStyle) {
      var f = r.__f, edits = r.__edits;
      // Another layer's style (`thisComp.layer("A").text.sourceText.style`)
      // replaces this text's, then its set… calls apply (AE).
      if (f && f.__src && (f.__src[0] !== c || f.__src[1] !== l)) {
        var all = {start: 0};
        for (var k in f) if (k !== "__src" && k !== "lineOrientation" && k !== "justification") all[k] = f[k];
        edits = [{lineOrientation: f.lineOrientation}, {justification: f.justification}, all].concat(edits);
      }
      return { __style: true, changes: edits };
    }
    if (attr === "text:source") {
      if (r === undefined || r === null) return "";
      if ((typeof r === "object" || typeof r === "function") && !__isArr(r) &&
          !(r instanceof Property) && !(r instanceof String)) return String(r);
    }
    return __deepVal(r);
  } finally {
    __now = saveNow; __env_c = saveC; __rng = saveRng; __gauss = saveGauss; __rngBase = saveBase;
    __offset = saveOffset; __timeless = saveTl;
  }
}

// ---- object model ----
// A keyframe (AE's Key) stands for its value in arithmetic and String(key).
function __key(k, index) {
  k.index = index;
  Object.defineProperty(k, "toString", { value: function () { return String(this.value); } });
  Object.defineProperty(k, "__isKey", { value: true });
  // `key(1)[0]` is of its value, as the property's own (AE).
  for (var i = 0; i < 4; i++) Object.defineProperty(k, i, { get: __component(i) });
  return k;
}
// A property that does not animate: its value at every time.
function __fixed(v) {
  var p = Object.create(Property.prototype);
  Object.defineProperty(p, "value", { value: v });
  p.valueAtTime = function () { return v; };
  p.__keys = function () { return []; };
  p.__count = function () { return 0; };
  p.__nearest = function () { return -1; };
  return p;
}
function Property(c, l, p, a) { this.__c = c; this.__l = l; this.__p = p; this.__a = a; }
function __prop(c, l, p, a) { return new Property(c, l, p, a); }
// Time grid of AE's valueAtTime: 1/1024 of a frame (measured in AE 26 at 30 fps).
function __tick() { return __compInfo(__env_c).frameDuration / 1024; }
function __q(t) { var k = __tick(); return Math.round(t / k) * k; }
function __unwrap(r) { return typeof r === "string" || r.length !== 1 ? r : r[0]; }
Property.prototype = {
  // String(property) is its value's (AE).
  toString: function () { return String(this.value); },
  get value() { return __unwrap(__h.prop(this.__c, this.__l, this.__p, this.__a, __now, false)); },
  valueAtTime: function (t) { return __unwrap(__h.prop(this.__c, this.__l, this.__p, this.__a, t, false)); },
  __pre: function (t) { return __unwrap(__h.prop(this.__c, this.__l, this.__p, this.__a, t, true)); },
  // AE: forward difference over one time-grid step from the quantized time.
  velocityAtTime: function (t) {
    return __unwrap(__h.vel(this.__c, this.__l, this.__p, this.__a, t, false));
  },
  valueOf: function () { return this.value; },
  get velocity() { return this.velocityAtTime(__now); },
  speedAtTime: function (t) { return length(this.velocityAtTime(t)); },
  get speed() { return this.speedAtTime(__now); },
  get numKeys() { return this.__count(); },
  __count: function () { return __h.keyCount(this.__c, this.__l, this.__p, this.__a); },
  __nearest: function (t) { return __h.nearestKey(this.__c, this.__l, this.__p, this.__a, t); },
  __one: function (i) { return __key(__h.oneKey(this.__c, this.__l, this.__p, this.__a, i), i + 1); },
  // All of them, for what goes through them.
  __keys: function () {
    return __h.keys(this.__c, this.__l, this.__p, this.__a);
  },
  key: function (i) {
    i = __val(i);
    if (typeof i !== "number") throw new Error("couldn\u2019t turn result into numeric value");
    if (!Number.isInteger(i) || i < 1 || i > this.__count()) throw new Error("This property has no keyframe number " + i);
    return this.__one(i - 1);
  },
  nearestKey: function (t) {
    // (A property, `effect("A")("Slider")`, counts as its number.)
    var i = this.__nearest(t - 0);
    if (i < 0) throw new Error("This property has no keyframes");
    return this.__one(i);
  },
  wiggle: function (freq, amp, octaves, ampMult, t) {
    if (octaves === undefined) octaves = 1;
    if (ampMult === undefined) ampMult = 0.5;
    if (t === undefined) t = __now;
    var v = this.valueAtTime(t), seed = __h.seed(this.__c, this.__l, this.__p, this.__a);
    // Unary + turns a property (effect("Oct")("Slider")) into a number for the host.
    function w(dim) { return __h.wiggleNoise(__offsetSeed(seed), dim, t * freq, +octaves, +ampMult) * amp; }
    if (__isArr(v)) return v.map(function (x, i) { return x + w(i); });
    return v + w(0);
  },
  temporalWiggle: function (freq, amp, octaves, ampMult, t) {
    if (t === undefined) t = __now;
    var seed = __offsetSeed(__h.seed(this.__c, this.__l, this.__p, this.__a));
    var delta = __h.wiggleNoise(seed, 0, t * freq, octaves === undefined ? 1 : +octaves,
                                ampMult === undefined ? 0.5 : +ampMult);
    return this.valueAtTime(t + delta * amp);
  },
  smooth: function (width, samples, t) {
    if (width === undefined) width = 0.2;
    if (samples === undefined) samples = 5;
    if (t === undefined) t = __now;
    if (samples < 2) return this.valueAtTime(t);
    var acc = null;
    for (var i = 0; i < samples; i++) {
      var v = this.valueAtTime(t - width / 2 + width * i / (samples - 1));
      acc = acc === null ? v : $bm_sum(acc, v);
    }
    return $bm_div(acc, samples);
  },
  __loop: function (out, type, numKeyframes, duration, fn, byDuration) {
    if (type === undefined) type = "cycle";
    // The type is case-insensitive; no keyframes at all is an error (AE).
    var given = type;
    type = String(__val(type)).toLowerCase();
    if (["cycle", "pingpong", "offset", "continue"].indexOf(type) < 0) {
      throw new Error(given + " is not a legal value for argument 1 to " + fn);
    }
    if (type === "continue" && (numKeyframes !== undefined || duration !== undefined)) {
      throw new Error(fn + " does not allow a second argument when argument 1 is \"CONTINUE\"");
    }
    var ks = this.__keys(), t = __now;
    if (ks.length === 0) throw new Error("This property has no keyframes");
    if (ks.length < 2) return this.__pre(t);
    if (byDuration) duration = duration || 0;
    // The last keyframe of a layer that runs backwards is the comp's first: after it is before
    // that, and a number of seconds back from it is ahead of it (AE 26.2.1).
    if (ks[0].time > ks[ks.length - 1].time) {
      ks = ks.slice().reverse();
      out = !out;
      if (byDuration) duration = -duration;
    }
    var first, last;
    var bounds = byDuration && !duration ? __layerInfo(this.__c, this.__l) : null;
    if (out) {
      last = ks[ks.length - 1].time;
      first = bounds ? Math.min(bounds.inPoint, bounds.outPoint) : byDuration ? last - duration
        : ks[numKeyframes > 0 && numKeyframes < ks.length ? ks.length - 1 - numKeyframes : 0].time;
      if (t <= last) return this.__pre(t);
    } else {
      first = ks[0].time;
      last = bounds ? Math.max(bounds.inPoint, bounds.outPoint) : byDuration ? first + duration
        : ks[numKeyframes > 0 && numKeyframes < ks.length ? numKeyframes : ks.length - 1].time;
      if (t >= first) return this.__pre(t);
    }
    var span = last - first;
    if (span <= 0) return this.__pre(t);
    var vFirst = this.__pre(first), vLast = this.__pre(last);
    if (type === "continue") {
      // AE: the velocity 1 ms inside the keyframe range.
      if (out) return $bm_sum(vLast, $bm_mul(this.__preVel(last - 0.001), t - last));
      return $bm_sub(vFirst, $bm_mul(this.__preVel(first + 0.001), first - t));
    }
    var rel = out ? t - first : last - t;
    var n = Math.floor(rel / span), r = rel - n * span;
    var local;
    if (type === "pingpong") {
      var forward = n % 2 === 0;
      local = out ? (forward ? first + r : last - r) : (forward ? last - r : first + r);
      return this.__pre(local);
    }
    local = out ? first + r : last - r;
    var v = this.__pre(local);
    if (type === "offset") {
      var delta = $bm_sub(vLast, vFirst);
      return out ? $bm_sum(v, $bm_mul(delta, n)) : $bm_sub(v, $bm_mul(delta, n));
    }
    return v; // cycle
  },
  __preVel: function (t) {
    return __unwrap(__h.vel(this.__c, this.__l, this.__p, this.__a, t, true));
  },
  loopOut: function (type, numKeyframes) { return this.__loop(true, type, numKeyframes, undefined, "loopOut", false); },
  loopIn: function (type, numKeyframes) { return this.__loop(false, type, numKeyframes, undefined, "loopIn", false); },
  loopOutDuration: function (type, duration) { return this.__loop(true, type, undefined, duration, "loopOutDuration", true); },
  loopInDuration: function (type, duration) { return this.__loop(false, type, undefined, duration, "loopInDuration", true); },
  get propertyIndex() { return this.__chain().index; },
};
// ---- property names and groups (AE: thisProperty.name, propertyGroup(n)) ----
Property.prototype.__chain = function () {
  if (!this.__ch) this.__ch = __h.propertyChain(this.__c, this.__l, this.__p, this.__a);
  return this.__ch;
};
Object.defineProperty(Property.prototype, "name", { get: function () { return this.__chain().name; } });
Object.defineProperty(Property.prototype, "active", { get: function () { return true; } });
Object.defineProperty(Property.prototype, "enabled", { get: function () { return true; } });
Property.prototype.propertyGroup = function (countUp) {
  var n = countUp === undefined ? 1 : countUp;
  if (n === 0) return this;
  var g = this.__chain().groups[n - 1];
  if (!g) {
    throw new Error("countUp argument to propertyGroup() must be between 1 and " + this.__chain().groups.length + " inclusive");
  }
  var c = this.__c, l = this.__l, layer = Layer(c, l);
  switch (g.kind) {
    case "layer": return layer;
    case "transform": var t = layer.transform; t.name = g.name; return t;
    case "mask": var m = layer.mask(g.index); m.name = g.name; m.propertyIndex = g.index; return m;
    case "effect": return layer.effect(g.index);
    case "text": var text = layer.text; text.name = g.name; return text;
    case "textAnimator": return layer.text.animator(g.index);
    case "animatorProperties": return layer.text.animator(this.__animatorAbove(n).index).property;
    case "textSelector": return layer.text.animator(this.__animatorAbove(n).index).selector(g.index);
    case "cameraOption": return layer.cameraOption;
    case "lightOption": return layer.lightOption;
    case "materialOption": return layer.materialOption;
    case "shape":
      if (typeof __ShapeItem === "function") {
        return new __ShapeItem(c, l, { path: g.path, type: g.type, op: g.op, name: g.name, index: g.index });
      }
      return { name: g.name };
    default: return { name: g.name };
  }
};

// The text animator a property's group `n` (its Properties, a selector) belongs to.
Property.prototype.__animatorAbove = function (n) {
  var groups = this.__chain().groups;
  for (var i = n; i < groups.length; i++) if (groups[i].kind === "textAnimator") return groups[i];
};

// AE's class of property groups (`thisLayer.text instanceof Group`).
function Group() {}
Object.defineProperty(Group, Symbol.hasInstance, {
  value: function (v) {
    return v instanceof __TextGroup || v instanceof __Transform || v instanceof __TextAnimator ||
      v instanceof __TextSelector || v instanceof __ShapeItem;
  },
});

// ---- shape layer contents (AE: content("Shape 1").content("Path 1").path) ----
function __content(c, l, parent, which) {
  var info = __h.content(c, l, parent, which);
  if (info === null || info === undefined) {
    throw new Error("Property " + JSON.stringify(which) + " is missing or does not exist");
  }
  return new __ShapeItem(c, l, info);
}
// A shape item, callable as AE's property groups are: a group's
// `("Contents")` / `("ADBE Vectors Group")` and `("Transform")`, an item's
// properties by name or match name (`fill("ADBE Vector Fill Color")`).
// Works with `new` (it returns the callable).
function __ShapeItem(c, l, info) {
  var item = (which) => __shapeMember(item, which);
  delete item.name; // The item's own name below, not the arrow's.
  Object.setPrototypeOf(item, __ShapeItem.prototype);
  item.__c = c; item.__l = l; item.__p = info.path; item.__t = info.type; item.__o = info.op;
  item.name = info.name; item.propertyIndex = info.index;
  return item;
}
// A shape group's members as AE numbers and names them (1 is Blend Mode).
var __SHAPE_GROUP_MEMBERS = {
  2: "contents", "Contents": "contents", "内容": "contents", "ADBE Vectors Group": "contents",
  3: "transform", "Transform": "transform", "变换": "transform", "ADBE Vector Transform Group": "transform",
};
// Shape items' properties by AE name, Chinese name and match name, to the
// item's members (`__SHAPE_PROPS`, `__OPERATOR_PROPS`).
var __SHAPE_MEMBERS = (function () {
  var size = { "Size": "size", "大小": "size" }, position = { "Position": "position", "位置": "position" };
  var opacity = { "Opacity": "opacity", "不透明度": "opacity" }, color = { "Color": "color", "颜色": "color" };
  var stroke = { "Stroke Width": "strokeWidth", "描边宽度": "strokeWidth", "Miter Limit": "miterLimit",
                 "ADBE Vector Stroke Width": "strokeWidth", "ADBE Vector Stroke Miter Limit": "miterLimit" };
  var gradient = { "Start Point": "startPoint", "End Point": "endPoint", "Highlight Length": "highlightLength",
                   "Highlight Angle": "highlightAngle", "ADBE Vector Grad Start Pt": "startPoint",
                   "ADBE Vector Grad End Pt": "endPoint", "ADBE Vector Grad HiLite Length": "highlightLength",
                   "ADBE Vector Grad HiLite Angle": "highlightAngle", "Scale": "scale", "比例": "scale",
                   "Rotation": "rotation", "旋转": "rotation", "ADBE Vector Grad Scale": "scale",
                   "ADBE Vector Grad Rotation": "rotation" };
  function all() { return Object.assign.apply(null, [{}].concat([].slice.call(arguments))); }
  return {
    Rect: all(size, position, { "Roundness": "roundness", "圆度": "roundness", "ADBE Vector Rect Size": "size",
               "ADBE Vector Rect Position": "position", "ADBE Vector Rect Roundness": "roundness" }),
    Ellipse: all(size, position, { "ADBE Vector Ellipse Size": "size", "ADBE Vector Ellipse Position": "position" }),
    // AE spells the roundness match names "Roundess".
    Star: all(position, { "Points": "points", "Rotation": "rotation", "Inner Radius": "innerRadius",
               "Outer Radius": "outerRadius", "Inner Roundness": "innerRoundness",
               "Outer Roundness": "outerRoundness", "ADBE Vector Star Points": "points",
               "ADBE Vector Star Position": "position", "ADBE Vector Star Rotation": "rotation",
               "ADBE Vector Star Inner Radius": "innerRadius", "ADBE Vector Star Outer Radius": "outerRadius",
               "ADBE Vector Star Inner Roundess": "innerRoundness",
               "ADBE Vector Star Outer Roundess": "outerRoundness" }),
    Path: { "Path": "path", "路径": "path", "ADBE Vector Shape": "path" },
    Fill: all(color, opacity, { "ADBE Vector Fill Color": "color", "ADBE Vector Fill Opacity": "opacity" }),
    Stroke: all(color, opacity, stroke, { "ADBE Vector Stroke Color": "color",
                 "ADBE Vector Stroke Opacity": "opacity" }),
    GradientFill: all(opacity, gradient, { "ADBE Vector Fill Opacity": "opacity" }),
    GradientStroke: all(opacity, gradient, stroke, { "ADBE Vector Stroke Opacity": "opacity" }),
    trim: { "Start": "start", "End": "end", "Offset": "offset", "ADBE Vector Trim Start": "start",
            "ADBE Vector Trim End": "end", "ADBE Vector Trim Offset": "offset" },
    repeater: { "Copies": "copies", "Offset": "offset", "ADBE Vector Repeater Copies": "copies",
                "ADBE Vector Repeater Offset": "offset" },
  };
})();
// A stroke's Dashes, Taper and Wave: `content("Stroke 1").dash.offset`,
// `("Taper")("Start Length")`; each property's expression name, attribute,
// AE name, Chinese name and match name, in AE's order (numbers count them).
var __STROKE_GROUPS = {
  dash: { names: ["Dashes", "虚线", "ADBE Vector Stroke Dashes", 9], props: [
    ["dash", "dash_1", "Dash", "虚线", "ADBE Vector Stroke Dash 1"],
    ["gap", "gap_1", "Gap", "间隙", "ADBE Vector Stroke Gap 1"],
    ["dash2", "dash_2", "Dash 2", "虚线 2", "ADBE Vector Stroke Dash 2"],
    ["gap2", "gap_2", "Gap 2", "间隙 2", "ADBE Vector Stroke Gap 2"],
    ["dash3", "dash_3", "Dash 3", "虚线 3", "ADBE Vector Stroke Dash 3"],
    ["gap3", "gap_3", "Gap 3", "间隙 3", "ADBE Vector Stroke Gap 3"],
    ["offset", "dash_offset", "Offset", "偏移", "ADBE Vector Stroke Offset"]] },
  taper: { names: ["Taper", "锥度", "ADBE Vector Stroke Taper", 10], props: [
    ["lengthUnits", "taper:units", "Length Units", "长度单位", "ADBE Vector Taper Length Units"],
    ["startLength", "taper:start_length", "Start Length", "起始长度", "ADBE Vector Taper Start Length"],
    ["endLength", "taper:end_length", "End Length", "结束长度", "ADBE Vector Taper End Length"],
    [null, "taper:start_length_px", null, null, "ADBE Vector Taper StartWidthPx"],
    [null, "taper:end_length_px", null, null, "ADBE Vector Taper EndWidthPx"],
    ["startWidth", "taper:start_width", "Start Width", "开始宽度", "ADBE Vector Taper Start Width"],
    ["endWidth", "taper:end_width", "End Width", "末端宽度", "ADBE Vector Taper End Width"],
    ["startEase", "taper:start_ease", "Start Ease", "开始缓和", "ADBE Vector Taper Start Ease"],
    ["endEase", "taper:end_ease", "End Ease", "结束缓和", "ADBE Vector Taper End Ease"]] },
  wave: { names: ["Wave", "波形", "ADBE Vector Stroke Wave", 11], props: [
    ["amount", "wave:amount", "Amount", "数量", "ADBE Vector Taper Wave Amount"],
    ["units", "wave:units", "Units", "单位", "ADBE Vector Taper Wave Units"],
    ["wavelength", "wave:wavelength", "Wavelength", "波长", "ADBE Vector Taper Wavelength"],
    [null, "wave:cycles", "Cycles", "环形", "ADBE Vector Taper Wave Cycles"],
    ["phase", "wave:phase", "Phase", "相位", "ADBE Vector Taper Wave Phase"]] },
};
function __isStroke(item) { return item.__t === "Stroke" || item.__t === "GradientStroke"; }
function __strokeGroup(item, key) {
  var props = __STROKE_GROUPS[key].props;
  function prop(attr) { return __prop(item.__c, item.__l, item.__p, attr); }
  var g = __callableGroup(__STROKE_GROUPS[key].names[0], function (which) {
    for (var i = 0; i < props.length; i++) {
      var p = props[i];
      if (which === i + 1 || which && (which === p[2] || which === p[3] || which === p[4])) return prop(p[1]);
    }
    throw __noMember(which, "Group");
  });
  props.forEach(function (p) {
    if (p[0]) Object.defineProperty(g, p[0], { get: function () { return prop(p[1]); } });
  });
  return g;
}
function __shapeMember(item, which) {
  var own = Object.prototype.hasOwnProperty;
  if (__isStroke(item)) {
    for (var key in __STROKE_GROUPS) {
      if (__STROKE_GROUPS[key].names.indexOf(which) >= 0) return __strokeGroup(item, key);
    }
  }
  if (item.__t === "ShapeGroup") {
    switch (own.call(__SHAPE_GROUP_MEMBERS, which) ? __SHAPE_GROUP_MEMBERS[which] : undefined) {
      case "contents": return __callableGroup("Contents", function (x) { return item.content(x); });
      case "transform": return item.transform;
    }
  } else {
    var map = __SHAPE_MEMBERS[item.__t === "ShapeOperator" ? item.__o : item.__t];
    if (map && own.call(map, which)) return item[map[which]];
  }
  throw __noMember(which, "Group");
}
// A shape group's transform by AE name and match name.
var __SHAPE_TRANSFORM = [
  ["anchorPoint", "anchor_point", "Anchor Point", "ADBE Vector Anchor"],
  ["position", "position", "Position", "ADBE Vector Position"],
  ["scale", "scale", "Scale", "ADBE Vector Scale"],
  ["skew", "skew", "Skew", "ADBE Vector Skew"],
  ["skewAxis", "skew_axis", "Skew Axis", "ADBE Vector Skew Axis"],
  ["rotation", "rotation", "Rotation", "ADBE Vector Rotation"],
  ["opacity", "opacity", "Opacity", "ADBE Vector Group Opacity"],
];
__ShapeItem.prototype = {
  content: function (which) { return __content(this.__c, this.__l, this.__p, which); },
  get transform() {
    if (this.__t !== "ShapeGroup") return undefined;
    var c = this.__c, l = this.__l, p = this.__p;
    var t = (which) => {
      for (var i = 0; i < __SHAPE_TRANSFORM.length; i++) {
        var n = __SHAPE_TRANSFORM[i];
        if (which === i + 1 || which === n[2] || which === n[3]) return t[n[0]];
      }
      throw __noMember(which, "Group");
    };
    Object.defineProperty(t, "name", { value: "Transform" });
    __SHAPE_TRANSFORM.forEach(function (n) {
      Object.defineProperty(t, n[0], { get: function () { return __prop(c, l, p, "transform:" + n[1]); } });
    });
    return t;
  },
};
Object.keys(__STROKE_GROUPS).forEach(function (key) {
  Object.defineProperty(__ShapeItem.prototype, key, {
    get: function () { return __isStroke(this) ? __strokeGroup(this, key) : undefined; },
  });
});
// AE's property names by item type (and by operator).
var __SHAPE_PROPS = {
  Rect: { size: "size", position: "position", roundness: "roundness" },
  Ellipse: { size: "size", position: "position" },
  Star: { points: "points", position: "position", rotation: "rotation", innerRadius: "inner_radius",
          outerRadius: "outer_radius", innerRoundness: "inner_roundness", outerRoundness: "outer_roundness" },
  Path: { path: "path" },
  Fill: { color: "color", opacity: "opacity" },
  Stroke: { color: "color", opacity: "opacity", strokeWidth: "width", miterLimit: "miter_limit" },
  GradientFill: { startPoint: "start_point", endPoint: "end_point", highlightLength: "highlight_length",
                  highlightAngle: "highlight_angle", opacity: "opacity", scale: "gradient_scale",
                  rotation: "gradient_rotation" },
  GradientStroke: { startPoint: "start_point", endPoint: "end_point", highlightLength: "highlight_length",
                    highlightAngle: "highlight_angle", opacity: "opacity", strokeWidth: "width",
                    miterLimit: "miter_limit", scale: "gradient_scale", rotation: "gradient_rotation" },
};
var __OPERATOR_PROPS = {
  trim: { start: "trim:start", end: "trim:end", offset: "trim:offset" },
  repeater: { copies: "repeater:copies", offset: "repeater:offset" },
};
(function () {
  var names = {};
  [__SHAPE_PROPS, __OPERATOR_PROPS].forEach(function (group) {
    for (var t in group) for (var n in group[t]) names[n] = true;
  });
  Object.keys(names).forEach(function (n) {
    Object.defineProperty(__ShapeItem.prototype, n, {
      get: function () {
        var map = this.__t === "ShapeOperator" ? __OPERATOR_PROPS[this.__o] : __SHAPE_PROPS[this.__t];
        var attr = map && map[n];
        return attr ? __prop(this.__c, this.__l, this.__p, attr) : undefined;
      },
    });
  });
})();

// ---- paths (AE: mask paths, shape paths) ----
Property.prototype.__path = function (t) {
  return __h.prop(this.__c, this.__l, this.__p, this.__a, t === undefined ? __now : t, false);
};
// AE has these only on path properties (`position.points` is undefined).
var __pathMethods = {
  points: function (t) { return this.__path(t).points; },
  inTangents: function (t) { return this.__path(t).inTangents; },
  outTangents: function (t) { return this.__path(t).outTangents; },
  isClosed: function () { return this.__path(__now).closed; },
  // createPath(points = [[0,0], [100,0], [100,100], [0,100]], inTangents = [],
  // outTangents = [], is_closed = true): a path a path expression can return.
  createPath: function (points, inTangents, outTangents, isClosed) {
    if (points === undefined) points = [[0, 0], [100, 0], [100, 100], [0, 100]];
    points = __deepVal(points);
    var sizes = "createPath requires the points, inTangents, and outTangents to contain at least 1 point, and all be the same size";
    if (!__isArr(points)) throw new Error("createPath requires an array as the first parameter");
    if (points.length < 1) throw new Error(sizes);
    function tangents(v) {
      v = v === undefined ? [] : __deepVal(v);
      if (v.length !== 0 && v.length !== points.length) throw new Error(sizes);
      return v.length ? v : points.map(function () { return [0, 0]; });
    }
    return { __path: true, points: points, inTangents: tangents(inTangents),
             outTangents: tangents(outTangents), closed: isClosed === undefined ? true : !!isClosed };
  },
};
[["pointOnPath", 0], ["tangentOnPath", 1], ["normalOnPath", 2]].forEach(function (m) {
  __pathMethods[m[0]] = function (percentage, t) {
    return __h.pathAt(this.__c, this.__l, this.__p, this.__a,
      [percentage === undefined ? 0.5 : percentage, t === undefined ? __now : t, m[1]]);
  };
});
Object.keys(__pathMethods).forEach(function (name) {
  var f = __pathMethods[name];
  Object.defineProperty(Property.prototype, name, {
    get: function () { return __h.isPath(this.__c, this.__l, this.__p, this.__a) ? f : undefined; },
  });
});

// ---- text (AE: thisLayer.text.sourceText and the 17.0+ style API) ----
Property.prototype.getStyleAt = function (charIndex, t) {
  var f = __h.textStyle(this.__c, this.__l, this.__p, this.__a, t === undefined ? __now : t, charIndex || 0);
  // Where it was read: another layer's style returned from Source Text
  // replaces the text's own.
  f.__src = [this.__c, this.__l];
  return new TextStyle(f, {}, [], charIndex || 0);
};
var __BLANK_STYLE = {
  font: "", fontSize: 0, fillColor: [], strokeColor: [], strokeWidth: 0, tracking: 0, leading: 0,
  autoLeading: false, applyFill: false, applyStroke: false, fauxBold: false, fauxItalic: false,
  allCaps: false, smallCaps: false, baselineShift: 0, justification: "alignLeft",
  baselineDirection: "default", baselineOption: "default",
};
Property.prototype.createStyle = function () { return new TextStyle(Object.assign({}, __BLANK_STYLE), {}, [], 0); };
Object.defineProperty(Property.prototype, "style", { get: function () { return this.getStyleAt(0, 0); } });

function __TextGroup(c, l) { this.__c = c; this.__l = l; }
__TextGroup.prototype = {
  // The text as a string (string methods, concatenation, length) that also has
  // the property's methods, as AE's sourceText behaves.
  get sourceText() {
    var p = __prop(this.__c, this.__l, "", "text:source");
    var s = new String(p.value);
    ["valueAtTime", "velocityAtTime", "key", "nearestKey", "getStyleAt", "createStyle"].forEach(function (k) {
      s[k] = function () { return p[k].apply(p, arguments); };
    });
    ["value", "style", "numKeys"].forEach(function (k) {
      Object.defineProperty(s, k, { get: function () { return p[k]; } });
    });
    return s;
  },  // AE 25: a text animator by name or 1-based index.
  animator: function (which) {
    var info = __h.textAnimator(this.__c, this.__l, which);
    if (info == null) {
      if (typeof which === "number") throw new Error("index out of range");
      throw __noMember(which, "Group");
    }
    return new __TextAnimator(this.__c, this.__l, info);
  },
};

// ---- text animators and selectors (AE: text.animator("A").selector("R").start) ----
// Expression name → attribute, display name and match name (call syntax).
var __ANIMATOR_PROPS = {
  anchorPoint: ["animator:anchor_point", "Anchor Point", "ADBE Text Anchor Point 3D"],
  position: ["animator:position", "Position", "ADBE Text Position 3D"],
  scale: ["animator:scale", "Scale", "ADBE Text Scale 3D"],
  skew: ["animator:skew", "Skew", "ADBE Text Skew"],
  skewAxis: ["animator:skew_axis", "Skew Axis", "ADBE Text Skew Axis"],
  xRotation: ["animator:rotation_x", "X Rotation", "ADBE Text Rotation X"],
  yRotation: ["animator:rotation_y", "Y Rotation", "ADBE Text Rotation Y"],
  rotation: ["animator:rotation", "Rotation", "ADBE Text Rotation"],
  zRotation: ["animator:rotation", "Z Rotation", "ADBE Text Rotation"],
  opacity: ["animator:opacity", "Opacity", "ADBE Text Opacity"],
  fillColor: ["animator:fill_color", "Fill Color", "ADBE Text Fill Color"],
  fillHue: ["animator:fill_hue", "Fill Hue", "ADBE Text Fill Hue"],
  fillSaturation: ["animator:fill_saturation", "Fill Saturation", "ADBE Text Fill Saturation"],
  fillBrightness: ["animator:fill_brightness", "Fill Brightness", "ADBE Text Fill Brightness"],
  fillOpacity: ["animator:fill_opacity", "Fill Opacity", "ADBE Text Fill Opacity"],
  strokeColor: ["animator:stroke_color", "Stroke Color", "ADBE Text Stroke Color"],
  strokeHue: ["animator:stroke_hue", "Stroke Hue", "ADBE Text Stroke Hue"],
  strokeSaturation: ["animator:stroke_saturation", "Stroke Saturation", "ADBE Text Stroke Saturation"],
  strokeBrightness: ["animator:stroke_brightness", "Stroke Brightness", "ADBE Text Stroke Brightness"],
  strokeOpacity: ["animator:stroke_opacity", "Stroke Opacity", "ADBE Text Stroke Opacity"],
  strokeWidth: ["animator:stroke_width", "Stroke Width", "ADBE Text Stroke Width"],
  trackingAmount: ["animator:tracking", "Tracking Amount", "ADBE Text Tracking Amount"],
  lineAnchor: ["animator:line_anchor", "Line Anchor", "ADBE Text Line Anchor"],
  lineSpacing: ["animator:line_spacing", "Line Spacing", "ADBE Text Line Spacing"],
  characterValue: ["animator:character_value", "Character Value", "ADBE Text Character Value"],
  characterOffset: ["animator:character_offset", "Character Offset", "ADBE Text Character Offset"],
  blur: ["animator:blur", "Blur", "ADBE Text Blur"],
};
var __SELECTOR_PROPS = {
  range: {
    start: ["start", "Start", "ADBE Text Percent Start"],
    end: ["end", "End", "ADBE Text Percent End"],
    offset: ["offset", "Offset", "ADBE Text Percent Offset"],
  },
  wiggly: {
    mode: ["mode", "Mode", "ADBE Text Selector Mode"],
    maxAmount: ["max_amount", "Max Amount", "ADBE Text Wiggly Max Amount"],
    minAmount: ["min_amount", "Min Amount", "ADBE Text Wiggly Min Amount"],
    basedOn: ["based_on", "Based On", "ADBE Text Range Type2"],
    wigglesSecond: ["wiggles_per_second", "Wiggles/Second", "ADBE Text Temporal Freq"],
    correlation: ["correlation", "Correlation", "ADBE Text Character Correlation"],
    temporalPhase: ["temporal_phase", "Temporal Phase", "ADBE Text Temporal Phase"],
    spatialPhase: ["spatial_phase", "Spatial Phase", "ADBE Text Spatial Phase"],
    lockDimensions: ["lock_dimensions", "Lock Dimensions", "ADBE Text Wiggly Lock Dim"],
    randomSeed: ["random_seed", "Random Seed", "ADBE Text Wiggly Random Seed"],
  },
  expression: {
    basedOn: ["based_on", "Based On", "ADBE Text Range Type2"],
    amount: ["expression_amount", "Amount", "ADBE Text Expressible Amount"],
  },
};
var __ADVANCED_PROPS = {
  units: ["units", "Units", "ADBE Text Range Units"],
  basedOn: ["based_on", "Based On", "ADBE Text Range Type2"],
  mode: ["mode", "Mode", "ADBE Text Selector Mode"],
  amount: ["amount", "Amount", "ADBE Text Selector Max Amount"],
  shape: ["shape", "Shape", "ADBE Text Range Shape"],
  smoothness: ["smoothness", "Smoothness", "ADBE Text Selector Smoothness"],
  easeHigh: ["ease_high", "Ease High", "ADBE Text Levels Max Ease"],
  easeLow: ["ease_low", "Ease Low", "ADBE Text Levels Min Ease"],
  randomizeOrder: ["randomize_order", "Randomize Order", "ADBE Text Randomize Order"],
  randomSeed: ["random_seed", "Random Seed", "ADBE Text Random Seed"],
};
// A property group of `table`'s properties: members by expression name (absent
// ones are undefined, as in AE's JavaScript engine), calls by display or
// match name.
function __namedGroup(name, table, get) {
  var g = __callableGroup(name, function (which) {
    for (var k in table) {
      if (table[k][1] === which || table[k][2] === which) {
        var p = get(k);
        if (p !== undefined) return p;
      }
    }
    throw __noMember(which, "Group");
  });
  Object.keys(table).forEach(function (k) {
    Object.defineProperty(g, k, { get: function () { return get(k); } });
  });
  return g;
}
function __TextAnimator(c, l, info) {
  this.__c = c; this.__l = l; this.__p = info.path; this.__attrs = info.attrs;
  this.name = info.name; this.propertyIndex = info.index;
}
__TextAnimator.prototype = {
  toString: function () { return this.name; },
  get property() {
    var a = this;
    return __namedGroup("Properties", __ANIMATOR_PROPS, function (k) {
      var attr = __ANIMATOR_PROPS[k][0];
      return a.__attrs.indexOf(attr) >= 0 ? __prop(a.__c, a.__l, a.__p, attr) : undefined;
    });
  },
  selector: function (which) {
    var info = __h.textSelector(this.__c, this.__l, this.__p, which);
    if (info == null) {
      if (typeof which === "number") throw new Error("index out of range");
      throw __noMember(which, "Group");
    }
    return new __TextSelector(this.__c, this.__l, info);
  },
};
// Callable with a property's display or match name (AE: selector("R")("Start")).
function __TextSelector(c, l, info) {
  function sel(which) {
    var table = __SELECTOR_PROPS[sel.__t] || {};
    for (var k in table) {
      if (table[k][1] === which || table[k][2] === which) return sel.__get(table, k);
    }
    if (sel.__t === "range" && (which === "Advanced" || which === "ADBE Text Range Advanced")) {
      return sel.advanced;
    }
    throw __noMember(which, "Group");
  }
  Object.setPrototypeOf(sel, __TextSelector.prototype);
  sel.__c = c; sel.__l = l; sel.__p = info.path; sel.__t = info.type;
  Object.defineProperty(sel, "name", { value: info.name });
  sel.propertyIndex = info.index;
  return sel;
}
__TextSelector.prototype = {
  toString: function () { return this.name; },
  __get: function (table, k) {
    var e = table[k];
    return e ? __prop(this.__c, this.__l, this.__p, e[0]) : undefined;
  },
  // A Range Selector's Advanced group; Smoothness only for the Square shape (AE).
  get advanced() {
    if (this.__t !== "range") return undefined;
    var s = this;
    return __namedGroup("Advanced", __ADVANCED_PROPS, function (k) {
      if (k === "smoothness" && s.__get(__ADVANCED_PROPS, "shape").value !== 1) return undefined;
      return s.__get(__ADVANCED_PROPS, k);
    });
  },
};
(function () {
  var names = {};
  for (var t in __SELECTOR_PROPS) for (var k in __SELECTOR_PROPS[t]) names[k] = true;
  Object.keys(names).forEach(function (k) {
    Object.defineProperty(__TextSelector.prototype, k, {
      get: function () { return this.__get(__SELECTOR_PROPS[this.__t] || {}, k); },
    });
  });
})();


// A text style: what the text uses (`__f`, from the host) plus the `set…`
// calls made on it (`__c`), each returning a new style.
function TextStyle(fields, changes, edits, index) {
  this.__f = fields;
  this.__c = changes;
  this.__edits = edits;
  this.__index = index;
}
TextStyle.prototype = {
  setLineOrientation(orientation) {
    var c = Object.assign({}, this.__c, {lineOrientation: orientation});
    return new TextStyle(this.__f, c, this.__edits.concat([{lineOrientation: orientation}]), this.__index);
  },
  get leading() { return this.__f.autoLeading ? 0.01 : this.__f.leading; },
};
[
  ["justification", "justification"], ["font", "font"], ["fontSize", "fontSize"], ["fillColor", "fillColor"], ["strokeColor", "strokeColor"],
  ["strokeWidth", "strokeWidth"], ["tracking", "tracking"], ["autoLeading", "autoLeading"],
  ["baselineDirection", "baselineDirection"],
  ["baselineOption", "baselineOption"], ["baselineShift", "baselineShift"], ["isFauxBold", "fauxBold"], ["isFauxItalic", "fauxItalic"],
  ["isAllCaps", "allCaps"], ["isSmallCaps", "smallCaps"], ["applyFill", "applyFill"], ["applyStroke", "applyStroke"],
].forEach(function (p) {
  Object.defineProperty(TextStyle.prototype, p[0], {
    get: function () { return this.__f[p[1]]; },
  });
});
[
  ["setJustification", "justification"], ["setText", "text"], ["setFont", "font"], ["setFontSize", "fontSize"], ["setFillColor", "fillColor"],
  ["setStrokeColor", "strokeColor"], ["setStrokeWidth", "strokeWidth"], ["setTracking", "tracking"],
  ["setBaselineDirection", "baselineDirection"],
  ["setLeading", "leading"], ["setAutoLeading", "autoLeading"], ["setBaselineOption", "baselineOption"], ["setBaselineShift", "baselineShift"],
  ["setFauxBold", "fauxBold"], ["setFauxItalic", "fauxItalic"], ["setAllCaps", "allCaps"],
  ["setSmallCaps", "smallCaps"], ["setApplyFill", "applyFill"], ["setApplyStroke", "applyStroke"],
  ["setHorizontalScale", "horizontalScale"], ["setVerticalScale", "verticalScale"],
].forEach(function (p) {
  TextStyle.prototype[p[0]] = function (v, start, count) {
    var c = {};
    for (var k in this.__c) c[k] = this.__c[k];
    start = Math.max(0, Math.trunc(start || 0));
    count = count === undefined ? undefined : Math.max(0, Math.trunc(count));
    var change = {start: start, count: count};
    change[p[1]] = __val(v);
    if (this.__index >= start && (count === undefined || this.__index < start + count)) c[p[1]] = change[p[1]];
    return new TextStyle(this.__f, c, this.__edits.concat([change]), this.__index);
  };
});

// `transform.position[0]` and `.length` read the value, as in AE: getters on
// the prototype (a Proxy would trap every method and field access). A number has one
// component: `transform.rotation[0]`, `effect("Speed")("Slider")[0]` (AE 26.2.1).
function __component(i) {
  return function () {
    var v = this.value;
    if (__isArr(v) || typeof v === "string") return v[i];
    return i === 0 && (typeof v === "number" || typeof v === "boolean") ? v : undefined;
  };
}
(function () {
  for (var i = 0; i < 16; i++) Object.defineProperty(Property.prototype, String(i), { get: __component(i) });
  Object.defineProperty(Property.prototype, "length", {
    get: function () { var v = this.value; return __isArr(v) || typeof v === "string" ? v.length : 1; },
  });
})();

var __TRANSFORM = {
  anchorPoint: "transform:anchor_point", position: "transform:position", scale: "transform:scale",
  rotation: "transform:rotation", zRotation: "transform:rotation", xRotation: "transform:rotation_x",
  yRotation: "transform:rotation_y", orientation: "transform:orientation", opacity: "transform:opacity",
  pointOfInterest: "transform:point_of_interest", xPosition: "transform:position_x",
  yPosition: "transform:position_y", zPosition: "transform:position_z",
};
// The layer's own properties use the empty prim path (the host resolves it).
var __transformLabels = {
  "Anchor Point":"anchorPoint", "锚点":"anchorPoint", Position:"position", "位置":"position",
  "X Position":"xPosition", "X 位置":"xPosition", "Y Position":"yPosition", "Y 位置":"yPosition",
  "Z Position":"zPosition", "Z 位置":"zPosition", Scale:"scale", "缩放":"scale",
  Rotation:"rotation", "旋转":"rotation", "X Rotation":"xRotation", "X 轴旋转":"xRotation",
  "Y Rotation":"yRotation", "Y 轴旋转":"yRotation", "Z Rotation":"zRotation", "Z 轴旋转":"zRotation",
  Orientation:"orientation", "方向":"orientation", Opacity:"opacity", "不透明度":"opacity",
  "Point of Interest":"pointOfInterest", "目标点":"pointOfInterest",
  // Match names (AE: layer("ADBE Transform Group")("ADBE Rotate Z")).
  "ADBE Anchor Point":"anchorPoint", "ADBE Position":"position", "ADBE Position_0":"xPosition",
  "ADBE Position_1":"yPosition", "ADBE Position_2":"zPosition", "ADBE Scale":"scale",
  "ADBE Orientation":"orientation", "ADBE Rotate X":"xRotation", "ADBE Rotate Y":"yRotation",
  "ADBE Rotate Z":"rotation", "ADBE Opacity":"opacity",
};
// The Transform group's properties by index (AE: transform(1) is the Anchor Point).
var __transformOrder = ["anchorPoint", "position", "xPosition", "yPosition", "zPosition", "scale",
  "orientation", "xRotation", "yRotation", "rotation", "opacity"];
function __Transform(layer) { this.__c = layer.__c; this.__l = layer.__l; this.__path = ""; }
// Only a display-name lookup needs a callable transform group.
function __namedTransform(layer) {
  // A camera's or light's first property is its Point of Interest ("ADBE Anchor Point").
  var aimed = layer.__info.kind === "camera" || layer.__info.kind === "light";
  function group(name) {
    var key;
    if (typeof name === "number") key = __transformOrder[name - 1];
    else if (Object.prototype.hasOwnProperty.call(__transformLabels, name)) key = __transformLabels[name];
    if (key === undefined) throw __noMember(name, "Group");
    if (aimed && key === "anchorPoint") key = "pointOfInterest";
    return group[key];
  }
  Object.setPrototypeOf(group, new __Transform(layer));
  return group;
}
Object.keys(__TRANSFORM).forEach(function (k) {
  var attr = __TRANSFORM[k];
  Object.defineProperty(__Transform.prototype, k, {
    get: function () { return __prop(this.__c, this.__l, this.__path, attr); },
  });
});

// A layer's property groups by display name (English, Chinese) and match name.
var __layerGroups = {
  "Transform": "transform", "变换": "transform", "ADBE Transform Group": "transform",
  "Time Remap": "timeRemap", "时间重映射": "timeRemap", "ADBE Time Remapping": "timeRemap",
  "Effects": "effects", "效果": "effects", "ADBE Effect Parade": "effects",
  "Masks": "masks", "蒙版": "masks", "ADBE Mask Parade": "masks",
  "Marker": "marker", "标记": "marker", "ADBE Marker": "marker",
  "Text": "text", "文本": "text", "ADBE Text Properties": "text",
  "Audio Levels": "audioLevels", "音频电平": "audioLevels", "ADBE Audio Levels": "audioLevels",
  "Camera Options": "cameraOption", "摄像机选项": "cameraOption", "ADBE Camera Options Group": "cameraOption",
  "Light Options": "lightOption", "灯光选项": "lightOption", "ADBE Light Options Group": "lightOption",
  "Material Options": "materialOption", "材质选项": "materialOption", "ADBE Material Options Group": "materialOption",
  "Contents": "contents", "内容": "contents", "ADBE Root Vectors Group": "contents",
  "Motion Trackers": "trackers", "动态跟踪器": "trackers", "ADBE MTrackers": "trackers",
};
// Effects and Masks as groups: called with a name or an index.
function __callableGroup(name, item) {
  var g = function (which) { return item(which); };
  Object.defineProperty(g, "name", { value: name });
  return g;
}
// A track point's properties: expression name, attribute, AE's name, Chinese
// name and match name, in AE's order (26.2.1; numbers count them).
var __TRACK_POINT = [
  ["featureCenter", "feature_center", "Feature Center", "功能中心", "ADBE MTracker Pt Feature Center"],
  ["featureSize", "feature_size", "Feature Size", "功能大小", "ADBE MTracker Pt Feature Size"],
  ["searchOffset", "search_offset", "Search Offset", "搜索位移", "ADBE MTracker Pt Search Ofst"],
  ["searchSize", "search_size", "Search Size", "搜索大小", "ADBE MTracker Pt Search Size"],
  ["confidence", "confidence", "Confidence", "可信度", "ADBE MTracker Pt Confidence"],
  ["attachPoint", "attach_point", "Attach Point", "附加点", "ADBE MTracker Pt Attach Pt"],
  ["attachPointOffset", "attach_offset", "Attach Point Offset", "附加点位移", "ADBE MTracker Pt Attach Pt Ofst"],
];
function __trackPoint(c, l, point, index) {
  function prop(p) { return __prop(c, l, point.path, p[1]); }
  var g = __callableGroup(point.name, function (which) {
    for (var i = 0; i < __TRACK_POINT.length; i++) {
      if (which === i + 1 || __TRACK_POINT[i].indexOf(which, 2) >= 0) return prop(__TRACK_POINT[i]);
    }
    throw __noMember(which, "Group");
  });
  g.propertyIndex = index;
  g.numProperties = __TRACK_POINT.length;
  __TRACK_POINT.forEach(function (p) {
    Object.defineProperty(g, p[0], { get: function () { return prop(p); } });
  });
  return g;
}
// ---- the Puppet effect's group (AE 26.2.1): effect("Puppet").arap.mesh("Mesh 1")
// .deform("Puppet Pin 1").position ----
// A group of `items` in AE's order, each [expression name, AE's name, Chinese
// name, match name, getter]. One without a getter is hidden: numbers count it,
// nothing reads it.
function __aeGroup(name, index, items) {
  var g = __callableGroup(name, function (which) {
    for (var i = 0; i < items.length; i++) {
      if (which === i + 1 || items[i].indexOf(which, 1) >= 0) {
        if (items[i][4]) return items[i][4]();
        break;
      }
    }
    if (typeof which === "number" && !(which >= 1 && which <= items.length)) throw new Error("index out of range");
    throw __noMember(which, "Group");
  });
  g.propertyIndex = index;
  g.numProperties = items.length;
  g.toString = function () { return name; };
  items.forEach(function (item) {
    if (item[0] && item[4]) Object.defineProperty(g, item[0], { get: item[4] });
  });
  return g;
}
// BAE's names of pins and meshes, which the UI shows as AE's Chinese ones.
var __PUPPET_WORDS = { "\u7f51\u683c": "Mesh", "\u64cd\u63a7\u70b9": "Puppet Pin", "\u91cd\u53e0": "Overlap", "\u786c\u5ea6": "Starch" };
function __puppetName(name) {
  var m = /^(\S+) (\d+)$/.exec(name);
  return m && Object.prototype.hasOwnProperty.call(__PUPPET_WORDS, m[1]) ? __PUPPET_WORDS[m[1]] + " " + m[2] : name;
}
// A list of pins or meshes: called with a name (else its translation) or number.
function __puppetList(name, items, make) {
  var g = __callableGroup(name, function (which) {
    if (typeof which === "number") {
      if (!(which >= 1 && which <= items.length)) throw new Error("index out of range");
      return make(items[which - 1], which);
    }
    for (var pass = 0; pass < 2; pass++) {
      for (var i = 0; i < items.length; i++) {
        var same = pass ? __puppetName(items[i].name) === __puppetName(which) : items[i].name === which;
        if (same) return make(items[i], i + 1);
      }
    }
    throw __noMember(which, "Group");
  });
  g.numProperties = items.length;
  g.toString = function () { return name; };
  return g;
}
var __PIN_TYPES = ["position", "starch", "bend", "advanced"];
function __puppetPin(c, l, legacy, pin, index) {
  function own(attr) { return function () { return __prop(c, l, pin.path, attr); }; }
  if (pin.group === "overlap") {
    return __aeGroup(pin.name, index, [
      ["position", "Position", "\u4f4d\u7f6e", "ADBE FreePin3 HghtPin Position", own("position")],
      ["inFront", "In Front", "\u524d\u9762", "ADBE FreePin3 HghtPin InFront", own("in_front")],
      ["extent", "Extent", "\u7a0b\u5ea6", "ADBE FreePin3 HghtPin Extent", own("extent")],
    ]);
  }
  if (pin.group === "starch") {
    return __aeGroup(pin.name, index, [
      ["position", "Position", "\u4f4d\u7f6e", "ADBE FreePin3 StrchPin Position", own("position")],
      ["amount", "Amount", "\u6570\u91cf", "ADBE FreePin3 StrchPin Amount", own("amount")],
      ["extent", "Extent", "\u7a0b\u5ea6", "ADBE FreePin3 StrchPin Extent", own("extent")],
    ]);
  }
  var turns = !legacy && (pin.kind === "bend" || pin.kind === "advanced");
  return __aeGroup(pin.name, index, [
    ["", "Vertex Offset", "\u9876\u70b9\u4f4d\u79fb", "ADBE FreePin3 PosPin Vtx Offset"],
    ["", "Vertex Index", "\u9876\u70b9\u7d22\u5f15", "ADBE FreePin3 PosPin Vtx Index"],
    ["pinType", "Pin Type", "\u56fa\u5b9a\u7c7b\u578b", "ADBE FreePin3 PosPin Type",
      function () { return __fixed(__PIN_TYPES.indexOf(pin.kind) + 1); }],
    ["position", "Position", "\u4f4d\u7f6e", "ADBE FreePin3 PosPin Position", own("position")],
    ["scale", "Scale", "\u7f29\u653e", "ADBE FreePin3 PosPin Scale", turns && own("scale")],
    ["rotation", "Rotation", "\u65cb\u8f6c", "ADBE FreePin3 PosPin Rotation", turns && own("rotation")],
  ]);
}
function __puppetGroup(c, l, effect, info) {
  // Starch pins are the Legacy engine's own; the Advanced one has them among the others.
  var meshes = [];
  info.pins.forEach(function (pin) {
    pin.group = pin.kind === "overlap" || pin.kind === "starch" && info.legacy ? pin.kind : "deform";
    var mesh = meshes.find(function (m) { return m.name === pin.mesh; });
    if (!mesh) meshes.push(mesh = { name: pin.mesh, pins: [] });
    mesh.pins.push(pin);
  });
  function mesh(m, index) {
    function pins(name, group) {
      var of = m.pins.filter(function (p) { return p.group === group; });
      return function () {
        return __puppetList(name, of, function (pin, i) { return __puppetPin(c, l, info.legacy, pin, i); });
      };
    }
    function number(id) { return function () { return __prop(c, l, effect, id); }; }
    return __aeGroup(m.name, index, [
      ["", "Mesh", "\u7f51\u683c", "ADBE FreePin3 Mesh", function () { return __aeGroup("Mesh", 1, []); }],
      ["triangles", "Triangles", "\u4e09\u89d2\u5f62", "ADBE FreePin3 Mesh Tri Count",
        info.legacy && function () { return __fixed(Math.round(35 * number("param:0005")().value)); }],
      ["density", "Density", "\u5bc6\u5ea6", "ADBE FreePin3 Mesh Tri Density", !info.legacy && number("param:0005")],
      ["expansion", "Expansion", "\u6269\u5c55", "ADBE FreePin3 Mesh Expansion", number("param:0004")],
      ["deform", "Deform", "\u53d8\u5f62", "ADBE FreePin3 PosPins", pins("Deform", "deform")],
      ["overlap", "Overlap", "\u91cd\u53e0", "ADBE FreePin3 HghtPins", pins("Overlap", "overlap")],
      ["", "Starch", "\u786c\u5ea6", "ADBE FreePin3 StarchPins", info.legacy && pins("Starch", "starch")],
    ]);
  }
  return __aeGroup("arap", 4, [
    ["", "Auto-traced Shapes", "\u81ea\u52a8\u8ffd\u8e2a\u5f62\u72b6", "ADBE FreePin3 Outlines",
      function () { return __aeGroup("Auto-traced Shapes", 1, []); }],
    ["mesh", "Mesh", "\u7f51\u683c", "ADBE FreePin3 Mesh Group", function () { return __puppetList("Mesh", meshes, mesh); }],
  ]);
}
function __layerContent(which) { return __content(this.__c, this.__l, "", which); }
// A callable layer (`thisLayer("Effects")`), made without `new` (the object
// `new` would make is not the layer) from an arrow (cheaper to create).
function Layer(c, l) {
  var layer = (name) => {
    var group = Object.prototype.hasOwnProperty.call(__layerGroups, name) ? __layerGroups[name] : undefined;
    switch (group) {
      case "transform": return __namedTransform(layer);
      case "effects": return __callableGroup("Effects", function (x) { return layer.effect(x); });
      case "masks": return __callableGroup("Masks", function (x) { return layer.mask(x); });
      case "contents": return __callableGroup("Contents", function (x) { return layer.content(x); });
      case "trackers": return __callableGroup("Motion Trackers", function (x) { return layer.motionTracker(x); });
      case undefined: throw __noMember(name, "Group");
      default: return layer[group];
    }
  };
  delete layer.name; // Use the layer name getter on the prototype.
  Object.setPrototypeOf(layer, Layer.prototype);
  layer.__c = c;
  layer.__l = l;
  return layer;
}
Layer.prototype = {
  // Layer facts are fetched on first use (most expressions need none).
  get __info() { return this.__i || (this.__i = __layerInfo(this.__c, this.__l)); },
  get __path() { return this.__info.path; },
  get name() { return this.__info.name; },
  toString: function () { return this.name; },
  get index() { return this.__l + 1; },
  get inPoint() { return this.__info.inPoint; },
  get outPoint() { return this.__info.outPoint; },
  get startTime() { return this.__info.startTime; },
  get stretch() { return this.__info.stretch; },
  get hasParent() { return this.__info.parent >= 0; },
  get parent() {
    if (this.__info.parent < 0) throw new Error("layer has no parent, can\u2019t use .parent");
    return Layer(this.__c, this.__info.parent);
  },
  get enabled() { return this.__info.enabled; },
  get active() { return this.__info.enabled && __now >= Math.min(this.inPoint, this.outPoint) && __now < Math.max(this.inPoint, this.outPoint); },
  get hasVideo() { return this.__info.hasVideo; },
  get hasAudio() { return this.__info.hasAudio; },
  get audioActive() { return this.hasAudio && this.active; },
  // A null is a 100 × 100 solid in AE; cameras and lights have no size.
  get width() { return this.__size(0); },
  get height() { return this.__size(1); },
  __size: function (i) {
    var k = this.__info.kind;
    if (k === "camera" || k === "light") return undefined;
    if (k === "null") return 100;
    return i === 0 ? this.__info.width : this.__info.height;
  },
  // A precomp's comp, else the footage item (solids, footage).
  get source() {
    if (this.__info.sourceComp >= 0) return new Comp(this.__info.sourceComp);
    var f = __h.layerFootage(this.__c, this.__l);
    if (!f) throw new Error("this layer has no source");
    return new Footage(f);
  },
  get transform() { return new __Transform(this); },
  get anchorPoint() { return this.transform.anchorPoint; },
  get position() { return this.transform.position; },
  get scale() { return this.transform.scale; },
  get rotation() { return this.transform.rotation; },
  get zRotation() { return this.transform.rotation; },
  get xRotation() { return this.transform.xRotation; },
  get yRotation() { return this.transform.yRotation; },
  get orientation() { this.__only3d("orientation"); return this.transform.orientation; },
  get opacity() { return this.transform.opacity; },
  __only3d: function (name) {
    var k = this.__info.kind;
    if (!this.__info.threeD && k !== "camera" && k !== "light") {
      throw new Error("layer property named " + name + " only exists for 3D layers");
    }
  },
  get pointOfInterest() { return this.transform.pointOfInterest; },
  get timeRemap() {
    if (!this.__info.timeRemap) throw new Error("Layer doesn\u2019t have time remapping on; can\u2019t use timeRemap property");
    return __prop(this.__c, this.__l, "", "time_remap");
  },
  get marker() { return new MarkerProperty(this.__c, this.__l); },
  // What only some types of layers have is undefined on the others (AE: its
  // presets ask `thisLayer.text || thisLayer.content` where a layer's points
  // are the comp's).
  __is: function (kind) { return this.__info.kind === kind; },
  get text() { return this.__is("text") ? new __TextGroup(this.__c, this.__l) : undefined; },
  sourceRectAtTime: function (t, includeExtents) {
    var r = __h.sourceRect(this.__c, this.__l, t === undefined ? __now : t, !!includeExtents);
    return { top: r[1], left: r[0], width: r[2], height: r[3] };
  },
  get content() { return this.__is("shape") ? __layerContent : undefined; },
  get rotationX() { return this.transform.xRotation; },
  get rotationY() { return this.transform.yRotation; },
  get rotationZ() { return this.transform.rotation; },
  get cameraOption() { return this.__is("camera") ? __optionGroup(this, "Camera Options", __CAMERA_OPTIONS) : undefined; },
  get lightOption() { return this.__is("light") ? __optionGroup(this, "Light Options", __LIGHT_OPTIONS) : undefined; },
  get materialOption() { return __optionGroup(this, "Material Options", __MATERIAL_OPTIONS); },
  // A layer without audio has Audio Levels too, at [0, 0] (AE).
  get audioLevels() {
    if (!this.hasAudio) return __fixed([0, 0]);
    return __prop(this.__c, this.__l, "", "audio:levels");
  },
  sampleImage: function (point, radius, postEffect, t) {
    var p = __deepVal(point), r = radius === undefined ? [0.5, 0.5] : __deepVal(radius);
    return __h.sampleImage(this.__c, this.__l, [p[0], p[1], r[0], r[1],
      postEffect === undefined || postEffect ? 1 : 0, t === undefined ? __now : t]);
  },
  sourceTime: function (t) {
    if (t === undefined) t = __now;
    return (t - this.startTime) * 100 / this.stretch;
  },
  // A pre-comp layer's Essential Property (AE): its own value of a property
  // its comp publishes, else the comp's (at the layer's source time).
  // `essentialProperty` is AE's other name for it.
  masterProperty: function (nameOrIndex) {
    var m = __h.master(this.__c, this.__l, nameOrIndex);
    if (m == null) {
      if (typeof nameOrIndex === "number") throw new Error("masterProperty() index out of range");
      throw __missing("property", nameOrIndex);
    }
    if (m.own) return __prop(this.__c, this.__l, "", m.attr);
    return __fixed(__prop(m.c, m.l, m.prim, m.attr).valueAtTime(this.sourceTime(__now)));
  },
  essentialProperty: function (nameOrIndex) { return this.masterProperty(nameOrIndex); },
  effect: function (nameOrIndex) {
    // The host answers undefined when nothing matches.
    var effect = __h.effect(this.__c, this.__l, nameOrIndex);
    if (effect == null) {
      if (typeof nameOrIndex === "number") throw new Error("effect() index out of range");
      throw __missing("effect", nameOrIndex);
    }
    var c = this.__c, l = this.__l, p = effect.path;
    function arap() { return __puppetGroup(c, l, p, __h.puppet(c, l, p)); }
    var fx = function (param) {
      if (effect.puppet && (param === 4 || param === "arap" || param === "ADBE FreePin3 ARAP Group")) return arap();
      var a = __h.param(c, l, p, param);
      if (a == null) throw __noMember(param, "Group");
      if (effect.layerControl) {
        var index = __h.effectLayer(c, l, p, a, __now);
        return index < 0 ? null : Layer(c, index);
      }
      return __prop(c, l, p, a);
    };
    fx.param = fx;
    if (effect.puppet) Object.defineProperty(fx, "arap", { get: arap });
    Object.defineProperty(fx, "name", { value: effect.name });
    fx.propertyIndex = effect.index;
    fx.active = effect.active;
    fx.numProperties = effect.numProperties;
    fx.toString = function () { return effect.name; };
    return fx;
  },
  mask: function (nameOrIndex) {
    var info = __h.mask(this.__c, this.__l, nameOrIndex);
    if (info == null) throw __missing("mask", nameOrIndex);
    var c = this.__c, l = this.__l, p = info.path;
    function mask(name) {
      switch (name) {
        case "Mask Path": case "蒙版路径": return mask.maskPath;
        case "Mask Feather": case "蒙版羽化": return mask.maskFeather;
        case "Mask Opacity": case "蒙版不透明度": return mask.maskOpacity;
        case "Mask Expansion": case "蒙版扩展": return mask.maskExpansion;
        default: throw __noMember(name, "Group");
      }
    }
    mask.toString = function () { return info.name; };
    return Object.defineProperties(mask, {
      name: { value: info.name, writable: true, configurable: true },
      propertyIndex: { value: info.index, writable: true, configurable: true },
      invert: { value: info.inverted, writable: true, configurable: true },
      maskPath: { get: function () { return __prop(c, l, p, "path"); } },
      maskFeather: { get: function () { return __prop(c, l, p, "feather"); } },
      maskOpacity: { get: function () { return __prop(c, l, p, "opacity"); } },
      maskExpansion: { get: function () { return __prop(c, l, p, "expansion"); } },
    });
  },
  // A motion tracker: called with a track point's name or number (AE).
  motionTracker: function (nameOrIndex) {
    var info = __h.tracker(this.__c, this.__l, nameOrIndex);
    if (info == null) throw __noMember(nameOrIndex, "Group");
    var c = this.__c, l = this.__l, points = info.points;
    var tracker = __callableGroup(info.name, function (which) {
      for (var i = 0; i < points.length; i++) {
        if (which === i + 1 || which === points[i].name) return __trackPoint(c, l, points[i], i + 1);
      }
      throw __noMember(which, "Group");
    });
    tracker.propertyIndex = info.index;
    tracker.numProperties = points.length;
    return tracker;
  },
  __xf: function (kind, point, t) {
    return __h.xform(this.__c, this.__l, t === undefined ? __now : __val(t), kind, __val(point));
  },
  toComp: function (p, t) { return this.__xf(0, p, t); },
  fromComp: function (p, t) { return this.__xf(1, p, t); },
  toWorld: function (p, t) { return this.__xf(4, p, t); },
  fromWorld: function (p, t) { return this.__xf(5, p, t); },
  toCompVec: function (p, t) { return this.__xf(2, p, t); },
  fromCompVec: function (p, t) { return this.__xf(3, p, t); },
  toWorldVec: function (p, t) { return this.__xf(6, p, t); },
  fromCompToSurface: function (p, t) { return this.__xf(8, p, t); },
  fromWorldVec: function (p, t) { return this.__xf(7, p, t); },
};

// ---- camera, light and material options (AE: layer.zoom, cameraOption.zoom …) ----
var __CAMERA_OPTIONS = {
  zoom: "camera:zoom", depthOfField: "camera:depth_of_field", focusDistance: "camera:focus_distance",
  aperture: "camera:aperture", blurLevel: "camera:blur_level",
  irisShape: "camera:iris_shape", irisRotation: "camera:iris_rotation",
  irisRoundness: "camera:iris_roundness", irisAspectRatio: "camera:iris_aspect_ratio",
  irisDiffractionFringe: "camera:iris_diffraction_fringe", highlightGain: "camera:highlight_gain",
  highlightThreshold: "camera:highlight_threshold", highlightSaturation: "camera:highlight_saturation",
};
var __LIGHT_OPTIONS = {
  intensity: "light:intensity", color: "light:color", coneAngle: "light:cone_angle",
  coneFeather: "light:cone_feather", radius: "light:radius", falloffDistance: "light:falloff_distance",
  shadowDarkness: "light:shadow_darkness", shadowDiffusion: "light:shadow_diffusion",
  castsShadows: "light:casts_shadows",
};
var __MATERIAL_OPTIONS = {
  castsShadows: "material:casts_shadows", lightTransmission: "material:light_transmission",
  acceptsShadows: "material:accepts_shadows", acceptsLights: "material:accepts_lights",
  ambient: "material:ambient", diffuse: "material:diffuse", specular: "material:specular_intensity",
  specularIntensity: "material:specular_intensity", shininess: "material:specular_shininess",
  specularShininess: "material:specular_shininess", metal: "material:metal",
};
function __optionGroup(layer, name, options) {
  var g = { name: name };
  for (var k in options) {
    (function (attr) {
      Object.defineProperty(g, k, { get: function () { return __prop(layer.__c, layer.__l, "", attr); } });
    })(options[k]);
  }
  return g;
}
// The same on the layer itself (AE: thisComp.layer("Camera 1").zoom).
(function () {
  function define(name, get) {
    if (!(name in Layer.prototype)) Object.defineProperty(Layer.prototype, name, { get: get });
  }
  function attrGetter(kind, attr) {
    return function () { return this.__is(kind) ? __prop(this.__c, this.__l, "", attr) : undefined; };
  }
  // Material Options exist on 3D layers only (AE names the property in the error).
  function materialGetter(name, attr) {
    return function () { this.__only3d(name); return __prop(this.__c, this.__l, "", attr); };
  }
  [["camera", __CAMERA_OPTIONS], ["light", __LIGHT_OPTIONS]].forEach(function (o) {
    for (var k in o[1]) if (k !== "castsShadows") define(k, attrGetter(o[0], o[1][k]));
  });
  for (var k in __MATERIAL_OPTIONS) if (k !== "castsShadows") define(k, materialGetter(k, __MATERIAL_OPTIONS[k]));
  // A light's own Casts Shadows; any other layer's Material Option.
  define("castsShadows", function () {
    if (this.__info.kind === "light") return __prop(this.__c, this.__l, "", "light:casts_shadows");
    this.__only3d("castsShadows");
    return __prop(this.__c, this.__l, "", "material:casts_shadows");
  });
})();

// ---- markers (AE: thisLayer.marker, thisComp.marker, MarkerKey) ----
function MarkerProperty(c, l) { this.__c = c; this.__l = l; this.__m = null; }
MarkerProperty.prototype = {
  get __keys() {
    if (this.__m === null) {
      this.__m = __h.markers(this.__c, this.__l).map(function (m, i) { return new MarkerKey(m, i + 1); });
    }
    return this.__m;
  },
  get numKeys() { return this.__keys.length; },
  // key(index) or key(comment), as AE.
  key: function (k) {
    var ks = this.__keys;
    if (typeof k === "string") {
      for (var i = 0; i < ks.length; i++) if (ks[i].comment === k) return ks[i];
      throw new Error("No marker named '" + k + "'");
    }
    k = __val(k);
    if (k < 1 || k > ks.length) throw new Error("This property has no keyframe number " + k);
    return ks[k - 1];
  },
  nearestKey: function (t) {
    var ks = this.__keys, best = -1, bd = Infinity;
    for (var i = 0; i < ks.length; i++) {
      var d = Math.abs(ks[i].time - t);
      if (d < bd) { bd = d; best = i; }
    }
    if (best < 0) throw new Error("This property has no keyframes");
    return ks[best];
  },
};
function MarkerKey(m, index) {
  this.time = m.time;
  this.index = index;
  this.duration = m.duration;
  this.comment = m.comment;
  this.value = m.comment;
  this.chapter = m.chapter;
  this.url = m.url;
  this.frameTarget = m.frameTarget;
  this.eventCuePoint = true;
  this.cuePointName = m.cuePointName;
  this.parameters = {};
  this.protectedRegion = m.protectedRegion;
}

function Comp(c) { this.__c = c; this.__i = null; }
Comp.prototype = {
  toString: function () { return "[object Comp]"; },
  get marker() { return new MarkerProperty(this.__c, -1); },
  get __info() { return this.__i || (this.__i = __compInfo(this.__c)); },
  get name() { return this.__info.name; },
  get width() { return this.__info.width; },
  get height() { return this.__info.height; },
  get duration() { return this.__info.duration; },
  get frameDuration() { return this.__info.frameDuration; },
  get pixelAspect() { return this.__info.pixelAspect; },
  get numLayers() { return this.__info.numLayers; },
  get ntscDropFrame() { return this.__info.ntscDropFrame; },
  get displayStartTime() { return this.__info.displayStartTime; },
  get bgColor() { return this.__info.bgColor; },
  get shutterAngle() { return this.__info.shutterAngle; },
  get shutterPhase() { return this.__info.shutterPhase; },
  get activeCamera() {
    if (this.__info.activeCamera < 0) throw new Error("No active camera at time " + timeToTimecode(__now, 1 / __compInfo(__env_c).frameDuration));
    return Layer(this.__c, this.__info.activeCamera);
  },
  layer: function (nameOrIndex, relIndex) {
    if (arguments.length < 1 || arguments.length > 2) throw new Error("layer() requires 1 or 2 arguments");
    if (nameOrIndex instanceof Layer) {
      return this.layer(nameOrIndex.index + (relIndex || 0));
    }
    if (nameOrIndex instanceof Property) nameOrIndex = __val(nameOrIndex);
    var l = __h.layerIndex(this.__c, nameOrIndex);
    if (l < 0) {
      if (typeof nameOrIndex === "number") throw new Error("layer index " + Math.floor(nameOrIndex) + " out of range");
      throw __missing("layer", nameOrIndex, true);
    }
    return Layer(this.__c, l);
  },
};

function comp(name) {
  var c = __h.compByName(String(name));
  if (c < 0) throw __missing("comp", name);
  return new Comp(c);
}

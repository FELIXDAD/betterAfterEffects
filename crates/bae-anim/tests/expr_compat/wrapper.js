function __N(x) {
  if (x !== x) return "NaN";
  if (x === Infinity) return "Infinity";
  if (x === -Infinity) return "-Infinity";
  var r = Math.round(x * 1000000) / 1000000;
  if (r === 0) r = 0;
  return String(r);
}
function __S(v, d) {
  if (d > 4) return "...";
  if (v === null) return "null";
  var t = typeof v;
  if (t === "undefined") return "undefined";
  if (t === "number") return __N(v);
  if (t === "boolean") return String(v);
  if (t === "string") return "\"" + v + "\"";
  if (t === "function") return "<function>";
  if (v instanceof Array) {
    var a = [];
    for (var i = 0; i < v.length; i++) a.push(__S(v[i], d + 1));
    return "[" + a.join(",") + "]";
  }
  if (v instanceof String) return "String(\"" + v + "\")";
  if (v instanceof Number) return "Number(" + __N(v + 0) + ")";
  var n;
  try { n = v.name; } catch (e) { n = undefined; }
  return "<" + t + (typeof n === "string" ? " " + n : "") + ">";
}
var __r;
try {
  __r = __S((
/*EXPR*/
  ), 0);
} catch (__e) {
  __r = "ERR: " + (__e && __e.message !== undefined ? __e.message : String(__e));
}
__r;

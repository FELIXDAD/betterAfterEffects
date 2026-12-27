// What After Effects says of its properties (dumped from AE 26.2.1): their
// least and greatest value and unit, whether they vary over time and take
// expressions; and the members every property and group has.
(function (g) {
  "use strict";
  var H = __lib.host;
  // "min|max|unit|varies, takes expressions": the properties, without
  // "ADBE ". C: the range of a color. None of these for one that is not here.
  // The numbers BAE keeps in a range have it from there (`ranged`).
  var TABLE = {
    "||%|11": "Ambient Coefficient,Camera Blur Level,Diffuse Coefficient,Hole Bevel Depth,Iris Roundness," +
      "Layer Fill Opacity2,Light Intensity,Light Shadow Darkness,Light Transmission,Mask Opacity," +
      "Metal Coefficient,Opacity,Scale,Shininess Coefficient,Specular Coefficient,Text Anchor Point Align," +
      "Text Character Correlation,Text Expressible Amount,Text Levels Max Ease,Text Levels Min Ease," +
      "Text Selector Max Amount,Text Selector Smoothness,Text Wiggly Max Amount,Text Wiggly Min Amount," +
      "Vector Correlation,Vector Fill Opacity,Vector Grad Scale,Vector Group Opacity,Vector Repeater Opacity 1," +
      "Vector Repeater Opacity 2,Vector Repeater Scale,Vector Scale,Vector Star Inner Roundess," +
      "Vector Star Outer Roundess,Vector Stroke Opacity,Vector Taper End Ease,Vector Taper End Length," +
      "Vector Taper End Width,Vector Taper Start Ease,Vector Taper Start Length,Vector Taper Start Width," +
      "Vector Taper Wave Amount,Vector Trim End,Vector Trim Start,Vector Wiggler Scale," +
      "bevelEmboss/highlightOpacity,bevelEmboss/shadowOpacity,bevelEmboss/strengthRatio,chromeFX/opacity," +
      "dropShadow/chokeMatte,dropShadow/noise,dropShadow/opacity,frameFX/opacity," +
      "gradientFill/gradientSmoothness,gradientFill/opacity,gradientFill/scale,innerGlow/chokeMatte," +
      "innerGlow/gradientSmoothness,innerGlow/inputRange,innerGlow/noise,innerGlow/opacity," +
      "innerGlow/shadingNoise,innerShadow/chokeMatte,innerShadow/noise,innerShadow/opacity,outerGlow/chokeMatte," +
      "outerGlow/gradientSmoothness,outerGlow/inputRange,outerGlow/noise,outerGlow/opacity," +
      "outerGlow/shadingNoise,patternFill/opacity,patternFill/scale,solidFill/opacity",
    "|||11": "Bevel Depth,Extrsn Depth,Iris Aspect Ratio,Iris Diffraction Fringe,Iris Highlight Gain," +
      "Iris Highlight Threshold,Iris Hightlight Saturation,Iris Shape,Text Wiggly Random Seed," +
      "Vector Ellipse Size,Vector Offset Copies,Vector Offset Miter Limit,Vector Random Seed," +
      "Vector Rect Roundness,Vector Rect Size,Vector Repeater Copies,Vector Roughen Detail," +
      "Vector Roughen Points,Vector Roughen Size,Vector RoundCorner Radius,Vector Skew,Vector Star Inner Radius," +
      "Vector Star Outer Radius,Vector Star Points,Vector Stroke Miter Limit,Vector Stroke Width," +
      "Vector Taper Wavelength,Vector Zigzag Detail,Vector Zigzag Points,Vector Zigzag Size," +
      "bevelEmboss/bevelDirection,bevelEmboss/bevelStyle,bevelEmboss/bevelTechnique,bevelEmboss/blur," +
      "bevelEmboss/highlightMode,bevelEmboss/shadowMode,bevelEmboss/softness,chromeFX/blur,chromeFX/distance," +
      "chromeFX/mode2,dropShadow/blur,dropShadow/distance,dropShadow/mode2,frameFX/mode2,frameFX/size," +
      "frameFX/style,gradientFill/mode2,gradientFill/type,innerGlow/AEColorChoice,innerGlow/blur," +
      "innerGlow/glowTechnique,innerGlow/innerGlowSource,innerGlow/mode2,innerShadow/blur,innerShadow/distance," +
      "innerShadow/mode2,outerGlow/AEColorChoice,outerGlow/blur,outerGlow/glowTechnique,outerGlow/mode2," +
      "patternFill/mode2,solidFill/mode2",
    "|||10": "Index of Refraction,Layer Source Alternate,Light Falloff Distance,Light Falloff Start,Marker," +
      "Text Blur,Text Character Offset,Text Character Replace,Text First Margin,Text Force Align Path," +
      "Text Last Margin,Text Line Spacing,Text Perpendicular To Path,Text Random Seed,Text Reverse Path," +
      "Text Skew,Text Stroke Width,Text Tracking Amount,Text VF Axis 1,Text VF Axis 2,Text VF Axis 3," +
      "Text VF Axis 4,Text VF Axis 5,Text VF Axis 6,Text VF Axis 7,Text VF Axis 8,Vector Grad Colors," +
      "Vector Stroke Dash 1,Vector Stroke Dash 2,Vector Stroke Dash 3,Vector Stroke Gap 1,Vector Stroke Gap 2," +
      "Vector Stroke Gap 3,Vector Stroke Offset,Vector Taper EndWidthPx,Vector Taper StartWidthPx," +
      "Vector Taper Wave Cycles,gradientFill/gradient,innerGlow/gradient,outerGlow/gradient",
    "||deg|11": "Global Altitude2,Global Angle2,Iris Rotation,Orientation,Rotate X,Rotate Y,Rotate Z," +
      "Text Spatial Phase,Text Temporal Phase,Vector Grad Rotation,Vector Repeater Rotation,Vector Rotation," +
      "Vector Skew Axis,Vector Spatial Phase,Vector Star Rotation,Vector Taper Wave Phase,Vector Temporal Phase," +
      "Vector Trim Offset,Vector Wiggler Rotation,bevelEmboss/localLightingAltitude," +
      "bevelEmboss/localLightingAngle,chromeFX/localLightingAngle,dropShadow/localLightingAngle," +
      "gradientFill/angle,innerShadow/localLightingAngle",
    "||px|11": "Anchor Point,Camera Aperture,Camera Focus Distance,Camera Zoom,Mask Feather,Mask Offset," +
      "Position,Vector Anchor,Vector Ellipse Position,Vector Grad End Pt,Vector Grad Start Pt,Vector Position," +
      "Vector Rect Position,Vector Repeater Anchor,Vector Repeater Position,Vector Star Position," +
      "Vector Twist Center,Vector Wiggler Anchor,Vector Wiggler Position,gradientFill/offset,patternFill/phase",
    "||%|10": "Fresnel Coefficient,Glossiness Coefficient,Light Backgd Blur,Light Backgd Opacity," +
      "Light Cone Feather 2,Reflection Coefficient,Text Fill Brightness,Text Fill Opacity,Text Fill Saturation," +
      "Text Line Anchor,Text Opacity,Text Scale 3D,Text Stroke Brightness,Text Stroke Opacity," +
      "Text Stroke Saturation,Transp Rolloff,Transparency Coefficient,Vector Grad HiLite Length",
    "-C|C||11": "Light Color,Vector Fill Color,Vector Stroke Color,bevelEmboss/highlightColor," +
      "bevelEmboss/shadowColor,chromeFX/color,dropShadow/color,frameFX/color,innerGlow/color,innerShadow/color," +
      "outerGlow/color,solidFill/color",
    "|||00": "Accepts Lights,Accepts Shadows,Appears in Reflections,Bevel Direction,Bevel Styles,Casts Shadows," +
      "Envir Appear in Reflect,Light Backgd Visible,Text Path,Text Randomize Order,Vector Offset Line Join",
    "1|2||00": "Text Character Range,Text Range Units,Vector Composite Order,Vector Fill Rule,Vector Grad Type," +
      "Vector Repeater Order,Vector Star Type,Vector Taper Length Units,Vector Taper Wave Units,Vector Trim Type",
    "0|1||11": "bevelEmboss/useGlobalAngle,chromeFX/invert,dropShadow/layerConceals,dropShadow/useGlobalAngle," +
      "gradientFill/align,gradientFill/reverse,innerShadow/useGlobalAngle,patternFill/align",
    "||deg|10": "Light Cone Angle,Text Fill Hue,Text Rotation,Text Rotation X,Text Rotation Y,Text Skew Axis," +
      "Text Stroke Hue,Vector Grad HiLite Angle",
    "||px|10": "Light Shadow Diffusion,Position_0,Position_1,Position_2,Text Anchor Point 3D,Text Position 3D",
    "1|3||00": "Text Render Order,Text Variable Font Spacing,Vector Shape Direction,Vector Stroke Line Cap," +
      "Vector Stroke Line Join",
    "1|4||00": "Text Anchor Point Option,Text Character Change Type,Text Range Type2,FreePin3 PosPin Type",
    "-100|100|%|11": "Text Percent End,Text Percent Offset,Text Percent Start",
    "-C|C||10": "Shadow Color,Text Fill Color,Text Stroke Color",
    "-99999|99999||10": "Text Index End,Text Index Offset,Text Index Start",
    "1|29||00": "Text Character Blend Mode,Vector Blend Mode",
    "-100|100|%|10": "Plane Curvature",
    "1|3||11": "Light Falloff Type",
    "||dB|11": "Audio Levels",
    "2|256||10": "Plane Subdivision",
    "1|6||00": "Text Range Shape",
    "1|6||11": "Text Selector Mode",
    "1|3||10": "Text Track Type",
    "||s|10": "Time Remapping",
    "1|5||00": "Vector Merge Type",
    // The Puppet effect's own.
    "2|1500||00": "FreePin3 Mesh Tri Count",
    "0|12||00": "FreePin3 Mesh Tri Density",
    "-2000|2000||00": "FreePin3 Mesh Expansion",
    "-1|||00": "FreePin3 PosPin Vtx Index",
    "-10000|10000||11": "FreePin3 PosPin Scale"
  };
  var COLOR = 3921568.62745098;
  var UNITS = {
    en: { px: "pixels", "%": "percent", deg: "degrees", s: "seconds", dB: "dB" },
    zh: { px: "像素", "%": "百分比", deg: "度", s: "秒", dB: "dB" }
  };
  var byName = null;
  function known(p) {
    if (!byName) {
      byName = new Map();
      for (var key in TABLE) {
        var v = key.split("|"), end = function (t) { return t === "" ? undefined : t === "C" ? COLOR : t === "-C" ? -COLOR : Number(t); };
        var entry = { min: end(v[0]), max: end(v[1]), unit: v[2], varies: v[3][0] === "1", expression: v[3][1] === "1" };
        TABLE[key].split(",").forEach(function (name) { byName.set(name.indexOf("/") < 0 ? "ADBE " + name : name, entry); });
      }
    }
    return ranged(p, p._range || byName.get(p._m) || { unit: "", varies: true, expression: true });
  }
  // `v` with the range BAE keeps the property's numbers in.
  function ranged(p, v) {
    var range = v.min === undefined && v.max === undefined && p._a && H("range", { path: p._p, attr: p._a });
    if (!range) return v;
    var end = function (n) { return n === null ? undefined : n; };
    return { min: end(range[0]), max: end(range[1]), unit: v.unit, varies: v.varies, expression: v.expression };
  }
  function limit(p, which, word) {
    var v = known(p)[which];
    if (v === undefined) throw new Error("After Effects error: The property has no " + word + " value.");
    return v;
  }
  // ---- values past a property's limits (AE 26.2.1) ----
  // A refused call: AE's error, and its number.
  function refuse(call, parameter, why) {
    var e = new Error("After Effects error: Unable to call \u201c" + call + "\u201d because of parameter " + parameter + ". " + why);
    e.number = 1;
    throw e;
  }
  g.__refuse = refuse;
  // AE keeps numbers in 32 bits, and writes them with two decimals.
  function single(v) {
    if (v === 0 || !isFinite(v)) return v;
    if (Math.abs(v) > 3.40282356e38) return v < 0 ? -Infinity : Infinity;
    var step = Math.pow(2, Math.floor(Math.log(Math.abs(v)) / Math.LN2) - 23);
    return Math.round(v / step) * step;
  }
  function written(v) {
    v = single(v);
    if (!isFinite(v)) return v < 0 ? "-inf" : "inf";
    if (Math.abs(v) >= 1e18) return v.toExponential(6);
    return v.toFixed(2).replace(/\.?0+$/, "");
  }
  // `v`, parameter `parameter` of `call`, as `p` takes it. One number past a
  // limit is refused, those of a list (a feather, a color) are brought back
  // to it; a property without limits takes any. (Expressions and keyframes
  // that ease past a limit are `bae-anim`'s.)
  g.__within = function (p, call, parameter, v) {
    if (v === undefined) refuse(call, parameter, "Value is undefined.");
    var range = known(p), min = range.min, max = range.max;
    if (v !== v) refuse(call, parameter, "NaN is not a number.");
    // (A script's own array: no `map`, no `forEach`.)
    for (var i = 0; Array.isArray(v) && i < v.length; i++)
      if (v[i] !== v[i] || typeof v[i] === "boolean" || typeof v[i] === "string" && Number(v[i]) !== Number(v[i]))
        refuse(call, parameter, "Value \u201c" + v[i] + "\u201d of element " + i + " in the array is not a valid float.");
    if (min === undefined && max === undefined) return v;
    var least = min === undefined ? -Infinity : min, most = max === undefined ? Infinity : max;
    var into = function (n) { return typeof n === "number" ? Math.min(Math.max(n, least), most) : n; };
    if (Array.isArray(v) && (v.length !== 1 || Array.isArray(p.value))) {
      if (!Array.isArray(p.value)) refuse(call, parameter, "Array is not a number.");
      for (var list = [], j = 0; j < v.length; j++) list.push(into(v[j]));
      return list;
    }
    if (v !== null && typeof v === "object" && !Array.isArray(v)) return v;
    // Text that is a number, true and false, a list of one.
    var text = Array.isArray(v) ? v[0] : v, n = text === "" ? NaN : Number(text);
    if (n !== n) refuse(call, parameter, text + " is not a number.");
    if (single(n) < single(least) || single(n) > single(most)) {
      if (call === "setValue" && p.numKeys)
        throw new Error("After Effects error: Can not call setValue() on a property with keyframes. " +
          "Use setValueAtTime() or setValueAtKey() instead.");
      if (max !== undefined && min !== undefined)
        refuse(call, parameter, "Value " + written(n) + " out of range " + written(min) + " to " + written(max) + ".");
      if (max !== undefined) refuse(call, parameter, "Value " + written(n) + " is greater-than-" + written(max) + ".");
      // (What AE says where the least is above 0: a camera's zoom, a star's points.)
      refuse(call, parameter, min > 0 ? "The range has no values." : "Value " + written(n) + " is less-than-" + written(min) + ".");
    }
    return into(n);
  };
  function notIndexed(what) {
    throw new Error("After Effects error: Can not \u201c" + what + "\u201d with this property, because the parent is not an " +
      "INDEXED_GROUP (e.g. parentProperty.propertyType != PropertyType.INDEXED_GROUP).");
  }
  g.__notIndexed = notIndexed;
  function getters(proto, members) {
    for (var k in members) Object.defineProperty(proto, k, { configurable: true, get: members[k] });
  }
  var no = function () { return false; }, yes = function () { return true; };
  getters(g.Property.prototype, {
    hasMin: function () { return known(this).min !== undefined; },
    hasMax: function () { return known(this).max !== undefined; },
    minValue: function () { return limit(this, "min", "minimum"); },
    maxValue: function () { return limit(this, "max", "maximum"); },
    unitsText: function () { return UNITS[g.app.isoLanguage === "zh_CN" ? "zh" : "en"][known(this).unit] || ""; },
    canVaryOverTime: function () { return known(this).varies; },
    canSetExpression: function () { return known(this).expression; },
    active: yes, elided: no, isEffect: no, isMask: no, canSetEnabled: no
  });
  // A name and the eye switch: what AE says of a property that has neither.
  function named(proto) {
    var name = Object.getOwnPropertyDescriptor(proto, "name").get;
    Object.defineProperty(proto, "name", {
      configurable: true, enumerable: true, get: name,
      set: function (v) { if (String(v) !== name.call(this)) notIndexed("set name"); },
    });
    Object.defineProperty(proto, "enabled", {
      configurable: true, enumerable: true, get: yes,
      set: function (v) {
        if (v) return;
        throw new Error("After Effects error: Can not set enabled on this property, because canSetEnabled is false.");
      },
    });
  }
  named(g.Property.prototype);
  named(g.PropertyGroup.prototype);
  // Effects, layer styles, shape items and text animators have an eye.
  getters(g.PropertyGroup.prototype, {
    active: function () { return this.enabled; },
    canSetEnabled: function () { return this._canSetEnabled === true; },
    elided: no,
    isEffect: function () { return !!this._parent && this._parent._m === "ADBE Effect Parade"; },
    isMask: function () { return this._m === "ADBE Mask Atom"; },
    // A list with something in it, or any changed property.
    isModified: function () {
      if (this.propertyType === g.PropertyType.INDEXED_GROUP) return this.numProperties > 0;
      return this._children().some(function (p) { return p.isModified; });
    }
  });
  getters(g.Layer.prototype, {
    canSetEnabled: yes, elided: no, isEffect: no, isMask: no, isModified: yes,
    parentProperty: function () { return null; },
    propertyType: function () { return g.PropertyType.NAMED_GROUP; }
  });
  g.Layer.prototype.moveTo = function () { notIndexed("moveTo"); };
})(globalThis);

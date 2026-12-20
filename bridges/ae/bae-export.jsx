// bae-export.jsx - export an After Effects project to the BAE interchange format.
//
// Format: docs/interop/bae-interchange.md (format_version 0.2.0).
// Runs in After Effects CC 2018 (15.0) and later. ExtendScript is ES3: no JSON object,
// no Array.prototype.indexOf/forEach/map, no String.prototype.trim, no Object.keys.
//
// Interactive use: File > Scripts > Run Script File... and pick this file.
// Headless use: define a global BAE_EXPORT_OPTIONS object before evaluating this file,
// e.g. from a wrapper script run with `AfterFX -r wrapper.jsx`:
//     var BAE_EXPORT_OPTIONS = {outputPath: "C:/out/project.bae-interchange.json"};
//     $.evalFile("C:/bae/bridges/ae/bae-export.jsx");
// Tests define BAE_EXPORT_NO_AUTORUN = true and call BAE_EXPORT.buildDocument directly.

(function (global) {
    var BAE = {};
    // 0.2.1: text horizontal / vertical scale in percent (were AE's fractions).
    BAE.VERSION = "0.2.1";
    BAE.FORMAT_VERSION = "0.2.0";
    var FLICKS_PER_SECOND = 705600000;
    var MAX_ATTR_NAME = 256;

    // ------------------------------------------------------------------ utilities

    function hasOwn(obj, key) {
        return Object.prototype.hasOwnProperty.call(obj, key);
    }

    function isArray(v) {
        return Object.prototype.toString.call(v) === "[object Array]";
    }

    function isFiniteNumber(v) {
        return typeof v === "number" && isFinite(v);
    }

    function pad(n, width) {
        var s = String(n);
        while (s.length < width) {
            s = "0" + s;
        }
        return s;
    }

    function isoDate(d) {
        return d.getUTCFullYear() + "-" + pad(d.getUTCMonth() + 1, 2) + "-" + pad(d.getUTCDate(), 2) +
            "T" + pad(d.getUTCHours(), 2) + ":" + pad(d.getUTCMinutes(), 2) + ":" + pad(d.getUTCSeconds(), 2) + "Z";
    }

    function hex(code, width) {
        return pad(code.toString(16).toUpperCase(), width);
    }

    /** Read obj[key], returning undefined instead of throwing (AE throws on many accessors). */
    function tryGet(obj, key) {
        try {
            return obj[key];
        } catch (e) {
            return undefined;
        }
    }

    /**
     * Spatial (motion-path) properties by value type. AE 26 reports isSpatial = true for Color
     * Control colours, yet rejects every spatial call on them: the value type is the reliable test.
     */
    BAE.isSpatialType = function (vt) {
        return vt === PropertyValueType.TwoD_SPATIAL || vt === PropertyValueType.ThreeD_SPATIAL;
    };

    /**
     * The rational rate AE counts frames with, from the float it reports. AE 26 reports rates in
     * steps of 1/16384 (29.97 comes back as 491029/16384 = 29.9700317) and counts NTSC frames at
     * the decimal rate (n / 29.97, not n * 1001/30000: docs 4.2). The smallest denominator within
     * 5e-5 gives exactly that: 30, 25, 2997/100 (29.97), 2997/125 (23.976), 2997/50 (59.94).
     */
    BAE.frameRate = function (fps) {
        if (typeof fps !== "number" || !(fps > 0) || !isFinite(fps)) {
            return undefined;
        }
        for (var den = 1; den <= 1001; den++) {
            var num = Math.round(fps * den);
            if (num > 0 && Math.abs(fps - num / den) < 5e-5) {
                return {num: num, den: den};
            }
        }
        return {num: Math.round(fps * 1000), den: 1000};
    };

    BAE.toFlicks = function (seconds) {
        return Math.round(seconds * FLICKS_PER_SECOND);
    };

    // ------------------------------------------------------------------ JSON (ES3)

    var JSON_ESCAPE = {"\"": "\\\"", "\\": "\\\\", "\n": "\\n", "\r": "\\r", "\t": "\\t", "\b": "\\b", "\f": "\\f"};

    function quote(s) {
        return "\"" + s.replace(/[\\"\u0000-\u001f\u2028\u2029]/g, function (c) {
            return JSON_ESCAPE[c] || "\\u" + hex(c.charCodeAt(0), 4);
        }) + "\"";
    }

    /**
     * One JSON value as a string. Every container joins its own parts and hands a single string
     * up: ExtendScript's Array.push slows down as an array grows (AE 26 took ~50 s to push a
     * 400 KB document into one array), so no array here is larger than one container.
     */
    function stringifyValue(v, indent, depth) {
        if (v === null || v === undefined) {
            return "null";
        }
        var t = typeof v;
        if (t === "number") {
            // Callers replace non-finite numbers before this point; this is the last guard.
            return isFinite(v) ? (v === 0 ? "0" : String(v)) : "null";
        }
        if (t === "boolean") {
            return v ? "true" : "false";
        }
        if (t === "string") {
            return quote(v);
        }
        var nl = "";
        var inner = "";
        var outer = "";
        if (indent) {
            nl = "\n";
            outer = new Array(depth + 1).join(indent);
            inner = outer + indent;
        }
        var parts = [];
        if (isArray(v)) {
            if (v.length === 0) {
                return "[]";
            }
            // Arrays of numbers stay on one line: vectors, colors, tangents.
            var flat = true;
            for (var i = 0; i < v.length; i++) {
                parts.push(stringifyValue(v[i], indent, depth + 1));
                if (typeof v[i] === "object" && v[i] !== null) {
                    flat = false;
                }
            }
            if (flat) {
                return "[" + parts.join(indent ? ", " : ",") + "]";
            }
            return "[" + nl + inner + parts.join("," + nl + inner) + nl + outer + "]";
        }
        var sep = indent ? ": " : ":";
        for (var k in v) {
            if (hasOwn(v, k) && v[k] !== undefined && typeof v[k] !== "function") {
                parts.push(quote(k) + sep + stringifyValue(v[k], indent, depth + 1));
            }
        }
        if (parts.length === 0) {
            return "{}";
        }
        return "{" + nl + inner + parts.join("," + nl + inner) + nl + outer + "}";
    }

    /** JSON.stringify replacement. `indent` is a string such as "  " or "" for compact output. */
    BAE.stringify = function (v, indent) {
        return stringifyValue(v, indent || "", 0);
    };

    /**
     * JSON.parse replacement (ES3, no eval: interchange files may come from other people).
     * Throws Error("JSON parse error at <offset>: ...").
     */
    BAE.parseJSON = function (text) {
        var s = String(text);
        var i = 0;
        var NUMBER = /^-?(0|[1-9][0-9]*)(\.[0-9]+)?([eE][+-]?[0-9]+)?$/;
        var ESC = {"\"": "\"", "\\": "\\", "/": "/", b: "\b", f: "\f", n: "\n", r: "\r", t: "\t"};

        function fail(msg) {
            throw new Error("JSON parse error at " + i + ": " + msg);
        }

        function ws() {
            var c = s.charAt(i);
            while (c === " " || c === "\t" || c === "\n" || c === "\r") {
                i++;
                c = s.charAt(i);
            }
        }

        function expect(c) {
            ws();
            if (s.charAt(i) !== c) {
                fail("expected '" + c + "'");
            }
            i++;
        }

        function str() {
            if (s.charAt(i) !== "\"") {
                fail("expected string");
            }
            i++;
            var out = [];
            var start = i;
            while (i < s.length) {
                var c = s.charAt(i);
                if (c === "\"") {
                    out.push(s.substring(start, i));
                    i++;
                    return out.join("");
                }
                if (c === "\\") {
                    out.push(s.substring(start, i));
                    var e = s.charAt(i + 1);
                    if (e === "u") {
                        var h = s.substr(i + 2, 4);
                        if (!/^[0-9A-Fa-f]{4}$/.test(h)) {
                            fail("bad \\u escape");
                        }
                        out.push(String.fromCharCode(parseInt(h, 16)));
                        i += 6;
                    } else if (hasOwn(ESC, e)) {
                        out.push(ESC[e]);
                        i += 2;
                    } else {
                        fail("bad escape");
                    }
                    start = i;
                } else if (s.charCodeAt(i) < 32) {
                    fail("control character in string");
                } else {
                    i++;
                }
            }
            fail("unterminated string");
        }

        function num() {
            var start = i;
            while (i < s.length && "+-0123456789.eE".indexOf(s.charAt(i)) >= 0) {
                i++;
            }
            var t = s.substring(start, i);
            if (!NUMBER.test(t)) {
                i = start;
                fail("bad number");
            }
            return parseFloat(t);
        }

        function word(w, v) {
            if (s.substr(i, w.length) !== w) {
                fail("unexpected token");
            }
            i += w.length;
            return v;
        }

        function value() {
            ws();
            var c = s.charAt(i);
            if (c === "{") {
                i++;
                var obj = {};
                ws();
                if (s.charAt(i) === "}") {
                    i++;
                    return obj;
                }
                for (;;) {
                    ws();
                    var k = str();
                    expect(":");
                    obj[k] = value();
                    ws();
                    c = s.charAt(i++);
                    if (c === "}") {
                        return obj;
                    }
                    if (c !== ",") {
                        i--;
                        fail("expected ',' or '}'");
                    }
                }
            }
            if (c === "[") {
                i++;
                var arr = [];
                ws();
                if (s.charAt(i) === "]") {
                    i++;
                    return arr;
                }
                for (;;) {
                    arr.push(value());
                    ws();
                    c = s.charAt(i++);
                    if (c === "]") {
                        return arr;
                    }
                    if (c !== ",") {
                        i--;
                        fail("expected ',' or ']'");
                    }
                }
            }
            if (c === "\"") {
                return str();
            }
            if (c === "t") {
                return word("true", true);
            }
            if (c === "f") {
                return word("false", false);
            }
            if (c === "n") {
                return word("null", null);
            }
            return num();
        }

        var result = value();
        ws();
        if (i < s.length) {
            fail("trailing characters");
        }
        return result;
    };

    // ------------------------------------------------------------------ names

    function isAsciiAlnum(code) {
        return (code >= 48 && code <= 57) || (code >= 65 && code <= 90) || (code >= 97 && code <= 122);
    }

    /** Non-ASCII characters that Rust's char::is_alphanumeric accepts (a conservative subset). */
    function isKeptNonAscii(code) {
        return (code >= 0xC0 && code <= 0x24F && code !== 0xD7 && code !== 0xF7) ||
            (code >= 0x391 && code <= 0x3A9) || (code >= 0x3B1 && code <= 0x3C9) ||
            (code >= 0x401 && code <= 0x451 && code !== 0x40D && code !== 0x450) ||
            (code >= 0x3041 && code <= 0x3096) || (code >= 0x30A1 && code <= 0x30FA) || code === 0x30FC ||
            (code >= 0x3400 && code <= 0x4DBF) || (code >= 0x4E00 && code <= 0x9FFF) ||
            (code >= 0xAC00 && code <= 0xD7A3) ||
            (code >= 0xFF10 && code <= 0xFF19) || (code >= 0xFF21 && code <= 0xFF3A) || (code >= 0xFF41 && code <= 0xFF5A);
    }

    /** Turn a display name into a bae-model prim name (docs 4.5). */
    BAE.sanitizeName = function (name, fallback) {
        var s = String(name === undefined || name === null ? "" : name);
        var out = [];
        for (var i = 0; i < s.length; i++) {
            var code = s.charCodeAt(i);
            if (isAsciiAlnum(code) || code === 95 || code === 45 || isKeptNonAscii(code)) {
                out.push(s.charAt(i));
            } else {
                out.push("_");
            }
        }
        var r = out.join("").replace(/_+/g, "_").replace(/^_+/, "").replace(/_+$/, "");
        if (r === "") {
            return fallback;
        }
        if (r.charAt(0) === "-") {
            return fallback + "_" + r;
        }
        return r;
    };

    /** Hands out unique sibling names. */
    function NameRegistry() {
        this.used = {};
    }

    NameRegistry.prototype.take = function (display, fallback) {
        var base = BAE.sanitizeName(display, fallback);
        var name = base;
        var n = 2;
        while (hasOwn(this.used, "$" + name)) {
            name = base + "_" + n;
            n++;
        }
        this.used["$" + name] = true;
        return name;
    };

    /** Encode one matchName as an attribute-name segment (docs 4.8). */
    BAE.encodeSegment = function (s) {
        var out = [];
        for (var i = 0; i < s.length; i++) {
            var code = s.charCodeAt(i);
            if (isAsciiAlnum(code)) {
                out.push(s.charAt(i));
            } else if (code === 32) {
                out.push("_");
            } else if (code === 45) {
                out.push("--");
            } else if (code < 128) {
                out.push("-" + hex(code, 2));
            } else {
                out.push("-u" + hex(code, 4));
            }
        }
        return out.join("");
    };

    /** Inverse of encodeSegment. Returns {name, occurrence}; occurrence is 1 unless "-n<k>" ends the segment. */
    BAE.decodeSegment = function (s) {
        var out = [];
        var occurrence = 1;
        var i = 0;
        while (i < s.length) {
            var c = s.charAt(i);
            if (c === "_") {
                out.push(" ");
                i++;
            } else if (c !== "-") {
                out.push(c);
                i++;
            } else {
                var next = s.charAt(i + 1);
                if (next === "-") {
                    out.push("-");
                    i += 2;
                } else if (next === "u") {
                    out.push(String.fromCharCode(parseInt(s.substr(i + 2, 4), 16)));
                    i += 6;
                } else if (next === "n") {
                    occurrence = parseInt(s.substr(i + 2), 10);
                    i = s.length;
                } else {
                    out.push(String.fromCharCode(parseInt(s.substr(i + 1, 2), 16)));
                    i += 3;
                }
            }
        }
        return {name: out.join(""), occurrence: occurrence};
    };

    /** segments: array of {matchName, occurrence}. */
    function attrKey(segments) {
        var parts = [];
        for (var i = 0; i < segments.length; i++) {
            var enc = BAE.encodeSegment(segments[i].matchName);
            if (segments[i].occurrence > 1) {
                enc += "-n" + segments[i].occurrence;
            }
            parts.push(enc);
        }
        return "ae:" + parts.join(":");
    }

    function segmentPathText(segments) {
        var parts = [];
        for (var i = 0; i < segments.length; i++) {
            parts.push(segments[i].matchName);
        }
        return parts.join(" / ");
    }

    // ------------------------------------------------------------------ enums

    /** Enum token tables, built lazily from the AE enum objects by constant name. */
    var ENUM_NAMES = {
        BlendingMode: ["ADD", "ALPHA_ADD", "CLASSIC_COLOR_BURN", "CLASSIC_COLOR_DODGE", "CLASSIC_DIFFERENCE", "COLOR",
            "COLOR_BURN", "COLOR_DODGE", "DANCING_DISSOLVE", "DARKEN", "DARKER_COLOR", "DIFFERENCE", "DISSOLVE", "DIVIDE",
            "EXCLUSION", "HARD_LIGHT", "HARD_MIX", "HUE", "LIGHTEN", "LIGHTER_COLOR", "LINEAR_BURN", "LINEAR_DODGE",
            "LINEAR_LIGHT", "LUMINESCENT_PREMUL", "LUMINOSITY", "MULTIPLY", "NORMAL", "OVERLAY", "PIN_LIGHT", "SATURATION",
            "SCREEN", "SILHOUETE_ALPHA=silhouette_alpha", "SILHOUETTE_ALPHA", "SILHOUETTE_LUMA", "SOFT_LIGHT",
            "STENCIL_ALPHA", "STENCIL_LUMA", "SUBTRACT", "VIVID_LIGHT"],
        // Tokens after "=" follow bae-model's schema where it has the setting (docs 6).
        TrackMatteType: ["NO_TRACK_MATTE=none", "ALPHA", "ALPHA_INVERTED", "LUMA", "LUMA_INVERTED"],
        AutoOrientType: ["NO_AUTO_ORIENT=off", "ALONG_PATH", "CAMERA_OR_POINT_OF_INTEREST=towards_point_of_interest",
            "CHARACTERS_TOWARD_CAMERA"],
        FrameBlendingType: ["NO_FRAME_BLEND", "FRAME_MIX", "PIXEL_MOTION"],
        LayerQuality: ["BEST", "DRAFT", "WIREFRAME"],
        LayerSamplingQuality: ["BICUBIC", "BILINEAR"],
        LightType: ["PARALLEL", "SPOT", "POINT", "AMBIENT"],
        MaskMode: ["NONE", "ADD", "SUBTRACT", "INTERSECT", "LIGHTEN", "DARKEN", "DIFFERENCE"],
        MaskMotionBlur: ["SAME_AS_LAYER", "ON", "OFF"],
        MaskFeatherFalloff: ["FFO_LINEAR=linear", "FFO_SMOOTH=smooth"],
        AlphaMode: ["IGNORE", "STRAIGHT", "PREMULTIPLIED"],
        FieldSeparationType: ["OFF", "UPPER_FIELD_FIRST", "LOWER_FIELD_FIRST"],
        PulldownPhase: ["OFF", "SSWWW", "SWWWS", "SWWWW_24P_ADVANCE", "WSSWW", "WSWWW_24P_ADVANCE", "WWSSW",
            "WWSWW_24P_ADVANCE", "WWWSS", "WWWSW_24P_ADVANCE", "WWWWS_24P_ADVANCE"],
        ParagraphJustification: ["LEFT_JUSTIFY=left", "RIGHT_JUSTIFY=right", "CENTER_JUSTIFY=center",
            "FULL_JUSTIFY_LASTLINE_LEFT=justify_last_left", "FULL_JUSTIFY_LASTLINE_RIGHT=justify_last_right",
            "FULL_JUSTIFY_LASTLINE_CENTER=justify_last_center", "FULL_JUSTIFY_LASTLINE_FULL=justify_all",
            "MULTIPLE_JUSTIFICATIONS=multiple"],
        KeyframeInterpolationType: ["LINEAR", "BEZIER", "HOLD"],
        TimeDisplayType: ["TIMECODE", "FRAMES"],
        FramesCountType: ["FC_START_0=start_0", "FC_START_1=start_1", "FC_TIMECODE_CONVERSION=timecode_conversion"],
        FeetFramesFilmType: ["MM16=mm16", "MM35=mm35"],
        FootageTimecodeDisplayStartType: ["FTCS_START_0=start_0", "FTCS_USE_SOURCE_MEDIA=use_source_media"],
        GpuAccelType: ["CUDA", "METAL", "OPENCL", "SOFTWARE", "VULKAN", "DIRECTX"]
    };
    var enumCache = {};

    function enumTable(enumName) {
        if (hasOwn(enumCache, enumName)) {
            return enumCache[enumName];
        }
        var table = {};
        var obj = global[enumName];
        var names = ENUM_NAMES[enumName] || [];
        if (obj) {
            for (var i = 0; i < names.length; i++) {
                var parts = names[i].split("=");
                var constant = parts[0];
                var token = parts.length > 1 ? parts[1] : constant.toLowerCase();
                var v = tryGet(obj, constant);
                if (v !== undefined && !hasOwn(table, "$" + v)) {
                    table["$" + v] = token;
                }
            }
        }
        enumCache[enumName] = table;
        return table;
    }

    /**
     * Inverse of the token tables: the AE enum value for `token` (bae-import.jsx), or undefined
     * when this AE has no such constant.
     */
    BAE.enumConstant = function (enumName, token) {
        var obj = global[enumName];
        var names = ENUM_NAMES[enumName] || [];
        if (!obj) {
            return undefined;
        }
        for (var i = 0; i < names.length; i++) {
            var parts = names[i].split("=");
            var t = parts.length > 1 ? parts[1] : parts[0].toLowerCase();
            if (t === token) {
                var v = tryGet(obj, parts[0]);
                if (v !== undefined) {
                    return v;
                }
            }
        }
        return undefined;
    };

    /** Comp renderer token -> AE renderer matchName (bae-import.jsx); unknown tokens pass through. */
    BAE.rendererMatchName = function (token) {
        for (var k in RENDERERS) {
            if (hasOwn(RENDERERS, k) && RENDERERS[k] === token) {
                return k;
            }
        }
        return token;
    };

    // ------------------------------------------------------------------ export context

    function Exporter(options) {
        this.options = options || {};
        this.warnings = [];
        this.unsupported = [];
        this.stats = {folders: 0, assets: 0, comps: 0, layers: 0, properties: 0, keyframes: 0, expressions: 0,
            effects: 0, masks: 0, markers: 0};
        this.itemPaths = {};     // "$<item id>" -> prim path
        this.manifest = [];
        this.unknownTypes = {};  // "$<PropertyValueType>" -> true once warned
    }

    Exporter.prototype.warn = function (code, path, attr, message) {
        var w = {code: code, path: path, message: message};
        if (attr) {
            w.attr = attr;
        }
        this.warnings.push(w);
    };

    Exporter.prototype.unsupportedItem = function (code, path, attr, matchName, message) {
        var u = {code: code, path: path, message: message};
        if (attr) {
            u.attr = attr;
        }
        if (matchName) {
            u.match_name = matchName;
        }
        this.unsupported.push(u);
    };

    Exporter.prototype.enumToken = function (enumName, value, path, attr) {
        if (value === undefined || value === null) {
            return undefined;
        }
        var table = enumTable(enumName);
        if (hasOwn(table, "$" + value)) {
            return table["$" + value];
        }
        this.warn("unknown_enum", path, attr, enumName + " value " + value + " has no known name");
        return "unknown_" + value;
    };

    Exporter.prototype.num = function (v, path, attr) {
        if (isFiniteNumber(v)) {
            return v;
        }
        this.warn("non_finite", path, attr, "non-finite number " + v + " written as 0");
        return 0;
    };

    // Value constructors (bae-model Value JSON).
    function vFloat(v) {
        return {type: "float", value: v};
    }

    function vInt(v) {
        return {type: "int", value: Math.round(v)};
    }

    function vBool(v) {
        return {type: "bool", value: !!v};
    }

    function vString(v) {
        return {type: "string", value: String(v)};
    }

    function vEnum(v) {
        return {type: "enum", value: v};
    }

    function vRef(path) {
        return {type: "prim_ref", value: path};
    }

    /** Attribute setters on a prim: each takes the raw AE value and skips undefined. */
    Exporter.prototype.setAttr = function (prim, name, value) {
        if (value === undefined) {
            return;
        }
        if (!prim.attrs) {
            prim.attrs = {};
        }
        prim.attrs[name] = {value: value};
    };

    Exporter.prototype.setNum = function (prim, name, raw, path) {
        if (raw === undefined || raw === null) {
            return;
        }
        this.setAttr(prim, name, vFloat(this.num(raw, path, name)));
    };

    Exporter.prototype.setInt = function (prim, name, raw, path) {
        if (raw === undefined || raw === null) {
            return;
        }
        this.setAttr(prim, name, vInt(this.num(raw, path, name)));
    };

    /** bae-model `time` value (flicks). */
    Exporter.prototype.setTime = function (prim, name, seconds, path) {
        if (seconds === undefined || seconds === null) {
            return;
        }
        this.setAttr(prim, name, {type: "time", value: BAE.toFlicks(this.num(seconds, path, name))});
    };

    /** bae-model `frame_rate` value; nothing for 0 (stills) or an unreadable rate. */
    Exporter.prototype.setFrameRate = function (prim, name, fps) {
        var r = BAE.frameRate(fps);
        if (r) {
            this.setAttr(prim, name, {type: "frame_rate", value: r});
        }
    };

    Exporter.prototype.setBool = function (prim, name, raw) {
        if (raw === undefined || raw === null) {
            return;
        }
        this.setAttr(prim, name, vBool(raw));
    };

    Exporter.prototype.setString = function (prim, name, raw) {
        if (raw === undefined || raw === null) {
            return;
        }
        this.setAttr(prim, name, vString(raw));
    };

    Exporter.prototype.setEnum = function (prim, name, enumName, raw, path) {
        var token = this.enumToken(enumName, raw, path, name);
        if (token !== undefined) {
            this.setAttr(prim, name, vEnum(token));
        }
    };

    Exporter.prototype.color = function (raw, path, attr) {
        var c = [];
        for (var i = 0; i < 4; i++) {
            c.push(i < raw.length ? this.num(raw[i], path, attr) : 1);
        }
        return {type: "color", value: c};
    };

    function newPrim(name, primType) {
        var p = {name: name, specifier: "def"};
        if (primType) {
            p.prim_type = primType;
        }
        return p;
    }

    function addChild(parent, child) {
        if (!parent.children) {
            parent.children = [];
        }
        parent.children.push(child);
        return child;
    }

    /** A prim plus what the property walker needs to know about it. */
    function PrimCtx(prim, path, layerCtx) {
        this.prim = prim;
        this.path = path;
        this.layer = layerCtx;      // LayerCtx or null
        this.containers = {};       // indexed-group matchName -> container prim
        this.containerNames = new NameRegistry();
    }

    PrimCtx.prototype.container = function (matchName) {
        if (hasOwn(this.containers, "$" + matchName)) {
            return this.containers["$" + matchName];
        }
        var alias = CONTAINER_ALIAS[matchName] || matchName;
        var name = this.containerNames.take(alias, "group");
        var c = addChild(this.prim, newPrim(name, null));
        c.__path = this.path + "/" + name;
        c.__names = new NameRegistry();
        this.containers["$" + matchName] = c;
        return c;
    };

    // ------------------------------------------------------------------ property tree

    var CONTAINER_ALIAS = {
        "ADBE Mask Parade": "masks",
        "ADBE Effect Parade": "effects",
        "ADBE Root Vectors Group": "contents",
        "ADBE Vectors Group": "contents",
        "ADBE Text Animators": "animators",
        "ADBE Text Selectors": "selectors"
    };

    var PRIM_TYPE_BY_MATCH_NAME = {
        "ADBE Mask Atom": "Mask",
        "ADBE Vector Group": "ShapeGroup",
        "ADBE Vector Shape - Group": "Path",
        "ADBE Vector Shape - Rect": "Rect",
        "ADBE Vector Shape - Ellipse": "Ellipse",
        "ADBE Vector Shape - Star": "Star",
        "ADBE Vector Graphic - Fill": "Fill",
        "ADBE Vector Graphic - Stroke": "Stroke",
        "ADBE Vector Graphic - G-Fill": "GradientFill",
        "ADBE Vector Graphic - G-Stroke": "GradientStroke",
        "ADBE Text Animator": "TextAnimator",
        "ADBE Text Selector": "TextSelector",
        "ADBE Text Wiggly Selector": "TextSelector",
        "ADBE Text Expressible Selector": "TextSelector"
    };

    var SHAPE_OPERATOR_PREFIX = "ADBE Vector Filter - ";
    var SHAPE_OPERATORS = {
        "Merge": "merge",
        "Offset": "offset",
        "PB": "pucker_bloat",
        "Repeater": "repeater",
        "RC": "round_corners",
        "Trim": "trim",
        "Twist": "twist",
        "Roughen": "roughen",
        "Wiggler": "wiggle_paths",
        "Zigzag": "zig_zag",
        "Wiggle Transform": "wiggle_transform"
    };

    /** Properties handled elsewhere or never readable. */
    var SKIP_MATCH_NAMES = {
        "ADBE Marker": true
    };

    function childPrimType(parentMatchName, matchName) {
        if (parentMatchName === "ADBE Effect Parade") {
            return "Effect";
        }
        if (hasOwn(PRIM_TYPE_BY_MATCH_NAME, matchName)) {
            return PRIM_TYPE_BY_MATCH_NAME[matchName];
        }
        if (matchName.indexOf(SHAPE_OPERATOR_PREFIX) === 0) {
            return "ShapeOperator";
        }
        return "ae:Group";
    }

    /** Walk the children of an AE property group into `ctx`; `segments` is the path from ctx.prim. */
    Exporter.prototype.walkGroup = function (group, ctx, segments) {
        var seen = {};
        var n = group.numProperties;
        for (var i = 1; i <= n; i++) {
            var p;
            try {
                p = group.property(i);
            } catch (e) {
                this.warn("read_error", ctx.path, null, "property " + i + " of " + group.matchName + ": " + e);
                continue;
            }
            if (!p || hasOwn(SKIP_MATCH_NAMES, p.matchName) || this.skipForLayer(p, ctx)) {
                continue;
            }
            var key = "$" + p.matchName;
            seen[key] = (seen[key] || 0) + 1;
            var seg = segments.concat([{matchName: p.matchName, occurrence: seen[key]}]);
            if (p.propertyType === PropertyType.PROPERTY) {
                this.exportProperty(p, ctx, seg, segments.length === 0 ? effectParamKey(ctx, p.matchName) : undefined);
            } else if (p.propertyType === PropertyType.INDEXED_GROUP) {
                this.walkIndexedGroup(p, ctx, seg);
            } else {
                if (p.matchName === "ADBE Layer Styles" && !this.layerStyles(p, ctx, seg)) {
                    continue;
                }
                // A layer style not added (its properties are AE's defaults).
                if (group.matchName === "ADBE Layer Styles" && p.matchName.indexOf("/enabled") > 0 &&
                    !tryGet(p, "canSetEnabled")) {
                    continue;
                }
                this.walkGroup(p, ctx, seg);
            }
        }
    };

    /**
     * A layer's Layer Styles: whether the group is on, and each style added whether it is on, as the
     * values of the groups themselves (AE keeps no property for them, and a style at its defaults has
     * nothing else to show it is there). False when the layer has no styles.
     */
    Exporter.prototype.layerStyles = function (group, ctx, segments) {
        if (!tryGet(group, "canSetEnabled")) {
            return false;
        }
        this.setBool(ctx.prim, attrKey(segments), tryGet(group, "enabled"));
        for (var i = 1; i <= group.numProperties; i++) {
            var style = group.property(i);
            if (style.matchName.indexOf("/enabled") > 0 && tryGet(style, "canSetEnabled")) {
                var seg = segments.concat([{matchName: style.matchName, occurrence: 1}]);
                this.setBool(ctx.prim, attrKey(seg), tryGet(style, "enabled"));
            }
        }
        return true;
    };

    /** Layer-level groups that cannot be read in the layer's current state. */
    Exporter.prototype.skipForLayer = function (p, ctx) {
        if (!ctx.layer || ctx.prim !== ctx.layer.prim) {
            return false;
        }
        var layer = ctx.layer.layer;
        if (p.matchName === "ADBE Time Remapping") {
            return !tryGet(layer, "timeRemapEnabled");
        }
        if (p.matchName === "ADBE Audio Group") {
            return !tryGet(layer, "hasAudio");
        }
        return false;
    };

    Exporter.prototype.walkIndexedGroup = function (group, ctx, segments) {
        var n = group.numProperties;
        var seen = {};
        for (var i = 1; i <= n; i++) {
            var p;
            try {
                p = group.property(i);
            } catch (e) {
                this.warn("read_error", ctx.path, null, "property " + i + " of " + group.matchName + ": " + e);
                continue;
            }
            if (!p) {
                continue;
            }
            if (p.propertyType === PropertyType.PROPERTY) {
                var key = "$" + p.matchName;
                seen[key] = (seen[key] || 0) + 1;
                this.exportProperty(p, ctx, segments.concat([{matchName: p.matchName, occurrence: seen[key]}]));
                continue;
            }
            var container = ctx.container(group.matchName);
            var primType = childPrimType(group.matchName, p.matchName);
            var displayName = tryGet(p, "name");
            var name;
            if (group.matchName === "ADBE Mask Parade" && ctx.layer) {
                name = ctx.layer.maskNames[i - 1];
                container.__names.take(name, "mask");
            } else {
                name = container.__names.take(displayName, fallbackName(primType));
            }
            var child = addChild(container, newPrim(name, primType));
            var childPath = container.__path + "/" + name;
            this.setString(child, "match_name", p.matchName);
            this.setString(child, "name", displayName);
            if (tryGet(p, "canSetEnabled") !== false) {
                this.setBool(child, "enabled", tryGet(p, "enabled"));
            }
            if (primType === "Mask") {
                this.maskAttrs(p, child, childPath);
                this.stats.masks++;
            } else if (primType === "Effect") {
                this.stats.effects++;
            } else if (primType === "ShapeOperator") {
                var op = p.matchName.substr(SHAPE_OPERATOR_PREFIX.length);
                this.setAttr(child, "operator", vEnum(hasOwn(SHAPE_OPERATORS, op) ? SHAPE_OPERATORS[op] : p.matchName));
            }
            var childCtx = new PrimCtx(child, childPath, ctx.layer);
            if (primType === "Effect") {
                childCtx.effectMatchName = p.matchName;
            }
            this.walkGroup(p, childCtx, []);
        }
    };

    /**
     * bae-model names effect parameters param:NNNN, NNNN being the number at the end of the AE
     * parameter matchName ("ADBE Gaussian Blur 2-0001" -> param:0001). Other properties of the
     * effect group (and anything that does not follow the pattern) keep their ae: name.
     */
    function effectParamKey(ctx, matchName) {
        var fx = ctx.effectMatchName;
        if (!fx || matchName.substr(0, fx.length + 1) !== fx + "-") {
            return undefined;
        }
        var id = matchName.substr(fx.length + 1);
        return /^[0-9]+$/.test(id) ? "param:" + id : undefined;
    }

    function fallbackName(primType) {
        var map = {Mask: "mask", Effect: "effect", ShapeGroup: "group", Path: "path", Rect: "rect", Ellipse: "ellipse",
            Star: "star", Fill: "fill", Stroke: "stroke", GradientFill: "gradient_fill", GradientStroke: "gradient_stroke",
            ShapeOperator: "operator", TextAnimator: "animator", TextSelector: "selector"};
        return hasOwn(map, primType) ? map[primType] : "item";
    }

    Exporter.prototype.maskAttrs = function (mask, prim, path) {
        this.setEnum(prim, "mode", "MaskMode", tryGet(mask, "maskMode"), path);
        this.setBool(prim, "inverted", tryGet(mask, "inverted"));
        this.setBool(prim, "ae:rotoBezier", tryGet(mask, "rotoBezier"));
        this.setEnum(prim, "ae:maskMotionBlur", "MaskMotionBlur", tryGet(mask, "maskMotionBlur"), path);
        this.setBool(prim, "locked", tryGet(mask, "locked"));
        var c = tryGet(mask, "color");
        if (c) {
            this.setAttr(prim, "color", this.color(c, path, "color"));
        }
        this.setEnum(prim, "ae:maskFeatherFalloff", "MaskFeatherFalloff", tryGet(mask, "maskFeatherFalloff"), path);
    };

    Exporter.prototype.exportProperty = function (p, ctx, segments, keyOverride) {
        var vt = p.propertyValueType;
        if (vt === PropertyValueType.NO_VALUE && p.matchName !== "ADBE Vector Grad Colors") {
            return;
        }
        var key = keyOverride || attrKey(segments);
        if (key.length > MAX_ATTR_NAME) {
            this.unsupportedItem("attr_name_too_long", ctx.path, null, p.matchName,
                "encoded attribute name longer than " + MAX_ATTR_NAME + ": " + segmentPathText(segments));
            return;
        }
        if (p.matchName === "ADBE Vector Grad Colors") {
            this.unsupportedItem("gradient_colors", ctx.path, key, p.matchName,
                "gradient color stops are not readable from ExtendScript");
            return;
        }
        if (vt === PropertyValueType.CUSTOM_VALUE) {
            this.unsupportedItem("custom_value", ctx.path, key, p.matchName,
                "CUSTOM_VALUE property is not readable from ExtendScript: " + segmentPathText(segments));
            return;
        }
        if (vt === PropertyValueType.MARKER) {
            return;
        }
        var opts = this.options;
        var numKeys = 0;
        var expr = "";
        try {
            numKeys = p.numKeys;
            expr = p.canSetExpression ? p.expression : "";
            if (opts.onlyModified && numKeys === 0 && !expr && tryGet(p, "isModified") === false) {
                return;
            }
        } catch (e0) {
            this.warn("read_error", ctx.path, key, String(e0));
            return;
        }
        var spec = {};
        var info = {vt: vt, path: ctx.path, key: key, ctx: ctx, spatial: BAE.isSpatialType(vt)};
        try {
            if (numKeys > 0) {
                spec.keyframes = this.keyframes(p, info);
            } else {
                var v = this.convertValue(p.valueAtTime(0, true), info);
                if (v !== undefined) {
                    spec.value = v;
                }
            }
        } catch (e1) {
            this.warn("read_error", ctx.path, key, String(e1));
            return;
        }
        if (expr) {
            spec.expression = {source: expr, enabled: !!tryGet(p, "expressionEnabled")};
            this.stats.expressions++;
            var err = tryGet(p, "expressionError");
            if (err) {
                this.warn("expression_error", ctx.path, key, String(err));
            }
        }
        if (spec.value === undefined && spec.keyframes === undefined && spec.expression === undefined) {
            return;
        }
        if (!ctx.prim.attrs) {
            ctx.prim.attrs = {};
        }
        ctx.prim.attrs[key] = spec;
        this.stats.properties++;
    };

    Exporter.prototype.keyframes = function (p, info) {
        var out = {};
        var n = p.numKeys;
        for (var i = 1; i <= n; i++) {
            var value = this.convertValue(p.keyValue(i), info);
            if (value === undefined) {
                continue;
            }
            var kf = {value: value};
            var tin = tryCall(p, "keyInInterpolationType", i);
            var tout = tryCall(p, "keyOutInterpolationType", i);
            if (tin !== undefined) {
                kf.interp_in = this.enumToken("KeyframeInterpolationType", tin, info.path, info.key);
            }
            if (tout !== undefined) {
                kf.interp_out = this.enumToken("KeyframeInterpolationType", tout, info.path, info.key);
            }
            var ein = this.eases(tryCall(p, "keyInTemporalEase", i), info);
            var eout = this.eases(tryCall(p, "keyOutTemporalEase", i), info);
            if (ein) {
                kf.ease_in = ein;
            }
            if (eout) {
                kf.ease_out = eout;
            }
            var flags = {};
            if (tryCall(p, "keyTemporalContinuous", i)) {
                flags.temporal_continuous = true;
            }
            if (tryCall(p, "keyTemporalAutoBezier", i)) {
                flags.temporal_auto_bezier = true;
            }
            if (info.spatial) {
                var sin = tryCall(p, "keyInSpatialTangent", i);
                var sout = tryCall(p, "keyOutSpatialTangent", i);
                if (sin) {
                    kf.spatial_in = this.vec3(sin, info);
                }
                if (sout) {
                    kf.spatial_out = this.vec3(sout, info);
                }
                if (tryCall(p, "keySpatialContinuous", i)) {
                    flags.spatial_continuous = true;
                }
                if (tryCall(p, "keySpatialAutoBezier", i)) {
                    flags.spatial_auto_bezier = true;
                }
                if (tryCall(p, "keyRoving", i)) {
                    flags.roving = true;
                }
            }
            for (var f in flags) {
                if (hasOwn(flags, f)) {
                    kf.flags = flags;
                    break;
                }
            }
            var label = tryCall(p, "keyLabel", i);
            if (label) {
                kf.label = label;
            }
            out[String(BAE.toFlicks(p.keyTime(i)))] = kf;
            this.stats.keyframes++;
        }
        return out;
    };

    function tryCall(obj, method, arg) {
        try {
            return obj[method](arg);
        } catch (e) {
            return undefined;
        }
    }

    Exporter.prototype.eases = function (list, info) {
        if (!list || !list.length) {
            return undefined;
        }
        var out = [];
        for (var i = 0; i < list.length; i++) {
            out.push({speed: this.num(list[i].speed, info.path, info.key),
                influence: this.num(list[i].influence, info.path, info.key)});
        }
        return out;
    };

    Exporter.prototype.vec3 = function (a, info) {
        return [this.num(a[0], info.path, info.key), this.num(a.length > 1 ? a[1] : 0, info.path, info.key),
            this.num(a.length > 2 ? a[2] : 0, info.path, info.key)];
    };

    /** Convert a raw AE property value to a bae-model Value (docs 4.1). Undefined = not representable. */
    Exporter.prototype.convertValue = function (raw, info) {
        var PVT = PropertyValueType;
        var vt = info.vt;
        var path = info.path;
        var key = info.key;
        if (vt === PVT.OneD) {
            return vFloat(this.num(raw, path, key));
        }
        if (vt === PVT.TwoD || vt === PVT.TwoD_SPATIAL) {
            return {type: "vec2", value: [this.num(raw[0], path, key), this.num(raw[1], path, key)]};
        }
        if (vt === PVT.ThreeD || vt === PVT.ThreeD_SPATIAL) {
            return {type: "vec3", value: this.vec3(raw, info)};
        }
        if (vt === PVT.COLOR) {
            return this.color(raw, path, key);
        }
        if (vt === PVT.SHAPE) {
            return this.bezier(raw, info);
        }
        if (vt === PVT.TEXT_DOCUMENT) {
            return this.textDocument(raw, info);
        }
        if (vt === PVT.LAYER_INDEX) {
            var layerIndex = Math.round(raw);
            if (layerIndex <= 0) {
                return undefined;
            }
            var lp = info.ctx.layer && info.ctx.layer.comp.layerPaths[layerIndex];
            if (!lp) {
                this.warn("read_error", path, key, "layer index " + layerIndex + " not found");
                return undefined;
            }
            return vRef(lp);
        }
        if (vt === PVT.MASK_INDEX) {
            var maskIndex = Math.round(raw);
            if (maskIndex <= 0) {
                return undefined;
            }
            var mp = info.ctx.layer && info.ctx.layer.maskPaths[maskIndex - 1];
            if (!mp) {
                this.warn("read_error", path, key, "mask index " + maskIndex + " not found");
                return undefined;
            }
            return vRef(mp);
        }
        return this.unknownTypeValue(raw, info);
    };

    /**
     * A PropertyValueType the scripting guide does not list (AE 26 reports 161 for the text
     * animator's variable-font axes): export by the shape of the value, warn once per type.
     */
    Exporter.prototype.unknownTypeValue = function (raw, info) {
        if (!hasOwn(this.unknownTypes, "$" + info.vt)) {
            this.unknownTypes["$" + info.vt] = true;
            this.warn("unknown_value_type", info.path, info.key, "PropertyValueType " + info.vt +
                " is not in the scripting guide; values of this type are exported by their shape");
        }
        if (typeof raw === "number") {
            return vFloat(this.num(raw, info.path, info.key));
        }
        if (isArray(raw)) {
            var nums = [];
            for (var i = 0; i < raw.length; i++) {
                if (typeof raw[i] !== "number") {
                    return undefined;
                }
                nums.push(this.num(raw[i], info.path, info.key));
            }
            if (nums.length === 2) {
                return {type: "vec2", value: nums};
            }
            if (nums.length === 3) {
                return {type: "vec3", value: nums};
            }
            return {type: "float_list", value: nums};
        }
        if (typeof raw === "boolean") {
            return vBool(raw);
        }
        if (typeof raw === "string") {
            return vString(raw);
        }
        return undefined;
    };

    Exporter.prototype.points = function (list, info) {
        var out = [];
        for (var i = 0; i < list.length; i++) {
            out.push([this.num(list[i][0], info.path, info.key), this.num(list[i][1], info.path, info.key)]);
        }
        return out;
    };

    Exporter.prototype.bezier = function (shape, info) {
        var v = {
            vertices: this.points(shape.vertices, info),
            in_tangents: this.points(shape.inTangents, info),
            out_tangents: this.points(shape.outTangents, info),
            closed: !!shape.closed
        };
        var feather = this.featherPoints(shape, info);
        if (feather.length) {
            v.feather = feather;
        }
        return {type: "bezier", value: v};
    };

    /** AE mask feather points (parallel arrays on Shape) -> bae-model FeatherPoint list. */
    Exporter.prototype.featherPoints = function (shape, info) {
        var segs = tryGet(shape, "featherSegLocs");
        var out = [];
        if (!segs || !segs.length) {
            return out;
        }
        var rel = tryGet(shape, "featherRelSegLocs") || [];
        var radii = tryGet(shape, "featherRadii") || [];
        var interps = tryGet(shape, "featherInterps") || [];
        var tensions = tryGet(shape, "featherTensions") || [];
        var types = tryGet(shape, "featherTypes") || [];
        var angles = tryGet(shape, "featherRelCornerAngles") || [];
        for (var i = 0; i < segs.length; i++) {
            out.push({
                segment: Math.round(segs[i]),
                t: this.num(i < rel.length ? rel[i] : 0, info.path, info.key),
                radius: this.num(i < radii.length ? radii[i] : 0, info.path, info.key),
                tension: this.num(i < tensions.length ? tensions[i] : 0, info.path, info.key),
                hold: interps[i] === 1,
                inner: types[i] === 1,
                corner_angle: this.num(i < angles.length ? angles[i] : 0, info.path, info.key)
            });
        }
        return out;
    };

    /**
     * AE TextDocument -> bae-model TextDocument (value.rs). Fields bae-model does not have yet
     * (font_family, apply_fill, tsume, ...) ride along; serde ignores them, the AE import keeps them.
     */
    var TEXT_EXTRA = [
        ["fontFamily", "font_family", "string"],
        ["fontStyle", "font_style", "string"],
        ["applyFill", "apply_fill", "bool"],
        ["applyStroke", "apply_stroke", "bool"],
        ["autoLeading", "auto_leading", "bool"],
        // AE's fractions; bae-model has percent.
        ["horizontalScale", "horizontal_scale", "percent"],
        ["verticalScale", "vertical_scale", "percent"],
        ["superscript", "superscript", "bool"],
        ["subscript", "subscript", "bool"],
        ["tsume", "tsume", "number"],
        ["pointText", "point_text", "bool"],
        // Paragraph (AE 24.3+; bae-model has them).
        ["firstLineIndent", "first_line_indent", "number"],
        ["startIndent", "left_indent", "number"],
        ["endIndent", "right_indent", "number"],
        ["spaceBefore", "space_before", "number"],
        ["spaceAfter", "space_after", "number"]
    ];

    Exporter.prototype.textDocument = function (td, info) {
        var self = this;
        function n(v) {
            return self.num(v, info.path, info.key);
        }
        function get(key) {
            var v = tryGet(td, key);
            return v === null ? undefined : v;
        }
        // text, font and font_size are required by bae-model.
        var o = {text: String(td.text), font: String(get("font") || ""), font_size: n(get("fontSize") || 0)};
        var fill = get("fillColor");
        o.fill_color = fill ? this.color(fill, info.path, info.key).value : [1, 1, 1, 1];
        // bae-model: a stroke exists iff stroke_color is set.
        var stroke = get("strokeColor");
        if (get("applyStroke") && stroke) {
            o.stroke_color = this.color(stroke, info.path, info.key).value;
        }
        if (get("strokeWidth") !== undefined) {
            o.stroke_width = n(get("strokeWidth"));
        }
        if (get("strokeOverFill") !== undefined) {
            o.stroke_over_fill = !!get("strokeOverFill");
        }
        var just = get("justification");
        if (just !== undefined) {
            o.justification = this.enumToken("ParagraphJustification", just, info.path, info.key);
        }
        if (get("tracking") !== undefined) {
            o.tracking = n(get("tracking"));
        }
        // bae-model: no leading means auto leading.
        if (!get("autoLeading") && get("leading") !== undefined) {
            o.leading = n(get("leading"));
        }
        var flags = [["baselineShift", "baseline_shift"]];
        for (var f = 0; f < flags.length; f++) {
            if (get(flags[f][0]) !== undefined) {
                o[flags[f][1]] = n(get(flags[f][0]));
            }
        }
        var bools = [["fauxBold", "faux_bold"], ["fauxItalic", "faux_italic"], ["allCaps", "all_caps"],
            ["smallCaps", "small_caps"]];
        for (var b = 0; b < bools.length; b++) {
            if (get(bools[b][0]) !== undefined) {
                o[bools[b][1]] = !!get(bools[b][0]);
            }
        }
        // Box text only: on point text AE throws or returns junk for these.
        if (get("boxText")) {
            var size = get("boxTextSize");
            var pos = get("boxTextPos");
            if (size) {
                o.box_size = [n(size[0]), n(size[1])];
            }
            if (pos) {
                o.box_position = [n(pos[0]), n(pos[1])];
            }
        }
        // bae-model: horizontal / vertical (AE 24.3+).
        var orientation = get("lineOrientation");
        if (orientation !== undefined && typeof LineOrientation !== "undefined") {
            o.line_orientation = orientation === LineOrientation.HORIZONTAL ? "horizontal" : "vertical";
        }
        for (var i = 0; i < TEXT_EXTRA.length; i++) {
            var e = TEXT_EXTRA[i];
            var v = get(e[0]);
            if (v === undefined) {
                continue;
            }
            o[e[1]] = e[2] === "string" ? String(v) : (e[2] === "bool" ? !!v : (e[2] === "percent" ? n(v) * 100 : n(v)));
        }
        return {type: "text_document", value: o};
    };

    // ------------------------------------------------------------------ markers

    Exporter.prototype.markers = function (markerProp, owner, ownerPath) {
        if (!markerProp) {
            return;
        }
        var n = 0;
        try {
            n = markerProp.numKeys;
        } catch (e) {
            return;
        }
        if (n === 0) {
            return;
        }
        var container = addChild(owner, newPrim("markers", null));
        for (var i = 1; i <= n; i++) {
            var name = "marker_" + i;
            var path = ownerPath + "/markers/" + name;
            var m = addChild(container, newPrim(name, "Marker"));
            var mv = markerProp.keyValue(i);
            this.setTime(m, "time", markerProp.keyTime(i), path);
            this.setTime(m, "duration", tryGet(mv, "duration"), path);
            var strings = [["comment", "comment"], ["chapter", "chapter"], ["url", "url"],
                ["frameTarget", "frame_target"], ["cuePointName", "cue_point_name"]];
            for (var s = 0; s < strings.length; s++) {
                var sv = tryGet(mv, strings[s][0]);
                if (sv) {
                    this.setString(m, strings[s][1], sv);
                }
            }
            if (tryGet(mv, "eventCuePoint")) {
                this.setBool(m, "ae:eventCuePoint", true);
            }
            var label = tryGet(mv, "label");
            if (label) {
                this.setInt(m, "label", label, path);
            }
            if (tryGet(mv, "protectedRegion")) {
                this.setBool(m, "protected_region", true);
            }
            var params = tryCall(mv, "getParameters");
            if (params) {
                for (var k in params) {
                    if (hasOwn(params, k)) {
                        this.setString(m, "ae:param:" + BAE.encodeSegment(k), params[k]);
                    }
                }
            }
            this.stats.markers++;
        }
    };

    // ------------------------------------------------------------------ project items

    function itemKey(item) {
        return "$" + item.id;
    }

    Exporter.prototype.itemCommon = function (item, prim, path) {
        this.setString(prim, "name", item.name);
        this.setInt(prim, "ae:id", item.id, path);
        var parent = tryGet(item, "parentFolder");
        if (parent && hasOwn(this.itemPaths, itemKey(parent))) {
            this.setAttr(prim, "ae:parentFolder", vRef(this.itemPaths[itemKey(parent)]));
        }
        var label = tryGet(item, "label");
        if (label) {
            this.setInt(prim, "label", label, path);
        }
        var comment = tryGet(item, "comment");
        if (comment) {
            this.setString(prim, "ae:comment", comment);
        }
    };

    function isSolidSource(src) {
        if (typeof SolidSource !== "undefined" && src instanceof SolidSource) {
            return true;
        }
        return src && src.color !== undefined && src.file === undefined;
    }

    function isPlaceholderSource(src) {
        return typeof PlaceholderSource !== "undefined" && src instanceof PlaceholderSource;
    }

    var IMAGE_EXT = /\.(png|jpe?g|tiff?|tga|exr|dpx|cin|bmp|psd|gif|webp|hdr|sgi|rgb|iff|pxr|pct|pic|crw|cr2|dng|nef|arw|heic)$/i;

    Exporter.prototype.assetPrim = function (item, prim, path) {
        this.itemCommon(item, prim, path);
        var src = item.mainSource;
        var file = tryGet(item, "file");
        var kind = "footage";
        if (isSolidSource(src)) {
            kind = "solid";
        } else if (!file && isPlaceholderSource(src)) {
            kind = "placeholder";
        } else if (!file && !item.footageMissing) {
            kind = "placeholder";
        } else if (src && src.isStill === false && IMAGE_EXT.test(fileName(item))) {
            kind = "sequence";
        }
        this.setAttr(prim, "kind", vEnum(kind));
        this.setInt(prim, "width", tryGet(item, "width"), path);
        this.setInt(prim, "height", tryGet(item, "height"), path);
        this.setNum(prim, "pixel_aspect", tryGet(item, "pixelAspect"), path);
        this.setTime(prim, "duration", tryGet(item, "duration"), path);
        this.setFrameRate(prim, "frame_rate", tryGet(item, "frameRate"));
        this.setBool(prim, "has_video", tryGet(item, "hasVideo"));
        this.setBool(prim, "has_audio", tryGet(item, "hasAudio"));
        if (item.footageMissing) {
            this.setBool(prim, "ae:footageMissing", true);
            this.warn("missing_footage", path, null, "footage is missing: " + fileName(item));
        }
        if (src) {
            if (kind === "solid") {
                this.setAttr(prim, "solid_color", this.color(src.color, path, "solid_color"));
            }
            this.setBool(prim, "ae:isStill", tryGet(src, "isStill"));
            this.setEnum(prim, "alpha_mode", "AlphaMode", tryGet(src, "alphaMode"), path);
            var premul = tryGet(src, "premulColor");
            if (premul) {
                this.setAttr(prim, "premultiply_color", this.color(premul, path, "premultiply_color"));
            }
            this.setBool(prim, "ae:invertAlpha", tryGet(src, "invertAlpha"));
            this.setEnum(prim, "ae:fieldSeparationType", "FieldSeparationType", tryGet(src, "fieldSeparationType"), path);
            this.setEnum(prim, "ae:removePulldown", "PulldownPhase", tryGet(src, "removePulldown"), path);
            this.setInt(prim, "loop", tryGet(src, "loop"), path);
            this.setNum(prim, "ae:conformFrameRate", tryGet(src, "conformFrameRate"), path);
            this.setNum(prim, "ae:nativeFrameRate", tryGet(src, "nativeFrameRate"), path);
        }
        if (kind === "sequence") {
            var first = /(\d+)\.[^.]+$/.exec(fileName(item));
            if (first) {
                this.setInt(prim, "sequence:first_frame", parseInt(first[1], 10), path);
            }
        }
        if (kind === "footage" || kind === "sequence") {
            this.manifestEntry(item, prim, path, kind);
        }
    };

    function fileName(item) {
        var file = tryGet(item, "file");
        if (file) {
            return file.name ? decodeName(file.name) : String(file);
        }
        var missing = item.mainSource ? tryGet(item.mainSource, "missingFootagePath") : "";
        return missing ? String(missing).replace(/^.*[\\\/]/, "") : "";
    }

    function decodeName(name) {
        try {
            return File.decode(name);
        } catch (e) {
            return name;
        }
    }

    function slashPath(p) {
        return String(p).replace(/\\/g, "/");
    }

    /** Relative path from directory `fromDir` to `to` (both absolute). Undefined across drives or UNC shares. */
    BAE.relativePath = function (fromDir, to) {
        var a = slashPath(fromDir).replace(/\/+$/, "").split("/");
        var b = slashPath(to).split("/");
        var windows = /^[A-Za-z]:$/.test(a[0]) || /^[A-Za-z]:$/.test(b[0]);
        function same(x, y) {
            return windows ? String(x).toLowerCase() === String(y).toLowerCase() : x === y;
        }
        // Drive letters must match; UNC paths ("//server/share/...") must share server and share.
        var root = a[0] === "" && a[1] === "" ? 4 : 1;
        for (var r = 0; r < root; r++) {
            if (!same(a[r], b[r])) {
                return undefined;
            }
        }
        var i = 0;
        while (i < a.length && i < b.length - 1 && same(a[i], b[i])) {
            i++;
        }
        var parts = [];
        for (var j = i; j < a.length; j++) {
            parts.push("..");
        }
        for (var k = i; k < b.length; k++) {
            parts.push(b[k]);
        }
        return parts.join("/");
    };

    /**
     * File facts go twice: as bae-model's Asset attributes (file:original, file:relative, file:size,
     * file:mtime; docs/spec/project-format.md section 5) so the importer can use them directly, and in
     * the manifest, which adds the .aep-relative path, image-sequence frames and collected copies.
     */
    Exporter.prototype.manifestEntry = function (item, prim, path, kind) {
        var file = tryGet(item, "file");
        var entry = {prim: path};
        var abs = file ? slashPath(file.fsName) : slashPath(tryGet(item.mainSource, "missingFootagePath") || "");
        entry.path_absolute = abs;
        this.setString(prim, "file:original", abs);
        if (this.options.outputDir) {
            var rel = BAE.relativePath(this.options.outputDir, abs);
            if (rel !== undefined) {
                entry.path_relative = rel;
                this.setString(prim, "file:relative", rel);
            }
        }
        if (this.options.projectDir) {
            var arel = BAE.relativePath(this.options.projectDir, abs);
            if (arel !== undefined) {
                entry.aep_relative = arel;
            }
        }
        if (item.footageMissing) {
            entry.missing = true;
        } else if (file && file.exists) {
            entry.size = file.length;
            this.setInt(prim, "file:size", file.length, path);
            if (file.modified) {
                entry.modified = isoDate(file.modified);
                this.setInt(prim, "file:mtime", file.modified.getTime(), path);
            }
        }
        if (kind === "sequence") {
            entry.sequence = {first: fileName(item)};
            var frames = file && !item.footageMissing ? sequenceFiles(file) : [];
            if (frames.length) {
                entry.sequence.count = frames.length;
            }
            entry.__frames = frames;
        }
        entry.__file = file;
        this.manifest.push(entry);
    };

    /** Files in the same folder that share the frame's prefix and extension (best effort). */
    function sequenceFiles(file) {
        var name = decodeName(file.name);
        var m = /^(.*?)(\d+)(\.[^.]+)$/.exec(name);
        if (!m) {
            return [file];
        }
        var prefix = m[1];
        var ext = m[3].toLowerCase();
        var found = file.parent.getFiles(function (f) {
            if (!(f instanceof File)) {
                return false;
            }
            var n = decodeName(f.name);
            var fm = /^(.*?)(\d+)(\.[^.]+)$/.exec(n);
            return !!fm && fm[1] === prefix && fm[3].toLowerCase() === ext;
        });
        found.sort(function (x, y) {
            return x.name < y.name ? -1 : (x.name > y.name ? 1 : 0);
        });
        return found;
    }

    Exporter.prototype.compPrim = function (comp, prim, path) {
        this.itemCommon(comp, prim, path);
        this.setInt(prim, "width", comp.width, path);
        this.setInt(prim, "height", comp.height, path);
        this.setNum(prim, "pixel_aspect", comp.pixelAspect, path);
        this.setFrameRate(prim, "frame_rate", comp.frameRate);
        this.setTime(prim, "duration", comp.duration, path);
        this.setTime(prim, "display_start_time", tryGet(comp, "displayStartTime"), path);
        var bg = tryGet(comp, "bgColor");
        if (bg) {
            this.setAttr(prim, "bg_color", this.color(bg, path, "bg_color"));
        }
        this.setTime(prim, "work_area_start", tryGet(comp, "workAreaStart"), path);
        this.setTime(prim, "work_area_duration", tryGet(comp, "workAreaDuration"), path);
        this.setNum(prim, "shutter_angle", tryGet(comp, "shutterAngle"), path);
        this.setNum(prim, "shutter_phase", tryGet(comp, "shutterPhase"), path);
        this.setInt(prim, "motion_blur_samples", tryGet(comp, "motionBlurSamplesPerFrame"), path);
        this.setInt(prim, "ae:motionBlurAdaptiveSampleLimit", tryGet(comp, "motionBlurAdaptiveSampleLimit"), path);
        this.setBool(prim, "motion_blur", tryGet(comp, "motionBlur"));
        this.setBool(prim, "ae:frameBlending", tryGet(comp, "frameBlending"));
        this.setBool(prim, "ae:draft3d", tryGet(comp, "draft3d"));
        this.setBool(prim, "ae:hideShyLayers", tryGet(comp, "hideShyLayers"));
        this.setBool(prim, "preserve_frame_rate", tryGet(comp, "preserveNestedFrameRate"));
        this.setBool(prim, "preserve_resolution", tryGet(comp, "preserveNestedResolution"));
        this.setBool(prim, "ae:dropFrame", tryGet(comp, "dropFrame"));
        var renderer = tryGet(comp, "renderer");
        if (renderer) {
            this.setAttr(prim, "renderer", vEnum(hasOwn(RENDERERS, renderer) ? RENDERERS[renderer] : String(renderer)));
        }
        var rf = tryGet(comp, "resolutionFactor");
        if (rf) {
            this.setAttr(prim, "ae:resolutionFactor", {type: "vec2", value: [this.num(rf[0], path), this.num(rf[1], path)]});
        }
        this.markers(tryGet(comp, "markerProperty"), prim, path);

        var layersPrim = null;
        var compCtx = this.compCtx(comp, path);
        for (var i = 1; i <= comp.numLayers; i++) {
            if (!layersPrim) {
                layersPrim = addChild(prim, newPrim("layers", null));
            }
            var layer = comp.layer(i);
            var lp = compCtx.layerPaths[i];
            var lprim = addChild(layersPrim, newPrim(lp.substr(lp.lastIndexOf("/") + 1), "Layer"));
            this.layerPrim(layer, lprim, lp, compCtx);
        }
    };

    /** AE renderer matchNames -> bae-model Comp.renderer tokens (Classic 3D keeps
     *  its pre-CS6 match name "ADBE Advanced 3d"; Advanced 3D is "ADBE Calder"). */
    var RENDERERS = {"ADBE Advanced 3d": "classic_3d", "ADBE Calder": "advanced_3d", "ADBE Ernst": "cinema_4d"};

    /** Precompute layer paths so parents, track mattes and layer parameters can refer to any layer. */
    Exporter.prototype.compCtx = function (comp, compPath) {
        var names = new NameRegistry();
        var paths = {};
        for (var i = 1; i <= comp.numLayers; i++) {
            paths[i] = compPath + "/layers/" + names.take(comp.layer(i).name, "layer");
        }
        return {comp: comp, path: compPath, layerPaths: paths};
    };

    function layerKind(layer) {
        var mn = layer.matchName;
        if (mn === "ADBE Text Layer") {
            return "text";
        }
        if (mn === "ADBE Vector Layer") {
            return "shape";
        }
        if (mn === "ADBE Camera Layer") {
            return "camera";
        }
        if (mn === "ADBE Light Layer") {
            return "light";
        }
        if (tryGet(layer, "nullLayer")) {
            return "null";
        }
        if (tryGet(layer, "adjustmentLayer")) {
            return "adjustment";
        }
        var src = tryGet(layer, "source");
        if (src && src instanceof CompItem) {
            return "pre_comp";
        }
        if (src && src.mainSource && isSolidSource(src.mainSource)) {
            return "solid";
        }
        if (src && !src.hasVideo && src.hasAudio) {
            return "audio";
        }
        return "footage";
    }

    Exporter.prototype.layerPrim = function (layer, prim, path, compCtx) {
        var kind = layerKind(layer);
        this.stats.layers++;
        this.setAttr(prim, "kind", vEnum(kind));
        this.setString(prim, "ae:matchName", layer.matchName);
        this.setString(prim, "name", layer.name);
        var comment = tryGet(layer, "comment");
        if (comment) {
            this.setString(prim, "ae:comment", comment);
        }
        var label = tryGet(layer, "label");
        if (label) {
            this.setInt(prim, "label", label, path);
        }
        this.setInt(prim, "ae:index", layer.index, path);
        this.setInt(prim, "ae:id", tryGet(layer, "id"), path);

        var src = tryGet(layer, "source");
        if (src && hasOwn(this.itemPaths, itemKey(src))) {
            var sp = this.itemPaths[itemKey(src)];
            // bae-model: comps, footage and solids are all referenced through a prim_ref `source`.
            this.setAttr(prim, "source", vRef(sp));
        }
        var parent = tryGet(layer, "parent");
        if (parent) {
            this.setAttr(prim, "parent", vRef(compCtx.layerPaths[parent.index]));
        }
        this.setTime(prim, "in_point", layer.inPoint, path);
        this.setTime(prim, "out_point", layer.outPoint, path);
        this.setTime(prim, "start_time", layer.startTime, path);
        this.setNum(prim, "stretch", tryGet(layer, "stretch"), path);
        this.setBool(prim, "enabled", layer.enabled);
        this.setBool(prim, "audio_enabled", tryGet(layer, "audioEnabled"));
        this.setBool(prim, "solo", layer.solo);
        this.setBool(prim, "shy", layer.shy);
        this.setBool(prim, "locked", layer.locked);
        this.setBool(prim, "guide", tryGet(layer, "guideLayer"));
        this.setBool(prim, "adjustment_layer", tryGet(layer, "adjustmentLayer"));
        this.setBool(prim, "ae:environmentLayer", tryGet(layer, "environmentLayer"));
        this.setBool(prim, "three_d", tryGet(layer, "threeDLayer"));
        if (kind === "text") {
            this.setBool(prim, "ae:threeDPerChar", tryGet(layer, "threeDPerChar"));
        }
        this.setEnum(prim, "auto_orient", "AutoOrientType", tryGet(layer, "autoOrient"), path);
        this.setEnum(prim, "blend_mode", "BlendingMode", tryGet(layer, "blendingMode"), path);
        this.setBool(prim, "ae:preserveTransparency", tryGet(layer, "preserveTransparency"));
        var tmt = tryGet(layer, "trackMatteType");
        this.setEnum(prim, "track_matte", "TrackMatteType", tmt, path);
        if (tmt !== undefined && typeof TrackMatteType !== "undefined" && tmt !== TrackMatteType.NO_TRACK_MATTE) {
            var matteLayer = tryGet(layer, "trackMatteLayer");
            var matteIndex = matteLayer ? matteLayer.index : (matteLayer === undefined ? layer.index - 1 : 0);
            if (matteIndex > 0 && compCtx.layerPaths[matteIndex]) {
                this.setAttr(prim, "track_matte_layer", vRef(compCtx.layerPaths[matteIndex]));
            }
        }
        this.setBool(prim, "ae:isTrackMatte", tryGet(layer, "isTrackMatte"));
        this.setBool(prim, "motion_blur", tryGet(layer, "motionBlur"));
        this.setBool(prim, "ae:effectsActive", tryGet(layer, "effectsActive"));
        this.setBool(prim, "collapse_transformation", tryGet(layer, "collapseTransformation"));
        this.setBool(prim, "time_remap_enabled", tryGet(layer, "timeRemapEnabled"));
        this.setEnum(prim, "ae:frameBlendingType", "FrameBlendingType", tryGet(layer, "frameBlendingType"), path);
        this.setEnum(prim, "quality", "LayerQuality", tryGet(layer, "quality"), path);
        this.setEnum(prim, "sampling", "LayerSamplingQuality", tryGet(layer, "samplingQuality"), path);
        if (kind === "light") {
            this.setEnum(prim, "light:type", "LightType", tryGet(layer, "lightType"), path);
        }
        var position = null;
        try {
            position = layer.property("ADBE Transform Group").property("ADBE Position");
        } catch (e) {
            position = null;
        }
        if (position && tryGet(position, "dimensionsSeparated")) {
            this.setBool(prim, "transform:separate_dimensions", true);
        }

        var layerCtx = {layer: layer, prim: prim, comp: compCtx, maskNames: [], maskPaths: []};
        var masks = null;
        try {
            masks = layer.property("ADBE Mask Parade");
        } catch (e2) {
            masks = null;
        }
        if (masks) {
            var maskNames = new NameRegistry();
            for (var m = 1; m <= masks.numProperties; m++) {
                var mname = maskNames.take(masks.property(m).name, "mask");
                layerCtx.maskNames.push(mname);
                layerCtx.maskPaths.push(path + "/masks/" + mname);
            }
        }
        var ctx = new PrimCtx(prim, path, layerCtx);
        // Reserve "markers" so an indexed group can never take that container name.
        ctx.containerNames.take("markers", "markers");
        this.walkGroup(layer, ctx, []);
        var markerProp = null;
        try {
            markerProp = layer.property("ADBE Marker");
        } catch (e3) {
            markerProp = null;
        }
        this.markers(markerProp, prim, path);
    };

    Exporter.prototype.projectPrim = function (project) {
        var prim = newPrim("project", "Project");
        var path = "/project";
        if (project.file) {
            this.setString(prim, "ae:fileName", decodeName(project.file.name));
        }
        var bpc = tryGet(project, "bitsPerChannel");
        if (bpc) {
            this.setAttr(prim, "bit_depth", vEnum(String(bpc)));
        }
        this.setBool(prim, "blend_colors_using_gamma_1", tryGet(project, "linearBlending"));
        this.setBool(prim, "linearize", tryGet(project, "linearizeWorkingSpace"));
        this.setString(prim, "working_space", tryGet(project, "workingSpace"));
        this.setNum(prim, "ae:workingGamma", tryGet(project, "workingGamma"), path);
        var engine = tryGet(project, "expressionEngine");
        if (engine) {
            this.setAttr(prim, "expression_engine", vEnum(/^javascript/.test(engine) ? "javascript" : String(engine)));
        }
        this.setInt(prim, "ae:displayStartFrame", tryGet(project, "displayStartFrame"), path);
        this.setEnum(prim, "ae:framesCountType", "FramesCountType", tryGet(project, "framesCountType"), path);
        this.setEnum(prim, "time_display", "TimeDisplayType", tryGet(project, "timeDisplayType"), path);
        this.setEnum(prim, "ae:feetFramesFilmType", "FeetFramesFilmType", tryGet(project, "feetFramesFilmType"), path);
        this.setEnum(prim, "ae:footageTimecodeDisplayStartType", "FootageTimecodeDisplayStartType",
            tryGet(project, "footageTimecodeDisplayStartType"), path);
        this.setBool(prim, "ae:framesUseFeetFrames", tryGet(project, "framesUseFeetFrames"));
        this.setEnum(prim, "ae:gpuAccelType", "GpuAccelType", tryGet(project, "gpuAccelType"), path);
        return prim;
    };

    /** Items to export: everything, or the selected comps plus what they use. */
    Exporter.prototype.selectItems = function (project) {
        var all = [];
        for (var i = 1; i <= project.numItems; i++) {
            all.push(project.item(i));
        }
        if (!this.options.selectedCompsOnly) {
            return all;
        }
        var keep = {};
        var queue = [];
        var sel = project.selection || [];
        for (var s = 0; s < sel.length; s++) {
            if (sel[s] instanceof CompItem) {
                queue.push(sel[s]);
            }
        }
        while (queue.length) {
            var comp = queue.pop();
            if (hasOwn(keep, itemKey(comp))) {
                continue;
            }
            keep[itemKey(comp)] = true;
            for (var l = 1; l <= comp.numLayers; l++) {
                var src = tryGet(comp.layer(l), "source");
                if (!src) {
                    continue;
                }
                if (src instanceof CompItem) {
                    queue.push(src);
                } else {
                    keep[itemKey(src)] = true;
                }
            }
        }
        var out = [];
        for (var j = 0; j < all.length; j++) {
            if (all[j] instanceof FolderItem || hasOwn(keep, itemKey(all[j]))) {
                out.push(all[j]);
            }
        }
        return out;
    };

    /** Build the interchange document as a plain object. Does not touch the file system except to stat footage. */
    BAE.buildDocument = function (options) {
        var started = new Date().getTime();
        var ex = new Exporter(options);
        var project = app.project;
        var items = ex.selectItems(project);

        var folders = newPrim("folders", null);
        var assets = newPrim("assets", null);
        var comps = newPrim("comps", null);
        var folderNames = new NameRegistry();
        var assetNames = new NameRegistry();
        var compNames = new NameRegistry();
        var i;
        var item;
        // Pass 1: assign every item a prim path so references resolve regardless of order.
        for (i = 0; i < items.length; i++) {
            item = items[i];
            if (item instanceof FolderItem) {
                ex.itemPaths[itemKey(item)] = "/folders/" + folderNames.take(item.name, "folder");
            } else if (item instanceof CompItem) {
                ex.itemPaths[itemKey(item)] = "/comps/" + compNames.take(item.name, "comp");
            } else if (item instanceof FootageItem) {
                ex.itemPaths[itemKey(item)] = "/assets/" + assetNames.take(item.name, "asset");
            }
        }
        // Pass 2: export.
        for (i = 0; i < items.length; i++) {
            item = items[i];
            var path = ex.itemPaths[itemKey(item)];
            if (!path) {
                continue;
            }
            var name = path.substr(path.lastIndexOf("/") + 1);
            if (item instanceof FolderItem) {
                ex.itemCommon(item, addChild(folders, newPrim(name, "Folder")), path);
                ex.stats.folders++;
            } else if (item instanceof CompItem) {
                ex.compPrim(item, addChild(comps, newPrim(name, "Comp")), path);
                ex.stats.comps++;
            } else {
                ex.assetPrim(item, addChild(assets, newPrim(name, "Asset")), path);
                ex.stats.assets++;
            }
        }
        var prims = [ex.projectPrim(project)];
        if (folders.children) {
            prims.push(folders);
        }
        if (assets.children) {
            prims.push(assets);
        }
        if (comps.children) {
            prims.push(comps);
        }

        var doc = {
            format: "bae-interchange",
            format_version: BAE.FORMAT_VERSION,
            profile: "ae",
            generator: {name: "bae-ae-export", version: BAE.VERSION},
            host: {app: "After Effects", version: String(tryGet(app, "version")), build: String(tryGet(app, "buildName")),
                os: String($.os), language: String(tryGet(app, "isoLanguage"))},
            exported_at: isoDate(new Date()),
            source: {},
            time: {unit: "flicks", flicks_per_second: FLICKS_PER_SECOND, key_time_base: "comp"},
            prims: prims,
            assets: ex.manifest,
            report: {warnings: ex.warnings, unsupported: ex.unsupported, stats: ex.stats}
        };
        if (project.file) {
            doc.source.project_path = slashPath(project.file.fsName);
            doc.source.project_name = decodeName(project.file.name);
        }
        ex.stats.seconds = (new Date().getTime() - started) / 1000;
        return doc;
    };

    // ------------------------------------------------------------------ file output

    /** `name`, or `name_2.ext`, `name_3.ext` ... if already used (case-insensitive, for Windows and macOS). */
    function uniqueFileName(used, name) {
        var dot = name.lastIndexOf(".");
        var stem = dot > 0 ? name.substr(0, dot) : name;
        var ext = dot > 0 ? name.substr(dot) : "";
        var candidate = name;
        var n = 2;
        while (hasOwn(used, "$" + candidate.toLowerCase())) {
            candidate = stem + "_" + n + ext;
            n++;
        }
        used["$" + candidate.toLowerCase()] = true;
        return candidate;
    }

    /** Copy footage next to the interchange file and fill in `collected`. */
    function collectAssets(doc, outFile, warn) {
        var base = outFile.name.replace(/\.json$/i, "").replace(/\.bae-interchange$/i, "");
        var dirName = base + ".assets";
        var dir = new Folder(outFile.parent.fsName + "/" + dirName);
        // Folder.create() fails on paths through a symlink (/tmp on macOS): check, never assume.
        if (!dir.exists && !dir.create()) {
            warn("collect_failed", "/assets", "cannot create " + dir.fsName + " (use a real path, e.g. /private/tmp)");
            return;
        }
        var taken = new NameRegistry();
        var usedFiles = {};
        for (var i = 0; i < doc.assets.length; i++) {
            var entry = doc.assets[i];
            var file = entry.__file;
            if (!file || entry.missing) {
                continue;
            }
            if (entry.sequence) {
                var sub = taken.take(entry.prim.substr(entry.prim.lastIndexOf("/") + 1), "sequence");
                var subDir = new Folder(dir.fsName + "/" + sub);
                if (!subDir.exists && !subDir.create()) {
                    warn("collect_failed", entry.prim, "cannot create " + subDir.fsName);
                    continue;
                }
                var list = [];
                var frames = entry.__frames || [];
                for (var f = 0; f < frames.length; f++) {
                    var fname = decodeName(frames[f].name);
                    if (frames[f].copy(subDir.fsName + "/" + fname)) {
                        list.push(dirName + "/" + sub + "/" + fname);
                    } else {
                        warn("collect_failed", entry.prim, "could not copy " + frames[f].fsName);
                    }
                }
                entry.collected = list;
            } else {
                var target = uniqueFileName(usedFiles, decodeName(file.name));
                if (file.copy(dir.fsName + "/" + target)) {
                    entry.collected = dirName + "/" + target;
                } else {
                    warn("collect_failed", entry.prim, "could not copy " + file.fsName);
                }
            }
        }
    }

    function stripPrivate(doc) {
        for (var i = 0; i < doc.assets.length; i++) {
            delete doc.assets[i].__file;
            delete doc.assets[i].__frames;
        }
        stripTree(doc.prims);
    }

    function stripTree(list) {
        if (!list) {
            return;
        }
        for (var i = 0; i < list.length; i++) {
            delete list[i].__path;
            delete list[i].__names;
            stripTree(list[i].children);
        }
    }

    BAE.finish = function (doc) {
        stripPrivate(doc);
        return doc;
    };

    /** Export to options.outputPath. Returns the document. */
    BAE.exportProject = function (options) {
        var outFile = new File(options.outputPath);
        options.outputDir = slashPath(outFile.parent.fsName);
        if (app.project.file) {
            options.projectDir = slashPath(app.project.file.parent.fsName);
        }
        var doc = BAE.buildDocument(options);
        if (options.collectAssets) {
            collectAssets(doc, outFile, function (code, path, message) {
                doc.report.warnings.push({code: code, path: path, message: message});
            });
        }
        BAE.finish(doc);
        var text = BAE.stringify(doc, options.pretty === false ? "" : "  ");
        outFile.encoding = "UTF-8";
        outFile.lineFeed = "Unix";
        if (!outFile.open("w")) {
            throw new Error("Cannot open " + outFile.fsName + " for writing: " + outFile.error);
        }
        outFile.write(text);
        outFile.write("\n");
        outFile.close();
        return doc;
    };

    // ------------------------------------------------------------------ UI

    // Non-ASCII text is \u-escaped: ExtendScript reads BOM-less .jsx files in the system code page.
    var STRINGS = {
        en: {
            title: "Export to BAE",
            noProject: "Open a project first.",
            selectedOnly: "Selected compositions only (plus what they use)",
            collect: "Collect footage files next to the export",
            pretty: "Indented JSON (larger, easier to diff)",
            onlyModified: "Only modified properties (smaller, needs BAE defaults)",
            ok: "Export",
            cancel: "Cancel",
            save: "Save BAE interchange file",
            done: "Exported %1 comps, %2 layers, %3 keyframes.\n%4 warnings, %5 unsupported items (see report in the file).",
            failed: "Export failed: ",
            writePref: "\n\nEnable Preferences > Scripting & Expressions > \"Allow Scripts to Write Files and Access Network\"."
        },
        zh: {
            title: "\u5BFC\u51FA\u5230 BAE",
            noProject: "\u8BF7\u5148\u6253\u5F00\u4E00\u4E2A\u5DE5\u7A0B\u3002",
            selectedOnly: "\u53EA\u5BFC\u51FA\u9009\u4E2D\u7684\u5408\u6210\uFF08\u4EE5\u53CA\u5B83\u4EEC\u7528\u5230\u7684\u7D20\u6750\u548C\u9884\u5408\u6210\uFF09",
            collect: "\u628A\u7D20\u6750\u6587\u4EF6\u6536\u96C6\u5230\u5BFC\u51FA\u6587\u4EF6\u65C1\u8FB9",
            pretty: "\u7F29\u8FDB JSON\uFF08\u6587\u4EF6\u66F4\u5927\uFF0C\u4FBF\u4E8E\u5BF9\u6BD4\uFF09",
            onlyModified: "\u53EA\u5BFC\u51FA\u4FEE\u6539\u8FC7\u7684\u5C5E\u6027\uFF08\u6587\u4EF6\u66F4\u5C0F\uFF0C\u4F9D\u8D56 BAE \u7684\u9ED8\u8BA4\u503C\uFF09",
            ok: "\u5BFC\u51FA",
            cancel: "\u53D6\u6D88",
            save: "\u4FDD\u5B58 BAE \u4EA4\u6362\u6587\u4EF6",
            done: "\u5DF2\u5BFC\u51FA %1 \u4E2A\u5408\u6210\u3001%2 \u4E2A\u56FE\u5C42\u3001%3 \u4E2A\u5173\u952E\u5E27\u3002\n%4 \u6761\u8B66\u544A\uFF0C%5 \u9879\u4E0D\u652F\u6301\uFF08\u8BE6\u89C1\u6587\u4EF6\u91CC\u7684 report\uFF09\u3002",
            failed: "\u5BFC\u51FA\u5931\u8D25\uFF1A",
            writePref: "\n\n\u8BF7\u5728 \u9996\u9009\u9879 > \u811A\u672C\u548C\u8868\u8FBE\u5F0F \u4E2D\u52FE\u9009\u300C\u5141\u8BB8\u811A\u672C\u5199\u5165\u6587\u4EF6\u548C\u8BBF\u95EE\u7F51\u7EDC\u300D\u3002"
        }
    };

    function tr(key) {
        var lang = String(tryGet(app, "isoLanguage") || "en");
        var table = lang.substr(0, 2) === "zh" ? STRINGS.zh : STRINGS.en;
        return table[key];
    }

    function format(s, args) {
        for (var i = 0; i < args.length; i++) {
            s = s.split("%" + (i + 1)).join(String(args[i]));
        }
        return s;
    }

    function askOptions() {
        var w = new Window("dialog", tr("title"));
        w.orientation = "column";
        w.alignChildren = "left";
        var selectedOnly = w.add("checkbox", undefined, tr("selectedOnly"));
        var collect = w.add("checkbox", undefined, tr("collect"));
        var pretty = w.add("checkbox", undefined, tr("pretty"));
        var onlyModified = w.add("checkbox", undefined, tr("onlyModified"));
        pretty.value = true;
        var buttons = w.add("group");
        buttons.add("button", undefined, tr("ok"), {name: "ok"});
        buttons.add("button", undefined, tr("cancel"), {name: "cancel"});
        if (w.show() !== 1) {
            return null;
        }
        var base = app.project.file ? decodeName(app.project.file.name).replace(/\.aepx?$/i, "") : "project";
        var dir = app.project.file ? app.project.file.parent.fsName : Folder.desktop.fsName;
        var target = new File(dir + "/" + base + ".bae-interchange.json").saveDlg(tr("save"), "*.json");
        if (!target) {
            return null;
        }
        var outPath = target.fsName;
        if (!/\.json$/i.test(outPath)) {
            outPath += ".bae-interchange.json";
        }
        return {outputPath: outPath, selectedCompsOnly: selectedOnly.value, collectAssets: collect.value,
            pretty: pretty.value, onlyModified: onlyModified.value};
    }

    function main() {
        // AE keeps globals between script runs: consume the headless options so a later
        // interactive run does not silently reuse them.
        var headless = typeof BAE_EXPORT_OPTIONS !== "undefined" && BAE_EXPORT_OPTIONS;
        global.BAE_EXPORT_OPTIONS = undefined;
        if (!app.project) {
            if (!headless) {
                alert(tr("noProject"));
            }
            return;
        }
        var options = headless || askOptions();
        if (!options) {
            return;
        }
        try {
            var doc = BAE.exportProject(options);
            var s = doc.report.stats;
            var msg = format(tr("done"), [s.comps, s.layers, s.keyframes, doc.report.warnings.length,
                doc.report.unsupported.length]);
            if (headless) {
                $.writeln(msg);
            } else {
                alert(msg, tr("title"));
            }
        } catch (e) {
            var text = tr("failed") + e + (e.line ? " (line " + e.line + ")" : "");
            if (/permission|write|open/i.test(String(e))) {
                text += tr("writePref");
            }
            if (headless) {
                $.writeln(text);
            } else {
                alert(text, tr("title"), true);
            }
        }
    }

    BAE.Exporter = Exporter;
    BAE.PrimCtx = PrimCtx;

    /**
     * AttrSpec of one standalone property, for tools such as bae-anim-samples.jsx.
     * Returns {spec, warnings, unsupported}; spec is undefined when the property has no exportable value.
     */
    BAE.propertyAttrSpec = function (prop) {
        var ex = new Exporter({});
        var prim = newPrim("property", null);
        ex.exportProperty(prop, new PrimCtx(prim, "/property", null), [{matchName: prop.matchName, occurrence: 1}]);
        var spec;
        for (var k in prim.attrs || {}) {
            if (hasOwn(prim.attrs, k)) {
                spec = prim.attrs[k];
            }
        }
        return {spec: spec, warnings: ex.warnings, unsupported: ex.unsupported};
    };

    global.BAE_EXPORT = BAE;
    // Like BAE_EXPORT_OPTIONS, the no-autorun flag is consumed so it does not outlive this run.
    var noAutorun = typeof BAE_EXPORT_NO_AUTORUN !== "undefined" && BAE_EXPORT_NO_AUTORUN;
    global.BAE_EXPORT_NO_AUTORUN = undefined;
    if (!noAutorun) {
        main();
    }
// $.global: a file loaded with $.evalFile from inside a function (tools/ae/aectl does that) does not
// get the global object as `this`.
}(typeof $ !== "undefined" && $.global ? $.global : this));

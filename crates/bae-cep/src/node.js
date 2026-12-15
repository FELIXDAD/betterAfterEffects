// Node for CEP pages whose manifest asks for it (--enable-nodejs), as After
// Effects' CEP 12 (Node 17.7.2) gives them, without a Node runtime:
// `require` loads the extension's own CommonJS files, JSON and npm packages
// (plain JavaScript) and BAE's stand-ins for Node's built-in modules; the
// page has AE's `module`, `process`, `Buffer`, `global`, `cep_node`,
// `__dirname` (the extension folder) and `__filename`. File, digest and
// environment calls are synchronous requests to BAE.
(function (BAE) {
  "use strict";

  function host(path, args) {
    var xhr = new XMLHttpRequest();
    xhr.open("POST", BAE.hostOrigin + "/__host/" + path, false);
    xhr.send(JSON.stringify(args || {}));
    if (xhr.status !== 200) {
      return { err: 1 };
    }
    return JSON.parse(xhr.responseText);
  }

  function fs(op, args) {
    return host("fs/" + op, args);
  }

  var windows = BAE.platform === "win32";
  var sep = windows ? "\\" : "/";

  // ---- buffer ----

  function encodingName(encoding) {
    switch (String(encoding || "utf8").toLowerCase()) {
      case "utf8":
      case "utf-8":
        return "utf8";
      case "hex":
        return "hex";
      case "base64":
        return "base64";
      case "base64url":
        return "base64url";
      case "latin1":
      case "binary":
        return "latin1";
      case "ascii":
        return "ascii";
      case "ucs2":
      case "ucs-2":
      case "utf16le":
      case "utf-16le":
        return "utf16le";
      default:
        throw new TypeError("Unknown encoding: " + encoding);
    }
  }

  function binaryString(bytes) {
    var text = "";
    for (var i = 0; i < bytes.length; i += 0x8000) {
      text += String.fromCharCode.apply(null, bytes.subarray(i, i + 0x8000));
    }
    return text;
  }

  function bytesOfString(text, encoding) {
    var i;
    var out;
    switch (encodingName(encoding)) {
      case "utf8":
        return new TextEncoder().encode(text);
      case "hex":
        out = new Uint8Array(text.length >> 1);
        for (i = 0; i < out.length; i++) {
          var byte = parseInt(text.substr(i * 2, 2), 16);
          if (isNaN(byte)) {
            return out.subarray(0, i);
          }
          out[i] = byte;
        }
        return out;
      case "base64":
      case "base64url": {
        var clean = text.replace(/-/g, "+").replace(/_/g, "/").replace(/[^A-Za-z0-9+/]/g, "");
        while (clean.length % 4) {
          clean += "=";
        }
        var binary = atob(clean);
        out = new Uint8Array(binary.length);
        for (i = 0; i < binary.length; i++) {
          out[i] = binary.charCodeAt(i);
        }
        return out;
      }
      case "latin1":
      case "ascii":
        out = new Uint8Array(text.length);
        for (i = 0; i < text.length; i++) {
          out[i] = text.charCodeAt(i) & 0xff;
        }
        return out;
      case "utf16le":
        out = new Uint8Array(text.length * 2);
        for (i = 0; i < text.length; i++) {
          var unit = text.charCodeAt(i);
          out[i * 2] = unit & 0xff;
          out[i * 2 + 1] = unit >> 8;
        }
        return out;
    }
  }

  class Buffer extends Uint8Array {
    static from(value, encodingOrOffset, length) {
      if (typeof value === "string") {
        var bytes = bytesOfString(value, encodingOrOffset);
        return new Buffer(bytes.buffer, bytes.byteOffset, bytes.length);
      }
      if (value instanceof ArrayBuffer) {
        var offset = encodingOrOffset || 0;
        return new Buffer(value, offset, length === undefined ? value.byteLength - offset : length);
      }
      if (value instanceof Uint8Array) {
        var copy = new Buffer(value.length);
        copy.set(value);
        return copy;
      }
      if (value && value.type === "Buffer" && Array.isArray(value.data)) {
        return Buffer.from(value.data);
      }
      if (value && typeof value.length === "number") {
        var out = new Buffer(value.length);
        for (var i = 0; i < value.length; i++) {
          out[i] = value[i] & 0xff;
        }
        return out;
      }
      throw new TypeError(
        "The first argument must be of type string or an instance of Buffer, ArrayBuffer, or Array or an Array-like Object."
      );
    }
    static alloc(size, fill, encoding) {
      var buffer = new Buffer(size);
      if (fill !== undefined && fill !== 0) {
        buffer.fill(fill, 0, size, encoding);
      }
      return buffer;
    }
    static allocUnsafe(size) {
      return new Buffer(size);
    }
    static allocUnsafeSlow(size) {
      return new Buffer(size);
    }
    static isBuffer(value) {
      return value instanceof Buffer;
    }
    static isEncoding(encoding) {
      try {
        encodingName(encoding);
        return true;
      } catch (error) {
        return false;
      }
    }
    static byteLength(value, encoding) {
      return typeof value === "string" ? bytesOfString(value, encoding).length : value.byteLength;
    }
    static concat(list, total) {
      if (total === undefined) {
        total = list.reduce(function (n, b) {
          return n + b.length;
        }, 0);
      }
      var out = Buffer.alloc(total);
      var at = 0;
      for (var i = 0; i < list.length && at < total; i++) {
        var part = list[i].subarray(0, total - at);
        out.set(part, at);
        at += part.length;
      }
      return out;
    }
    static compare(a, b) {
      return Buffer.prototype.compare.call(a, b);
    }
    toString(encoding, start, end) {
      var bytes = this.subarray(start || 0, end === undefined ? this.length : end);
      switch (encodingName(encoding)) {
        case "utf8":
          return new TextDecoder("utf-8").decode(bytes);
        case "hex":
          return Array.prototype.map
            .call(bytes, function (b) {
              return (b < 16 ? "0" : "") + b.toString(16);
            })
            .join("");
        case "base64":
          return btoa(binaryString(bytes));
        case "base64url":
          return btoa(binaryString(bytes)).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
        case "latin1":
          return binaryString(bytes);
        case "ascii":
          return binaryString(
            Uint8Array.from(bytes, function (b) {
              return b & 0x7f;
            })
          );
        case "utf16le": {
          var text = "";
          for (var i = 0; i + 1 < bytes.length; i += 2) {
            text += String.fromCharCode(bytes[i] | (bytes[i + 1] << 8));
          }
          return text;
        }
      }
    }
    toJSON() {
      return { type: "Buffer", data: Array.from(this) };
    }
    equals(other) {
      return this.compare(other) === 0;
    }
    compare(other) {
      var n = Math.min(this.length, other.length);
      for (var i = 0; i < n; i++) {
        if (this[i] !== other[i]) {
          return this[i] < other[i] ? -1 : 1;
        }
      }
      return this.length === other.length ? 0 : this.length < other.length ? -1 : 1;
    }
    // Node's slice shares memory, as subarray does.
    slice(start, end) {
      return this.subarray(start, end);
    }
    write(text, offset, length, encoding) {
      if (typeof offset === "string") {
        encoding = offset;
        offset = 0;
        length = undefined;
      } else if (typeof length === "string") {
        encoding = length;
        length = undefined;
      }
      offset = offset || 0;
      var bytes = bytesOfString(text, encoding);
      var n = Math.min(bytes.length, this.length - offset, length === undefined ? Infinity : length);
      this.set(bytes.subarray(0, n), offset);
      return n;
    }
    copy(target, targetStart, sourceStart, sourceEnd) {
      var part = this.subarray(sourceStart || 0, sourceEnd === undefined ? this.length : sourceEnd);
      part = part.subarray(0, Math.max(0, target.length - (targetStart || 0)));
      target.set(part, targetStart || 0);
      return part.length;
    }
    fill(value, offset, end, encoding) {
      if (typeof offset === "string") {
        encoding = offset;
        offset = 0;
        end = this.length;
      }
      offset = offset || 0;
      end = end === undefined ? this.length : end;
      if (typeof value !== "string") {
        return Uint8Array.prototype.fill.call(this, typeof value === "number" ? value & 0xff : 0, offset, end);
      }
      var pattern = bytesOfString(value, encoding);
      for (var i = offset; i < end && pattern.length; i++) {
        this[i] = pattern[(i - offset) % pattern.length];
      }
      return this;
    }
    indexOf(value, byteOffset, encoding) {
      if (typeof value === "number") {
        return Uint8Array.prototype.indexOf.call(this, value & 0xff, byteOffset);
      }
      var needle = typeof value === "string" ? bytesOfString(value, encoding) : value;
      outer: for (var i = byteOffset || 0; i <= this.length - needle.length; i++) {
        for (var j = 0; j < needle.length; j++) {
          if (this[i + j] !== needle[j]) {
            continue outer;
          }
        }
        return i;
      }
      return -1;
    }
    includes(value, byteOffset, encoding) {
      return this.indexOf(value, byteOffset, encoding) !== -1;
    }
  }
  Buffer.poolSize = 8192;
  [
    ["UInt8", "Uint8", 1],
    ["Int8", "Int8", 1],
    ["UInt16LE", "Uint16", 2, true],
    ["UInt16BE", "Uint16", 2, false],
    ["Int16LE", "Int16", 2, true],
    ["Int16BE", "Int16", 2, false],
    ["UInt32LE", "Uint32", 4, true],
    ["UInt32BE", "Uint32", 4, false],
    ["Int32LE", "Int32", 4, true],
    ["Int32BE", "Int32", 4, false],
    ["FloatLE", "Float32", 4, true],
    ["FloatBE", "Float32", 4, false],
    ["DoubleLE", "Float64", 8, true],
    ["DoubleBE", "Float64", 8, false],
    ["BigUInt64LE", "BigUint64", 8, true],
    ["BigUInt64BE", "BigUint64", 8, false],
    ["BigInt64LE", "BigInt64", 8, true],
    ["BigInt64BE", "BigInt64", 8, false],
  ].forEach(function (d) {
    function view(b) {
      return new DataView(b.buffer, b.byteOffset, b.byteLength);
    }
    var read = function (offset) {
      return view(this)["get" + d[1]](offset || 0, d[3]);
    };
    var write = function (value, offset) {
      view(this)["set" + d[1]](offset || 0, value, d[3]);
      return (offset || 0) + d[2];
    };
    // Node has both spellings (readUInt8 and readUint8).
    [d[0], d[0].replace("UInt", "Uint")].forEach(function (name) {
      Buffer.prototype["read" + name] = read;
      Buffer.prototype["write" + name] = write;
    });
  });

  // ---- events ----

  function listenersOf(emitter) {
    if (!emitter._events) {
      emitter._events = Object.create(null);
    }
    return emitter._events;
  }

  function EventEmitter() {
    listenersOf(this);
  }
  EventEmitter.prototype.addListener = EventEmitter.prototype.on = function (type, listener) {
    var events = listenersOf(this);
    (events[type] = events[type] || []).push(listener);
    return this;
  };
  EventEmitter.prototype.prependListener = function (type, listener) {
    var events = listenersOf(this);
    (events[type] = events[type] || []).unshift(listener);
    return this;
  };
  function onceWrapper(emitter, type, listener) {
    function wrapped() {
      emitter.removeListener(type, wrapped);
      return listener.apply(emitter, arguments);
    }
    wrapped.listener = listener;
    return wrapped;
  }
  EventEmitter.prototype.once = function (type, listener) {
    return this.on(type, onceWrapper(this, type, listener));
  };
  EventEmitter.prototype.prependOnceListener = function (type, listener) {
    return this.prependListener(type, onceWrapper(this, type, listener));
  };
  EventEmitter.prototype.removeListener = EventEmitter.prototype.off = function (type, listener) {
    var list = listenersOf(this)[type];
    if (list) {
      for (var i = list.length - 1; i >= 0; i--) {
        if (list[i] === listener || list[i].listener === listener) {
          list.splice(i, 1);
          break;
        }
      }
    }
    return this;
  };
  EventEmitter.prototype.removeAllListeners = function (type) {
    if (type === undefined) {
      this._events = Object.create(null);
    } else {
      delete listenersOf(this)[type];
    }
    return this;
  };
  EventEmitter.prototype.emit = function (type) {
    var list = listenersOf(this)[type];
    var args = Array.prototype.slice.call(arguments, 1);
    if (!list || !list.length) {
      if (type === "error") {
        throw args[0] instanceof Error ? args[0] : new Error("Unhandled error. (" + args[0] + ")");
      }
      return false;
    }
    list.slice().forEach(function (listener) {
      listener.apply(this, args);
    }, this);
    return true;
  };
  EventEmitter.prototype.listeners = function (type) {
    return (listenersOf(this)[type] || []).map(function (l) {
      return l.listener || l;
    });
  };
  EventEmitter.prototype.rawListeners = function (type) {
    return (listenersOf(this)[type] || []).slice();
  };
  EventEmitter.prototype.listenerCount = function (type) {
    return (listenersOf(this)[type] || []).length;
  };
  EventEmitter.prototype.eventNames = function () {
    var events = listenersOf(this);
    return Object.keys(events).filter(function (k) {
      return events[k].length;
    });
  };
  EventEmitter.prototype.setMaxListeners = function (n) {
    this._maxListeners = n;
    return this;
  };
  EventEmitter.prototype.getMaxListeners = function () {
    return this._maxListeners === undefined ? EventEmitter.defaultMaxListeners : this._maxListeners;
  };
  EventEmitter.EventEmitter = EventEmitter;
  EventEmitter.defaultMaxListeners = 10;
  EventEmitter.once = function (emitter, type) {
    return new Promise(function (resolve, reject) {
      emitter.once(type, function () {
        resolve(Array.prototype.slice.call(arguments));
      });
      if (type !== "error") {
        emitter.once("error", reject);
      }
    });
  };

  // ---- util ----

  var inspectCustom = Symbol.for("nodejs.util.inspect.custom");
  function inspect(value, options, depth, seen) {
    depth = depth === undefined ? (options && options.depth !== undefined ? options.depth : 2) : depth;
    seen = seen || [];
    if (value && typeof value[inspectCustom] === "function") {
      return String(value[inspectCustom](depth, options || {}));
    }
    switch (typeof value) {
      case "string":
        return seen.length ? "'" + value.replace(/'/g, "\\'") + "'" : value;
      case "function":
        return "[Function: " + (value.name || "(anonymous)") + "]";
      case "symbol":
      case "bigint":
      case "number":
      case "boolean":
      case "undefined":
        return String(value) + (typeof value === "bigint" ? "n" : "");
    }
    if (value === null) {
      return "null";
    }
    if (value instanceof Error) {
      return value.stack || String(value);
    }
    if (value instanceof Date) {
      return value.toISOString();
    }
    if (value instanceof RegExp) {
      return String(value);
    }
    if (seen.indexOf(value) !== -1) {
      return "[Circular]";
    }
    if (depth < 0) {
      return Array.isArray(value) ? "[Array]" : "[Object]";
    }
    var inner = seen.concat([value]);
    var item = function (v) {
      return inspect(v, options, depth - 1, inner.length ? inner : [value]);
    };
    if (Buffer.isBuffer(value)) {
      return "<Buffer " + Array.prototype.map
        .call(value.subarray(0, 50), function (b) {
          return (b < 16 ? "0" : "") + b.toString(16);
        })
        .join(" ") + (value.length > 50 ? " ..." : "") + ">";
    }
    if (Array.isArray(value)) {
      return value.length ? "[ " + value.map(item).join(", ") + " ]" : "[]";
    }
    var keys = Object.keys(value);
    if (!keys.length) {
      return "{}";
    }
    return "{ " + keys
      .map(function (k) {
        return (/^[A-Za-z_$][\w$]*$/.test(k) ? k : "'" + k + "'") + ": " + item(value[k]);
      })
      .join(", ") + " }";
  }
  inspect.custom = inspectCustom;

  function format(f) {
    var args = Array.prototype.slice.call(arguments, 1);
    var text;
    if (typeof f !== "string") {
      args.unshift(f);
      text = "";
    } else {
      text = f.replace(/%([sdifjoOc%])/g, function (match, kind) {
        if (kind === "%") {
          return "%";
        }
        if (!args.length) {
          return match;
        }
        var arg = args.shift();
        switch (kind) {
          case "s":
            return typeof arg === "object" && arg !== null ? inspect(arg, { depth: 1 }) : String(arg);
          case "d":
          case "i":
            return typeof arg === "bigint" ? arg + "n" : String(kind === "i" ? parseInt(arg, 10) : Number(arg));
          case "f":
            return String(parseFloat(arg));
          case "j":
            try {
              return JSON.stringify(arg);
            } catch (error) {
              return "[Circular]";
            }
          case "c":
            return "";
          default:
            return inspect(arg);
        }
      });
    }
    return args.reduce(function (out, arg) {
      return out + (out ? " " : "") + (typeof arg === "string" ? arg : inspect(arg));
    }, text);
  }

  function isDeepStrictEqual(a, b) {
    if (Object.is(a, b)) {
      return true;
    }
    if (typeof a !== "object" || typeof b !== "object" || a === null || b === null) {
      return false;
    }
    if (Object.getPrototypeOf(a) !== Object.getPrototypeOf(b)) {
      return false;
    }
    if (a instanceof Date) {
      return a.getTime() === b.getTime();
    }
    var ka = Object.keys(a);
    var kb = Object.keys(b);
    return (
      ka.length === kb.length &&
      ka.every(function (k) {
        return Object.prototype.hasOwnProperty.call(b, k) && isDeepStrictEqual(a[k], b[k]);
      })
    );
  }

  var promisifyCustom = Symbol.for("nodejs.util.promisify.custom");
  function promisify(fn) {
    if (fn[promisifyCustom]) {
      return fn[promisifyCustom];
    }
    return function () {
      var self = this;
      var args = Array.prototype.slice.call(arguments);
      return new Promise(function (resolve, reject) {
        fn.apply(
          self,
          args.concat(function (error, value) {
            if (error) {
              reject(error);
            } else {
              resolve(value);
            }
          })
        );
      });
    };
  }
  promisify.custom = promisifyCustom;

  var nodeUtil = {
    format: format,
    inspect: inspect,
    isDeepStrictEqual: isDeepStrictEqual,
    promisify: promisify,
    callbackify: function (fn) {
      return function () {
        var args = Array.prototype.slice.call(arguments);
        var callback = args.pop();
        fn.apply(this, args).then(
          function (value) {
            callback(null, value);
          },
          function (error) {
            callback(error);
          }
        );
      };
    },
    inherits: function (ctor, superCtor) {
      ctor.super_ = superCtor;
      Object.setPrototypeOf(ctor.prototype, superCtor.prototype);
    },
    deprecate: function (fn, message) {
      var warned = false;
      return function () {
        if (!warned) {
          warned = true;
          console.warn("DeprecationWarning: " + message);
        }
        return fn.apply(this, arguments);
      };
    },
    isArray: Array.isArray,
    isBoolean: function (v) {
      return typeof v === "boolean";
    },
    isNull: function (v) {
      return v === null;
    },
    isNullOrUndefined: function (v) {
      return v == null;
    },
    isNumber: function (v) {
      return typeof v === "number";
    },
    isString: function (v) {
      return typeof v === "string";
    },
    isSymbol: function (v) {
      return typeof v === "symbol";
    },
    isUndefined: function (v) {
      return v === undefined;
    },
    isRegExp: function (v) {
      return v instanceof RegExp;
    },
    isObject: function (v) {
      return v !== null && typeof v === "object";
    },
    isDate: function (v) {
      return v instanceof Date;
    },
    isError: function (v) {
      return v instanceof Error;
    },
    isFunction: function (v) {
      return typeof v === "function";
    },
    isPrimitive: function (v) {
      return v === null || (typeof v !== "object" && typeof v !== "function");
    },
    isBuffer: Buffer.isBuffer,
    types: {
      isDate: function (v) {
        return v instanceof Date;
      },
      isRegExp: function (v) {
        return v instanceof RegExp;
      },
      isPromise: function (v) {
        return v instanceof Promise;
      },
      isTypedArray: function (v) {
        return ArrayBuffer.isView(v) && !(v instanceof DataView);
      },
      isUint8Array: function (v) {
        return v instanceof Uint8Array;
      },
      isArrayBuffer: function (v) {
        return v instanceof ArrayBuffer;
      },
    },
    TextEncoder: TextEncoder,
    TextDecoder: TextDecoder,
  };

  // ---- crypto ----

  function bytesOf(data, encoding) {
    return typeof data === "string" ? Buffer.from(data, encoding) : Buffer.from(data);
  }

  var hashNames = { md5: "md5", sha1: "sha1", sha224: "sha224", sha256: "sha256", sha384: "sha384", sha512: "sha512" };
  function hashName(algorithm) {
    var name = hashNames[String(algorithm).toLowerCase().replace(/^rsa-/, "").replace(/-/g, "")];
    if (!name) {
      throw new Error("Digest method not supported");
    }
    return name;
  }
  function digestOf(name, bytes) {
    return Buffer.from(host("util/hash", { alg: name, data: bytes.toString("base64") }).data, "base64");
  }

  function Hash(name) {
    this._name = name;
    this._parts = [];
  }
  Hash.prototype.update = function (data, encoding) {
    this._parts.push(bytesOf(data, encoding));
    return this;
  };
  Hash.prototype.digest = function (encoding) {
    var out = digestOf(this._name, Buffer.concat(this._parts));
    return encoding ? out.toString(encoding) : out;
  };
  Hash.prototype.copy = function () {
    var copy = new Hash(this._name);
    copy._parts = this._parts.slice();
    return copy;
  };

  function Hmac(name, key) {
    var block = name === "sha384" || name === "sha512" ? 128 : 64;
    var k = key;
    if (k.length > block) {
      k = digestOf(name, k);
    }
    this._name = name;
    this._inner = Buffer.alloc(block, 0x36);
    this._outer = Buffer.alloc(block, 0x5c);
    for (var i = 0; i < k.length; i++) {
      this._inner[i] ^= k[i];
      this._outer[i] ^= k[i];
    }
    this._parts = [this._inner];
  }
  Hmac.prototype.update = Hash.prototype.update;
  Hmac.prototype.digest = function (encoding) {
    var inner = digestOf(this._name, Buffer.concat(this._parts));
    var out = digestOf(this._name, Buffer.concat([this._outer, inner]));
    return encoding ? out.toString(encoding) : out;
  };

  function randomBytes(size, callback) {
    var out = Buffer.alloc(size);
    for (var i = 0; i < size; i += 65536) {
      window.crypto.getRandomValues(out.subarray(i, i + 65536));
    }
    if (callback) {
      setTimeout(function () {
        callback(null, out);
      }, 0);
      return undefined;
    }
    return out;
  }

  var nodeCrypto = {
    createHash: function (algorithm) {
      return new Hash(hashName(algorithm));
    },
    createHmac: function (algorithm, key, encoding) {
      return new Hmac(hashName(algorithm), bytesOf(key, encoding));
    },
    getHashes: function () {
      return Object.keys(hashNames);
    },
    randomBytes: randomBytes,
    randomFillSync: function (buffer) {
      window.crypto.getRandomValues(buffer);
      return buffer;
    },
    randomInt: function (min, max) {
      if (max === undefined) {
        max = min;
        min = 0;
      }
      return min + Math.floor((randomBytes(4).readUInt32LE(0) / 4294967296) * (max - min));
    },
    randomUUID: function () {
      return window.crypto.randomUUID();
    },
    getRandomValues: function (array) {
      return window.crypto.getRandomValues(array);
    },
    timingSafeEqual: function (a, b) {
      if (a.length !== b.length) {
        throw new RangeError("Input buffers must have the same byte length");
      }
      var diff = 0;
      for (var i = 0; i < a.length; i++) {
        diff |= a[i] ^ b[i];
      }
      return diff === 0;
    },
    webcrypto: window.crypto,
  };

  // ---- url, querystring ----

  function fileURLToPath(url) {
    var u = typeof url === "string" ? new URL(url) : url;
    var path = decodeURIComponent(u.pathname);
    return windows ? path.replace(/^\/([A-Za-z]:)/, "$1").replace(/\//g, "\\") : path;
  }

  function pathToFileURL(path) {
    var p = nodePath.resolve(path).replace(/\\/g, "/");
    return new URL("file://" + (p.charAt(0) === "/" ? "" : "/") + encodeURI(p).replace(/[?#]/g, encodeURIComponent));
  }

  var nodeQuerystring = {
    escape: encodeURIComponent,
    unescape: function (s) {
      return decodeURIComponent(s);
    },
    parse: function (text, separator, equals) {
      var out = {};
      String(text || "")
        .split(separator || "&")
        .forEach(function (pair) {
          if (!pair) {
            return;
          }
          var at = pair.indexOf(equals || "=");
          var decode = function (s) {
            try {
              return decodeURIComponent(s.replace(/\+/g, " "));
            } catch (error) {
              return s;
            }
          };
          var key = decode(at < 0 ? pair : pair.slice(0, at));
          var value = at < 0 ? "" : decode(pair.slice(at + 1));
          if (Object.prototype.hasOwnProperty.call(out, key)) {
            out[key] = [].concat(out[key], value);
          } else {
            out[key] = value;
          }
        });
      return out;
    },
    stringify: function (object, separator, equals) {
      return Object.keys(object || {})
        .map(function (key) {
          return [].concat(object[key]).map(function (value) {
            return encodeURIComponent(key) + (equals || "=") + encodeURIComponent(value === undefined || value === null ? "" : value);
          }).join(separator || "&");
        })
        .join(separator || "&");
    },
  };
  nodeQuerystring.decode = nodeQuerystring.parse;
  nodeQuerystring.encode = nodeQuerystring.stringify;

  // Node's legacy url.parse fields, from the WHATWG parser.
  function parseUrl(text, parseQuery) {
    var href = String(text);
    var result = {
      protocol: null,
      slashes: null,
      auth: null,
      host: null,
      port: null,
      hostname: null,
      hash: null,
      search: null,
      query: parseQuery ? {} : null,
      pathname: null,
      path: null,
      href: href,
    };
    var hashAt = href.indexOf("#");
    var rest = href;
    if (hashAt >= 0) {
      result.hash = href.slice(hashAt);
      rest = href.slice(0, hashAt);
    }
    var queryAt = rest.indexOf("?");
    if (queryAt >= 0) {
      result.search = rest.slice(queryAt);
      result.query = parseQuery ? nodeQuerystring.parse(result.search.slice(1)) : result.search.slice(1);
      rest = rest.slice(0, queryAt);
    }
    var scheme = /^([a-z][a-z0-9+.-]*:)/i.exec(rest);
    if (scheme) {
      result.protocol = scheme[1].toLowerCase();
      rest = rest.slice(scheme[1].length);
    }
    if (rest.slice(0, 2) === "//") {
      result.slashes = true;
      rest = rest.slice(2);
      var slash = rest.indexOf("/");
      var authority = slash < 0 ? rest : rest.slice(0, slash);
      rest = slash < 0 ? "" : rest.slice(slash);
      var at = authority.lastIndexOf("@");
      if (at >= 0) {
        result.auth = decodeURIComponent(authority.slice(0, at));
        authority = authority.slice(at + 1);
      }
      result.host = authority.toLowerCase();
      var port = /:(\d*)$/.exec(authority);
      if (port) {
        result.port = port[1];
        authority = authority.slice(0, -port[0].length);
      }
      result.hostname = authority.toLowerCase();
      if (!rest) {
        rest = "/";
      }
    }
    result.pathname = rest || null;
    result.path = (result.pathname || "") + (result.search || "") || null;
    return result;
  }

  var nodeUrl = {
    URL: URL,
    URLSearchParams: URLSearchParams,
    parse: parseUrl,
    format: function (u) {
      if (typeof u === "string") {
        return u;
      }
      if (u instanceof URL) {
        return u.toString();
      }
      var search = u.search || (u.query && typeof u.query === "object" ? "?" + nodeQuerystring.stringify(u.query) : u.query ? "?" + u.query : "");
      var host = u.host || (u.hostname ? u.hostname + (u.port ? ":" + u.port : "") : "");
      var protocol = u.protocol ? u.protocol.replace(/:?$/, ":") : "";
      var slashes = u.slashes || /^(https?|ftp|file):$/.test(protocol) ? "//" : "";
      return protocol + (host || protocol === "file:" ? slashes : "") + (u.auth ? u.auth + "@" : "") + host + (u.pathname || "") + search + (u.hash || "");
    },
    resolve: function (from, to) {
      var resolved = new URL(to, new URL(from, "resolve://"));
      if (resolved.protocol === "resolve:") {
        return resolved.pathname + resolved.search + resolved.hash;
      }
      return resolved.toString();
    },
    fileURLToPath: fileURLToPath,
    pathToFileURL: pathToFileURL,
  };

  // ---- assert ----

  function AssertionError(options) {
    var error = new Error(options.message);
    error.name = "AssertionError";
    error.code = "ERR_ASSERTION";
    error.actual = options.actual;
    error.expected = options.expected;
    error.operator = options.operator;
    error.generatedMessage = !options.given;
    Object.setPrototypeOf(error, AssertionError.prototype);
    return error;
  }
  AssertionError.prototype = Object.create(Error.prototype, { constructor: { value: AssertionError } });

  function check(pass, actual, expected, operator, message, defaultMessage) {
    if (pass) {
      return;
    }
    if (message instanceof Error) {
      throw message;
    }
    throw new AssertionError({ message: message || defaultMessage, actual: actual, expected: expected, operator: operator, given: !!message });
  }
  function assert(value, message) {
    check(value, value, true, "==", message, "The expression evaluated to a falsy value");
  }
  assert.ok = assert;
  assert.AssertionError = AssertionError;
  assert.fail = function (message) {
    check(false, undefined, undefined, "fail", message, "Failed");
  };
  assert.equal = function (a, b, message) {
    check(a == b, a, b, "==", message, inspect(a) + " == " + inspect(b));
  };
  assert.notEqual = function (a, b, message) {
    check(a != b, a, b, "!=", message, inspect(a) + " != " + inspect(b));
  };
  assert.strictEqual = function (a, b, message) {
    check(Object.is(a, b), a, b, "strictEqual", message, "Expected values to be strictly equal:\n\n" + inspect(a) + " !== " + inspect(b));
  };
  assert.notStrictEqual = function (a, b, message) {
    check(!Object.is(a, b), a, b, "notStrictEqual", message, 'Expected "actual" to be strictly unequal to: ' + inspect(b));
  };
  assert.deepEqual = assert.deepStrictEqual = function (a, b, message) {
    check(isDeepStrictEqual(a, b), a, b, "deepStrictEqual", message, "Expected values to be strictly deep-equal");
  };
  assert.notDeepEqual = assert.notDeepStrictEqual = function (a, b, message) {
    check(!isDeepStrictEqual(a, b), a, b, "notDeepStrictEqual", message, 'Expected "actual" not to be strictly deep-equal to: ' + inspect(b));
  };
  assert.match = function (text, regexp, message) {
    check(regexp.test(text), text, regexp, "match", message, "The input did not match the regular expression " + regexp);
  };
  assert.throws = function (fn, expected, message) {
    try {
      fn();
    } catch (error) {
      if (typeof expected === "function" && expected.prototype !== undefined && !(error instanceof expected)) {
        throw error;
      }
      if (expected instanceof RegExp) {
        check(expected.test(String(error)), error, expected, "throws", message, "The error did not match " + expected);
      }
      return;
    }
    check(false, undefined, expected, "throws", typeof expected === "string" ? expected : message, "Missing expected exception.");
  };
  assert.doesNotThrow = function (fn, message) {
    try {
      fn();
    } catch (error) {
      check(false, error, undefined, "doesNotThrow", message, "Got unwanted exception.\nActual message: \"" + error.message + "\"");
    }
  };
  assert.rejects = function (promise, expected, message) {
    return Promise.resolve(typeof promise === "function" ? promise() : promise).then(
      function () {
        check(false, undefined, expected, "rejects", message, "Missing expected rejection.");
      },
      function () {}
    );
  };
  assert.strict = assert;

  // ---- string_decoder ----

  function StringDecoder(encoding) {
    this.encoding = encodingName(encoding);
    this._decoder = this.encoding === "utf8" ? new TextDecoder("utf-8") : null;
  }
  StringDecoder.prototype.write = function (buffer) {
    return this._decoder ? this._decoder.decode(buffer, { stream: true }) : Buffer.from(buffer).toString(this.encoding);
  };
  StringDecoder.prototype.end = function (buffer) {
    var text = buffer ? this.write(buffer) : "";
    return this._decoder ? text + this._decoder.decode() : text;
  };

  // ---- timers ----

  if (typeof window.setImmediate !== "function") {
    window.setImmediate = function (callback) {
      var args = Array.prototype.slice.call(arguments, 1);
      return setTimeout(function () {
        callback.apply(null, args);
      }, 0);
    };
    window.clearImmediate = clearTimeout;
  }
  var nodeTimers = {
    setTimeout: window.setTimeout.bind(window),
    clearTimeout: window.clearTimeout.bind(window),
    setInterval: window.setInterval.bind(window),
    clearInterval: window.clearInterval.bind(window),
    setImmediate: window.setImmediate,
    clearImmediate: window.clearImmediate,
  };

  // ---- fs ----

  function nodeError(code, syscall, path) {
    var names = { 3: "ENOENT", 4: "EACCES", 6: "EACCES", 8: "EISDIR", 9: "ENOTDIR", 10: "EEXIST" };
    var name = names[code] || "EIO";
    var error = new Error(name + ": " + syscall + " '" + path + "'");
    error.code = name;
    error.errno = code;
    error.syscall = syscall;
    error.path = path;
    return error;
  }

  function optionsEncoding(options) {
    var encoding = typeof options === "string" ? options : options && options.encoding;
    return encoding ? encodingName(encoding) : null;
  }

  function checked(result, syscall, path) {
    if (result.err !== 0) {
      throw nodeError(result.err, syscall, path);
    }
    return result.data;
  }

  function stats(s) {
    return {
      isFile: function () {
        return s.isFile;
      },
      isDirectory: function () {
        return s.isDirectory;
      },
      isSymbolicLink: function () {
        return false;
      },
      size: s.size,
      mtime: new Date(s.mtime),
      mtimeMs: s.mtime,
    };
  }

  var nodeFs = {
    constants: { F_OK: 0, R_OK: 4, W_OK: 2, X_OK: 1 },
    readFileSync: function (path, options) {
      var encoding = optionsEncoding(options);
      var bytes = Buffer.from(checked(fs("readFile", { path: String(path), encoding: "Base64" }), "open", path), "base64");
      return encoding ? bytes.toString(encoding) : bytes;
    },
    writeFileSync: function (path, data, options) {
      var bytes = data instanceof Uint8Array ? Buffer.from(data) : Buffer.from(String(data), optionsEncoding(options) || "utf8");
      checked(fs("writeFile", { path: String(path), data: bytes.toString("base64"), encoding: "Base64" }), "open", path);
    },
    appendFileSync: function (path, data, options) {
      var before = nodeFs.existsSync(path) ? nodeFs.readFileSync(path) : Buffer.alloc(0);
      var more = data instanceof Uint8Array ? data : Buffer.from(String(data), optionsEncoding(options) || "utf8");
      nodeFs.writeFileSync(path, Buffer.concat([before, more]));
    },
    copyFileSync: function (from, to) {
      nodeFs.writeFileSync(to, nodeFs.readFileSync(from));
    },
    existsSync: function (path) {
      return fs("stat", { path: String(path) }).err === 0;
    },
    accessSync: function (path) {
      checked(fs("stat", { path: String(path) }), "access", path);
    },
    statSync: function (path) {
      return stats(checked(fs("stat", { path: String(path) }), "stat", path));
    },
    readdirSync: function (path) {
      return checked(fs("readdir", { path: String(path) }), "scandir", path);
    },
    mkdirSync: function (path) {
      checked(fs("makedir", { path: String(path) }), "mkdir", path);
    },
    unlinkSync: function (path) {
      checked(fs("deleteFile", { path: String(path) }), "unlink", path);
    },
    renameSync: function (from, to) {
      checked(fs("rename", { from: String(from), to: String(to) }), "rename", from);
    },
    realpathSync: function (path) {
      nodeFs.accessSync(path);
      return nodePath.resolve(String(path));
    },
  };
  nodeFs.lstatSync = nodeFs.statSync;
  var fsNames = ["readFile", "writeFile", "appendFile", "copyFile", "access", "stat", "lstat", "readdir", "mkdir", "unlink", "rename", "realpath"];
  // The callback forms run the synchronous ones and answer on a later turn.
  fsNames.forEach(function (name) {
    nodeFs[name] = function () {
      var args = Array.prototype.slice.call(arguments);
      var callback = typeof args[args.length - 1] === "function" ? args.pop() : function () {};
      setTimeout(function () {
        var value;
        try {
          value = nodeFs[name + "Sync"].apply(null, args);
        } catch (error) {
          callback(error);
          return;
        }
        callback(null, value);
      }, 0);
    };
  });
  nodeFs.exists = function (path, callback) {
    setTimeout(function () {
      callback(nodeFs.existsSync(path));
    }, 0);
  };
  nodeFs.promises = {};
  fsNames.forEach(function (name) {
    nodeFs.promises[name] = function () {
      var args = arguments;
      return new Promise(function (resolve) {
        resolve(nodeFs[name + "Sync"].apply(null, args));
      });
    };
  });

  // ---- path ----

  function isAbsolute(p) {
    return windows ? /^([A-Za-z]:[\\/]|[\\/]{2})/.test(p) : p.charAt(0) === "/";
  }

  function normalize(p) {
    var root = "";
    var match = windows ? /^([A-Za-z]:)?[\\/]*/.exec(p) : /^\/*/.exec(p);
    if (windows && match[1]) {
      root = match[1] + (match[0].length > 2 ? sep : "");
    } else if (match[0].length) {
      root = sep;
    }
    var parts = [];
    p.slice(match[0].length)
      .split(/[\\/]+/)
      .forEach(function (part) {
        if (part === "..") {
          if (parts.length && parts[parts.length - 1] !== "..") {
            parts.pop();
          } else if (!root) {
            parts.push(part);
          }
        } else if (part && part !== ".") {
          parts.push(part);
        }
      });
    return root + parts.join(sep) || ".";
  }

  var nodePath = {
    sep: sep,
    delimiter: windows ? ";" : ":",
    isAbsolute: isAbsolute,
    normalize: normalize,
    join: function () {
      return normalize(Array.prototype.filter.call(arguments, Boolean).join(sep));
    },
    resolve: function () {
      var path = "";
      for (var i = arguments.length - 1; i >= 0 && !isAbsolute(path); i--) {
        path = arguments[i] + (path ? sep + path : "");
      }
      return normalize(isAbsolute(path) ? path : BAE.cwd + sep + path);
    },
    relative: function (from, to) {
      var a = nodePath.resolve(from).split(/[\\/]/).filter(Boolean);
      var b = nodePath.resolve(to).split(/[\\/]/).filter(Boolean);
      var same = 0;
      while (same < a.length && same < b.length && a[same] === b[same]) {
        same++;
      }
      return a
        .slice(same)
        .map(function () {
          return "..";
        })
        .concat(b.slice(same))
        .join(sep);
    },
    dirname: function (p) {
      var n = normalize(p);
      var i = Math.max(n.lastIndexOf("/"), n.lastIndexOf("\\"));
      return i <= 0 ? (i === 0 ? sep : ".") : n.slice(0, i);
    },
    basename: function (p, ext) {
      var base = String(p).split(/[\\/]/).filter(Boolean).pop() || "";
      return ext && base.slice(-ext.length) === ext ? base.slice(0, -ext.length) : base;
    },
    extname: function (p) {
      var base = nodePath.basename(p);
      var i = base.lastIndexOf(".");
      return i > 0 ? base.slice(i) : "";
    },
    parse: function (p) {
      var base = nodePath.basename(p);
      var ext = nodePath.extname(p);
      var dir = nodePath.dirname(p);
      return { root: isAbsolute(p) ? (windows ? p.slice(0, 3) : "/") : "", dir: dir, base: base, ext: ext, name: base.slice(0, base.length - ext.length) };
    },
    format: function (o) {
      var base = o.base || (o.name || "") + (o.ext || "");
      return o.dir ? o.dir + sep + base : (o.root || "") + base;
    },
    toNamespacedPath: function (p) {
      return p;
    },
  };
  nodePath.posix = nodePath;
  nodePath.win32 = nodePath;

  // ---- os ----

  var nodeOs = {
    EOL: windows ? "\r\n" : "\n",
    platform: function () {
      return BAE.platform;
    },
    type: function () {
      return windows ? "Windows_NT" : "Darwin";
    },
    arch: function () {
      return BAE.arch;
    },
    endianness: function () {
      return "LE";
    },
    homedir: function () {
      return BAE.home;
    },
    tmpdir: function () {
      return BAE.temp;
    },
    cpus: function () {
      var cpus = [];
      for (var i = 0; i < (navigator.hardwareConcurrency || 1); i++) {
        cpus.push({ model: "", speed: 0, times: { user: 0, nice: 0, sys: 0, idle: 0, irq: 0 } });
      }
      return cpus;
    },
    userInfo: function () {
      return { username: nodePath.basename(BAE.home), homedir: BAE.home, shell: null, uid: -1, gid: -1 };
    },
  };

  // ---- child_process ----

  var shell = windows ? ["cmd", "/C"] : ["/bin/sh", "-c"];
  function commandError(command, code, stderr) {
    var error = new Error("Command failed: " + command + (stderr ? "\n" + stderr : ""));
    error.code = code;
    error.status = code;
    error.stderr = stderr;
    return error;
  }
  // A started program as Node shows it: stdout / stderr 'data', 'exit' and
  // 'close'.
  function started(args) {
    var cep = window.cep;
    var result = cep.process.createProcess.apply(null, args);
    if (result.err !== 0) {
      throw commandError(args.join(" "), result.err, "");
    }
    var pid = result.data;
    var child = new EventEmitter();
    child.pid = pid;
    child.stdout = new EventEmitter();
    child.stderr = new EventEmitter();
    child.stdin = {
      write: function (data) {
        cep.process.stdin(pid, data);
      },
      end: function () {},
    };
    child.kill = function () {
      cep.process.terminate(pid);
    };
    cep.process.stdout(pid, function (data) {
      child.stdout.emit("data", data);
    });
    cep.process.stderr(pid, function (data) {
      child.stderr.emit("data", data);
    });
    cep.process.onquit(pid, function (code) {
      child.emit("exit", code);
      child.emit("close", code);
    });
    return child;
  }
  var childProcess = {
    spawn: function (command, args) {
      return started([command].concat(args || []));
    },
    exec: function (command, options, callback) {
      if (typeof options === "function") {
        callback = options;
      }
      var child = started(shell.concat([String(command)]));
      var out = "";
      var err = "";
      child.stdout.on("data", function (data) {
        out += data;
      });
      child.stderr.on("data", function (data) {
        err += data;
      });
      child.on("close", function (code) {
        if (callback) {
          callback(code ? commandError(command, code, err) : null, out, err);
        }
      });
      return child;
    },
    execSync: function (command, options) {
      var result = host("process/run", { command: String(command) });
      if (result.err !== 0) {
        throw commandError(command, result.data ? result.data.status : result.err, result.data ? result.data.stderr : "");
      }
      var stdout = result.data.stdout;
      return optionsEncoding(options) ? stdout : Buffer.from(stdout);
    },
  };

  // ---- process ----

  var startedAt = performance.now();
  var environment = null;
  var nodeProcess = new EventEmitter();
  Object.assign(nodeProcess, {
    title: "BAE",
    version: "v17.7.2",
    versions: { node: "17.7.2", cep: "12.0.0" },
    platform: BAE.platform,
    arch: BAE.arch,
    pid: BAE.pid,
    execPath: BAE.execPath,
    argv: [BAE.execPath],
    execArgv: [],
    exitCode: undefined,
    cwd: function () {
      return BAE.cwd;
    },
    nextTick: function (callback) {
      var args = Array.prototype.slice.call(arguments, 1);
      queueMicrotask(function () {
        callback.apply(null, args);
      });
    },
    hrtime: function (previous) {
      var now = performance.now();
      var seconds = Math.floor(now / 1000);
      var nanos = Math.floor((now % 1000) * 1e6);
      if (previous) {
        seconds -= previous[0];
        nanos -= previous[1];
        if (nanos < 0) {
          seconds -= 1;
          nanos += 1e9;
        }
      }
      return [seconds, nanos];
    },
    uptime: function () {
      return (performance.now() - startedAt) / 1000;
    },
    memoryUsage: function () {
      return { rss: 0, heapTotal: 0, heapUsed: 0, external: 0, arrayBuffers: 0 };
    },
    emitWarning: function (warning) {
      console.warn(String(warning));
    },
    exit: function () {},
    stdout: {
      write: function (text) {
        console.log(String(text).replace(/\n$/, ""));
        return true;
      },
    },
    stderr: {
      write: function (text) {
        console.error(String(text).replace(/\n$/, ""));
        return true;
      },
    },
  });
  nodeProcess.hrtime.bigint = function () {
    return BigInt(Math.floor(performance.now() * 1e6));
  };
  // AE's pages see AE's environment; BAE's see BAE's (read when first used).
  Object.defineProperty(nodeProcess, "env", {
    enumerable: true,
    get: function () {
      if (!environment) {
        var result = host("util/env", {});
        environment = result.err === 0 ? result.data : {};
      }
      return environment;
    },
    set: function (value) {
      environment = value;
    },
  });

  // ---- require ----

  // The legacy stream base class used by filesystem libraries.
  function Stream() {
    EventEmitter.call(this);
  }
  nodeUtil.inherits(Stream, EventEmitter);
  Stream.Stream = Stream;
  Stream.prototype.pipe = function (dest, options) {
    var source = this;
    function data(chunk) {
      if (dest.write(chunk) === false && source.pause) source.pause();
    }
    function drain() {
      if (source.resume) source.resume();
    }
    function end() {
      cleanup();
      if (!options || options.end !== false) dest.end();
    }
    function cleanup() {
      source.off("data", data);
      source.off("end", end);
      source.off("close", cleanup);
      dest.off("drain", drain);
      dest.off("close", cleanup);
    }
    source.on("data", data);
    source.on("end", end);
    source.on("close", cleanup);
    dest.on("drain", drain);
    dest.on("close", cleanup);
    dest.emit("pipe", source);
    return dest;
  };

  var builtins = {
    assert: assert,
    buffer: { Buffer: Buffer, kMaxLength: 4294967296, constants: { MAX_LENGTH: 4294967296 } },
    child_process: childProcess,
    constants: nodeFs.constants,
    crypto: nodeCrypto,
    events: EventEmitter,
    fs: nodeFs,
    "fs/promises": nodeFs.promises,
    os: nodeOs,
    path: nodePath,
    "path/posix": nodePath,
    "path/win32": nodePath,
    process: nodeProcess,
    querystring: nodeQuerystring,
    stream: Stream,
    string_decoder: { StringDecoder: StringDecoder },
    timers: nodeTimers,
    url: nodeUrl,
    util: nodeUtil,
  };
  // CEP bundlers emit side-effect imports of Node core modules, even
  // when a page uses none of their exports. Resolve the core names, but
  // report the exact unsupported operation if a page asks for one.
  ["cluster", "dgram", "dns", "domain", "http", "https", "net", "punycode",
    "readline", "tls", "tty", "v8", "vm", "zlib"].forEach(function (name) {
    builtins[name] = new Proxy(Object.create(null), {
      get: function (_, key) {
        var error = new Error("CEP does not implement " + name + "." + String(key));
        error.code = "ERR_METHOD_NOT_IMPLEMENTED";
        throw error;
      },
    });
  });
  builtins.module = { builtinModules: Object.keys(builtins).concat(["module"]).sort() };

  function stat(path) {
    var result = fs("stat", { path: path });
    return result.err === 0 ? result.data : null;
  }
  function isFile(path) {
    var s = stat(path);
    return !!(s && s.isFile);
  }
  function readText(path) {
    var text = checked(fs("readFile", { path: path, encoding: "UTF-8" }), "open", path);
    return text.charCodeAt(0) === 0xfeff ? text.slice(1) : text;
  }

  var extensions = [".js", ".json"];
  function asFile(path) {
    if (isFile(path)) {
      return path;
    }
    for (var i = 0; i < extensions.length; i++) {
      if (isFile(path + extensions[i])) {
        return path + extensions[i];
      }
    }
    return null;
  }
  function asIndex(path) {
    for (var i = 0; i < extensions.length; i++) {
      if (isFile(path + sep + "index" + extensions[i])) {
        return path + sep + "index" + extensions[i];
      }
    }
    return null;
  }
  // A package's entry for `require`: "exports" ("." and its "require",
  // "node" or "default" condition), else "main".
  function entryOf(pkg) {
    var entry = pkg.exports;
    if (entry && typeof entry === "object" && !Array.isArray(entry) && entry["."] !== undefined) {
      entry = entry["."];
    }
    while (entry && typeof entry === "object" && !Array.isArray(entry)) {
      entry = entry.require !== undefined ? entry.require : entry.node !== undefined ? entry.node : entry.default;
    }
    return typeof entry === "string" ? entry : pkg.main;
  }
  function asDirectory(path) {
    if (isFile(path + sep + "package.json")) {
      var entry;
      try {
        entry = entryOf(JSON.parse(readText(path + sep + "package.json")));
      } catch (error) {
        entry = null;
      }
      if (entry) {
        var main = nodePath.resolve(path, entry);
        var found = asFile(main) || asIndex(main);
        if (found) {
          return found;
        }
      }
    }
    return asIndex(path);
  }
  // node_modules folders from `folder` up to the root.
  function nodeModulePaths(folder) {
    var parts = normalize(folder).split(/[\\/]/);
    var paths = [];
    for (var i = parts.length; i > 0; i--) {
      if (parts[i - 1] === "node_modules") {
        continue;
      }
      var dir = parts.slice(0, i).join(sep) || sep;
      paths.push((dir === sep ? "" : dir) + sep + "node_modules");
    }
    return paths;
  }

  function Module(id, parent) {
    this.id = id;
    this.path = nodePath.dirname(id);
    this.exports = {};
    this.filename = null;
    this.loaded = false;
    this.children = [];
    this.paths = [];
    // Not among the keys, as in Node 17 (module.parent is deprecated).
    Object.defineProperty(this, "parent", { value: parent, writable: true, configurable: true });
  }
  Module.prototype.require = function (request) {
    return load(request, this);
  };

  var cache = Object.create(null);

  function requireStack(module) {
    var stack = [];
    for (var m = module; m; m = m.parent) {
      stack.push(m.filename);
    }
    return stack;
  }

  function resolve(request, parent) {
    var name = String(request);
    var bare = name.replace(/^node:/, "");
    if (Object.prototype.hasOwnProperty.call(builtins, bare)) {
      return bare;
    }
    var found = null;
    if (/^\.\.?([\\/]|$)/.test(name)) {
      var path = nodePath.resolve(nodePath.dirname(parent.filename), name);
      found = asFile(path) || asDirectory(path);
    } else if (isAbsolute(name)) {
      found = asFile(normalize(name)) || asDirectory(normalize(name));
    } else {
      for (var i = 0; i < parent.paths.length && !found; i++) {
        var candidate = parent.paths[i] + sep + name;
        found = asFile(candidate) || asDirectory(candidate);
      }
    }
    if (!found) {
      var stack = requireStack(parent);
      var error = new Error("Cannot find module '" + name + "'\nRequire stack:\n- " + stack.join("\n- "));
      error.code = "MODULE_NOT_FOUND";
      error.requireStack = stack;
      throw error;
    }
    return found;
  }

  function load(request, parent) {
    var filename = resolve(request, parent);
    if (Object.prototype.hasOwnProperty.call(builtins, filename)) {
      return builtins[filename];
    }
    var module = cache[filename];
    if (module) {
      return module.exports;
    }
    module = new Module(filename, parent);
    module.filename = filename;
    module.paths = nodeModulePaths(nodePath.dirname(filename));
    cache[filename] = module;
    parent.children.push(module);
    try {
      if (/\.json$/i.test(filename)) {
        module.exports = JSON.parse(readText(filename));
      } else {
        var source = readText(filename).replace(/^#!.*/, "");
        var url = "file://" + encodeURI(filename.replace(/\\/g, "/"));
        var wrapper = (0, eval)("(function (exports, require, module, __filename, __dirname) {" + source + "\n})\n//# sourceURL=" + url);
        wrapper.call(module.exports, module.exports, makeRequire(module), module, filename, nodePath.dirname(filename));
      }
    } catch (error) {
      delete cache[filename];
      throw error;
    }
    module.loaded = true;
    return module.exports;
  }

  function makeRequire(module) {
    function require(request) {
      return load(request, module);
    }
    require.resolve = function (request) {
      return resolve(request, module);
    };
    require.resolve.paths = function (request) {
      return Object.prototype.hasOwnProperty.call(builtins, String(request).replace(/^node:/, "")) ? null : module.paths.slice();
    };
    require.cache = cache;
    require.main = main;
    return require;
  }

  // The page is the main module. As in AE its packages come from the
  // extension folder's node_modules (and the folders above); relative paths
  // start at the page's folder.
  var main = new Module(".", null);
  main.filename = BAE.pageFile;
  main.path = BAE.pageFolder;
  main.paths = nodeModulePaths(BAE.extensionFolder);
  builtins.module.createRequire = function (filename) {
    var path = String(filename).replace(/^file:\/\//, "");
    var module = new Module(path, null);
    module.filename = path;
    module.paths = nodeModulePaths(nodePath.dirname(path));
    return makeRequire(module);
  };
  builtins.module.Module = Module;

  var require = makeRequire(main);
  window.require = require;
  window.module = main;
  window.process = nodeProcess;
  window.Buffer = Buffer;
  window.global = window;
  window.__dirname = BAE.extensionFolder;
  window.__filename = BAE.pageFile;
  window.cep_node = { global: window, process: nodeProcess, Buffer: Buffer, require: require };
})(BAE_CONSTANTS);

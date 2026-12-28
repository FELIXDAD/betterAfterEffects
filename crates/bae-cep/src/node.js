// Node for CEP pages whose manifest asks for it (--enable-nodejs), as After
// Effects' CEP 12 (Node 17.7.2) gives them, without a Node runtime:
// `require` loads the extension's own CommonJS files, JSON and npm packages
// (plain JavaScript) and BAE's stand-ins for Node's built-in modules; the
// page has AE's `module`, `process`, `Buffer`, `global`, `cep_node`,
// `__dirname` (the extension folder) and `__filename`. File, digest and
// environment calls are synchronous requests to BAE. node_more.js goes on where
// this file ends.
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
  // process.cwd().
  var folder = BAE.cwd;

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

  // Old packages make one without `new`, or with it from a text.
  function Buffer(value, encodingOrOffset, length) {
    return typeof value === "number" ? Buffer.alloc(value) : Buffer.from(value, encodingOrOffset, length);
  }
  class FastBuffer extends Uint8Array {
    static from(value, encodingOrOffset, length) {
      if (typeof value === "string") {
        var bytes = bytesOfString(value, encodingOrOffset);
        return new FastBuffer(bytes.buffer, bytes.byteOffset, bytes.length);
      }
      if (value instanceof ArrayBuffer) {
        var offset = encodingOrOffset || 0;
        return new FastBuffer(value, offset, length === undefined ? value.byteLength - offset : length);
      }
      if (value instanceof Uint8Array) {
        var copy = new FastBuffer(value.length);
        copy.set(value);
        return copy;
      }
      if (value && value.type === "Buffer" && Array.isArray(value.data)) {
        return Buffer.from(value.data);
      }
      if (value && typeof value.length === "number") {
        var out = new FastBuffer(value.length);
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
      var buffer = new FastBuffer(size);
      if (fill !== undefined && fill !== 0) {
        buffer.fill(fill, 0, size, encoding);
      }
      return buffer;
    }
    static allocUnsafe(size) {
      return new FastBuffer(size);
    }
    static allocUnsafeSlow(size) {
      return new FastBuffer(size);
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
  Object.setPrototypeOf(Buffer, Uint8Array);
  Buffer.prototype = FastBuffer.prototype;
  Buffer.prototype.constructor = Buffer;
  for (const name of Object.getOwnPropertyNames(FastBuffer)) {
    if (!(name in Function.prototype) && name !== "prototype") Buffer[name] = FastBuffer[name];
  }
  // What slices are made with.
  Object.defineProperty(Buffer, Symbol.species, { get: () => FastBuffer });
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
    if (nodeProcess && nodeProcess.domain) this.domain = nodeProcess.domain;
  }
  EventEmitter.prototype.addListener = EventEmitter.prototype.on = function (type, listener) {
    var events = listenersOf(this);
    if (events.newListener) this.emit("newListener", type, listener.listener || listener);
    (events[type] = events[type] || []).push(listener);
    return this;
  };
  EventEmitter.prototype.prependListener = function (type, listener) {
    var events = listenersOf(this);
    if (events.newListener) this.emit("newListener", type, listener.listener || listener);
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
          if (listenersOf(this).removeListener) this.emit("removeListener", type, listener);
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
        if (this.domain) return this.domain.emit("error", args[0]);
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
    Transform.call(this);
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
    Transform.call(this);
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
    if (u.protocol !== "file:") {
      throw Object.assign(new TypeError("Expected a file URL"), { code: "ERR_INVALID_URL_SCHEME" });
    }
    if (/%2f/i.test(u.pathname) || (windows && /%5c/i.test(u.pathname))) {
      throw Object.assign(new TypeError("Encoded path separator"), { code: "ERR_INVALID_FILE_URL_PATH" });
    }
    const path = decodeURIComponent(u.pathname);
    if (windows) {
      if (u.hostname) return "\\\\" + u.hostname + path.replace(/\//g, "\\");
      if (!/^\/[a-z]:/i.test(path)) {
        throw Object.assign(new TypeError("Expected an absolute path"), { code: "ERR_INVALID_FILE_URL_PATH" });
      }
      return path.slice(1).replace(/\//g, "\\");
    }
    if (u.hostname) {
      throw Object.assign(new TypeError("Unexpected file host"), { code: "ERR_INVALID_FILE_URL_HOST" });
    }
    return path;
  }

  function pathToFileURL(path) {
    let p = nodePath.resolve(path);
    if (windows) p = p.replace(/\\/g, "/");
    if ((path.endsWith("/") || (windows && path.endsWith("\\"))) && !p.endsWith("/")) p += "/";
    const prefix = windows && p.startsWith("//") ? "file:" : windows ? "file:///" : "file://";
    return new URL(prefix + encodeURI(p).replace(/[?#]/g, encodeURIComponent));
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
    this._rest = [];
  }
  // The bytes that make whole characters: the others wait for what comes next.
  StringDecoder.prototype.write = function (buffer) {
    if (this._decoder) return this._decoder.decode(buffer, { stream: true });
    var unit = { base64: 3, base64url: 3, utf16le: 2 }[this.encoding] || 1;
    var bytes = Buffer.concat([Buffer.from(this._rest), Buffer.from(buffer)]);
    var whole = bytes.length - (bytes.length % unit);
    this._rest = Array.from(bytes.subarray(whole));
    return bytes.toString(this.encoding, 0, whole);
  };
  StringDecoder.prototype.end = function (buffer) {
    var text = buffer ? this.write(buffer) : "";
    if (this._decoder) return text + this._decoder.decode();
    text += Buffer.from(this._rest).toString(this.encoding);
    this._rest = [];
    return text;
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

  // libuv's numbers, which differ between the two systems.
  var errno = windows
    ? { ENOENT: -4058, EACCES: -4092, EPERM: -4048, EEXIST: -4075, ENOTDIR: -4052, EISDIR: -4068, EINVAL: -4071,
        ENOTEMPTY: -4051, EBUSY: -4082, EBADF: -4083, EROFS: -4043, EXDEV: -4037, ENOSPC: -4055, EIO: -4070,
        EMFILE: -4066, ESRCH: -4040 }
    : { ENOENT: -2, EACCES: -13, EPERM: -1, EEXIST: -17, ENOTDIR: -20, EISDIR: -21, EINVAL: -22, ENOTEMPTY: -66,
        EBUSY: -16, EBADF: -9, EROFS: -30, EXDEV: -18, ENOSPC: -28, EIO: -5, EMFILE: -24, ESRCH: -3 };
  function nodeError(code, syscall, path) {
    var names = { 3: "ENOENT", 4: "EACCES", 6: "EACCES", 8: "EISDIR", 9: "ENOTDIR", 10: "EEXIST" };
    var name = typeof code === "string" ? code : names[code] || "EIO";
    var says = {
      ENOENT: "no such file or directory", EACCES: "permission denied", EEXIST: "file already exists",
      EISDIR: "illegal operation on a directory", ENOTDIR: "not a directory", ENOTEMPTY: "directory not empty",
      EINVAL: "invalid argument", EBADF: "bad file descriptor", ENOSPC: "no space left on device",
      EROFS: "read-only file system", EXDEV: "cross-device link not permitted", EBUSY: "resource busy or locked",
      ERR_FS_EISDIR: "Path is a directory", ERR_FS_CP_EEXIST: "Target already exists",
    }[name];
    var error = new Error(name + ": " + (says ? says + ", " : "") + syscall + (path === undefined ? "" : " '" + path + "'"));
    error.code = name;
    error.errno = errno[name] === undefined ? code : errno[name];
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

  // Paths may be file: URLs and buffers too.
  function pathText(path) {
    if (path instanceof URL) return fileURLToPath(path);
    var text = ArrayBuffer.isView(path) ? Buffer.from(path).toString() : String(path);
    // (After process.chdir, which changes the folder of this page and not BAE's.)
    return folder !== BAE.cwd && !nodePath.isAbsolute(text) ? nodePath.resolve(text) : text;
  }

  // What cep.fs has not ("files/<op>"): Node's rules and names for errors.
  function files(op, syscall, path, args) {
    path = pathText(path);
    var result = host("files/" + op, Object.assign({ path: path }, args));
    if (result.err) throw nodeError(result.err, syscall, path);
    return result.data;
  }

  function Stats(about) {
    Object.assign(this, about.unix || { dev: 0, ino: 0, nlink: 1, uid: 0, gid: 0, blksize: 4096, blocks: Math.ceil(about.size / 512) });
    this.rdev = 0;
    this.mode = about.mode;
    this.size = about.size;
    for (const time of ["atime", "mtime", "ctime", "birthtime"]) {
      this[time + "Ms"] = about[time];
      this[time] = new Date(about[time]);
    }
    kinds(this, about.kind);
  }
  function Dirent(name, path, kind) {
    this.name = name;
    this.path = this.parentPath = path;
    kinds(this, kind);
  }
  // isFile() and the like, for Stats and Dirent. They are no properties of what is printed.
  const KIND = Symbol("kind");
  function kinds(entry, kind) {
    Object.defineProperty(entry, KIND, { value: kind });
  }
  for (const type of [Stats, Dirent]) {
    for (const [name, kind] of [["isFile", "file"], ["isDirectory", "dir"], ["isSymbolicLink", "link"], ["isFIFO"],
                                ["isSocket"], ["isBlockDevice"], ["isCharacterDevice"]]) {
      type.prototype[name] = function () { return this[KIND] === kind; };
    }
  }

  function modeOf(mode, otherwise) {
    return typeof mode === "string" ? parseInt(mode, 8) : mode ?? otherwise;
  }
  // Seconds since 1970, of a Date or a number.
  function seconds(time) {
    if (time instanceof Date) return time.getTime() / 1000;
    if (!Number.isFinite(Number(time))) throw nodeError("EINVAL", "utime");
    return Number(time);
  }

  var nodeFs = {
    constants: { F_OK: 0, R_OK: 4, W_OK: 2, X_OK: 1 },
    readFileSync: function (path, options) {
      var encoding = optionsEncoding(options);
      var bytes;
      if (typeof path === "number") {
        var chunks = [], chunk = Buffer.alloc(65536), count;
        while ((count = nodeFs.readSync(path, chunk)) > 0) chunks.push(Buffer.from(chunk.subarray(0, count)));
        bytes = Buffer.concat(chunks);
      } else {
        bytes = Buffer.from(checked(fs("readFile", { path: pathText(path), encoding: "Base64" }), "open", path), "base64");
      }
      return encoding ? bytes.toString(encoding) : bytes;
    },
    writeFileSync: function (path, data, options) {
      var bytes = ArrayBuffer.isView(data) ? Buffer.from(data.buffer, data.byteOffset, data.byteLength)
        : Buffer.from(String(data), optionsEncoding(options) || "utf8");
      if (typeof path === "number") {
        nodeFs.writeSync(path, bytes);
        return;
      }
      if (options && (options.flag || options.mode !== undefined)) {
        var fd = nodeFs.openSync(path, options.flag || "w", options.mode);
        try { nodeFs.writeSync(fd, bytes); }
        finally { nodeFs.closeSync(fd); }
        return;
      }
      checked(fs("writeFile", { path: pathText(path), data: bytes.toString("base64"), encoding: "Base64" }), "open", path);
    },
    appendFileSync: function (path, data, options) {
      if (typeof path === "number") return nodeFs.writeFileSync(path, data, options);
      var fd = nodeFs.openSync(path, options && options.flag || "a", options && options.mode);
      try { nodeFs.writeFileSync(fd, data, options); }
      finally { nodeFs.closeSync(fd); }
    },
    copyFileSync(from, to, mode) {
      files("copyFile", "copyfile", from, { to: pathText(to), exclusive: !!(mode & nodeFs.constants.COPYFILE_EXCL) });
    },
    cpSync(from, to, options = {}) {
      from = pathText(from);
      to = pathText(to);
      var { recursive, force, errorOnExist, filter } = options;
      if (filter && !filter(from, to)) return;
      if (!filter || !nodeFs.statSync(from).isDirectory()) {
        files("cp", "cp", from, { to, recursive, force, errorOnExist });
        return;
      }
      // The page says of each what is copied.
      if (!recursive) throw nodeError("ERR_FS_EISDIR", "cp", from);
      nodeFs.mkdirSync(to, { recursive });
      for (const name of nodeFs.readdirSync(from)) nodeFs.cpSync(nodePath.join(from, name), nodePath.join(to, name), options);
    },
    existsSync(path) {
      try { return host("files/access", { path: pathText(path) }).err === undefined; }
      catch { return false; }
    },
    accessSync(path, mode) { files("access", "access", path, { mode }); },
    statSync: statOf("stat"),
    lstatSync: statOf("lstat"),
    readdirSync(path, options) {
      var folder = pathText(path), recursive = !!options?.recursive;
      var entries = files("readdir", "scandir", folder, { recursive });
      var bytes = (typeof options === "string" ? options : options?.encoding) === "buffer";
      var name = text => bytes ? Buffer.from(text) : text;
      return entries.map(e => options?.withFileTypes
        ? new Dirent(name(e.name), e.parent ? nodePath.join(folder, e.parent) : folder, e.kind)
        : name(e.parent ? e.parent + sep + e.name : e.name));
    },
    mkdirSync(path, options) {
      var recursive = !!options?.recursive;
      return files("mkdir", "mkdir", path, { recursive }) ?? undefined;
    },
    mkdtempSync(prefix) { return files("mkdtemp", "mkdtemp", prefix); },
    rmdirSync(path, options) {
      if (options?.recursive) files("rm", "rmdir", path, { recursive: true });
      else files("rmdir", "rmdir", path);
    },
    rmSync(path, options) {
      files("rm", "rm", path, { recursive: !!options?.recursive, force: !!options?.force });
    },
    unlinkSync(path) {
      checked(fs("deleteFile", { path: pathText(path) }), "unlink", path);
    },
    renameSync(from, to) { files("rename", "rename", from, { to: pathText(to) }); },
    truncateSync(path, length) {
      if (typeof path === "number") return nodeFs.ftruncateSync(path, length);
      files("truncate", "open", path, { length: length || 0 });
    },
    chmodSync(path, mode) { files("chmod", "chmod", path, { mode: modeOf(mode) }); },
    utimesSync(path, atime, mtime) {
      files("utimes", "utime", path, { atime: seconds(atime), mtime: seconds(mtime) });
    },
    realpathSync(path) { return files("realpath", "realpath", nodePath.resolve(pathText(path))); },
    readlinkSync(path) { return files("readlink", "readlink", path); },
    symlinkSync(target, path, type) { files("symlink", "symlink", path, { target: pathText(target), type }); },
    linkSync(target, path) { files("link", "link", path, { target: pathText(target) }); },
  };
  // `throwIfNoEntry: false`: undefined for a path that is not there.
  function statOf(op) {
    return function (path, options) {
      try { return new Stats(files(op, op, path)); }
      catch (error) {
        if (options?.throwIfNoEntry === false && (error.code === "ENOENT" || error.code === "ENOTDIR")) return undefined;
        throw error;
      }
    };
  }
  nodeFs.realpathSync.native = nodeFs.realpathSync;
  // Keep the cursor and access rights on the native File for this page.
  // What the page before left open in this panel, when it had no time to say so: where
  // the system shows pages with Chromium one that goes may not ask anything.
  var asked = {};
  function fresh(kind) {
    if (!asked[kind]) host(kind + "/reset", {});
    asked[kind] = true;
  }
  function descriptor(op, args) {
    fresh("fd");
    var result = host("fd/" + op, args);
    if (result.err) throw nodeError(result.err, op, args.path);
    return result.data;
  }
  function openFlags(flags = "r") {
    if (typeof flags === "number") {
      var c = nodeFs.constants;
      return {
        read: !(flags & c.O_WRONLY), write: !!(flags & (c.O_WRONLY | c.O_RDWR)),
        append: !!(flags & c.O_APPEND), truncate: !!(flags & c.O_TRUNC),
        create: !!(flags & c.O_CREAT), exclusive: !!(flags & c.O_CREAT) && !!(flags & c.O_EXCL),
      };
    }
    if (!/^(rs?|sr|w|wx|xw|a|ax|xa|as|sa)\+?$/.test(flags)) {
      throw Object.assign(new TypeError("Invalid flags: " + flags), { code: "ERR_INVALID_ARG_VALUE" });
    }
    return {
      read: /[r+]/.test(flags), write: /[wa+]/.test(flags), create: /[wa]/.test(flags),
      append: flags.includes("a"), truncate: flags.includes("w"), exclusive: flags.includes("x"),
    };
  }
  function ioRange(buffer, offset = 0, length, position) {
    if (!ArrayBuffer.isView(buffer)) throw new TypeError("Expected an ArrayBuffer view");
    if (offset && typeof offset === "object") ({ offset = 0, length, position } = offset);
    if (length === undefined) length = buffer.byteLength - offset;
    if (![offset, length].every(n => Number.isSafeInteger(n) && n >= 0) || offset + length > buffer.byteLength) {
      throw Object.assign(new RangeError("Invalid offset or length"), { code: "ERR_OUT_OF_RANGE" });
    }
    return { bytes: new FastBuffer(buffer.buffer, buffer.byteOffset + offset, length), position };
  }
  Object.assign(nodeFs, {
    openSync(path, flags, mode) {
      return descriptor("open", { path: nodePath.resolve(pathText(path)), ...openFlags(flags),
        mode: modeOf(mode, 0o666) & ~creationMask });
    },
    closeSync(fd) { descriptor("close", { fd }); },
    fstatSync(fd) { return new Stats(descriptor("stat", { fd })); },
    fsyncSync(fd) { descriptor("sync", { fd }); },
    fdatasyncSync(fd) { descriptor("sync", { fd }); },
    ftruncateSync(fd, length = 0) { descriptor("truncate", { fd, length }); },
    readSync(fd, buffer, offset, length, position) {
      var range = ioRange(buffer, offset, length, position);
      var data = descriptor("read", { fd, length: range.bytes.length, position: range.position });
      var chunk = Buffer.from(data, "base64");
      range.bytes.set(chunk);
      return chunk.length;
    },
    writeSync(fd, buffer, offset, length, position) {
      var range = typeof buffer === "string"
        ? { bytes: Buffer.from(buffer, length), position: offset }
        : ioRange(buffer, offset, length, position);
      return descriptor("write", { fd, data: range.bytes.toString("base64"), position: range.position });
    },
  });
  function readArgs(args) {
    if (ArrayBuffer.isView(args[0])) return args;
    var options = args[0] || {};
    return [options.buffer || Buffer.alloc(16384), options];
  }
  for (const op of ["read", "write"]) {
    nodeFs[op] = function (fd, ...args) {
      var callback = args.pop();
      if (op === "read") args = readArgs(args);
      later(() => nodeFs[op + "Sync"](fd, ...args), (err, n) => callback(err, n, args[0]));
    };
  }
  class Dir {
    constructor(path) {
      this.path = pathText(path);
      this.entries = nodeFs.readdirSync(path, { withFileTypes: true });
    }
    readSync() { return this.entries.shift() || null; }
    async read() { return this.readSync(); }
    closeSync() {}
    async close() {}
    async *[Symbol.asyncIterator]() { for (var entry; (entry = this.readSync());) yield entry; }
  }
  nodeFs.opendirSync = path => new Dir(path);
  class FileHandle {
    constructor(fd) { this.fd = fd; }
    async close() {
      if (this.fd === -1) return;
      nodeFs.closeSync(this.fd);
      this.fd = -1;
    }
    async read(...args) {
      args = readArgs(args);
      return { bytesRead: nodeFs.readSync(this.fd, ...args), buffer: args[0] };
    }
    async write(...args) {
      return { bytesWritten: nodeFs.writeSync(this.fd, ...args), buffer: args[0] };
    }
    async stat() { return nodeFs.fstatSync(this.fd); }
    async sync() { nodeFs.fsyncSync(this.fd); }
    async datasync() { nodeFs.fdatasyncSync(this.fd); }
    async truncate(length) { nodeFs.ftruncateSync(this.fd, length); }
    async readFile(options) { return nodeFs.readFileSync(this.fd, options); }
    async writeFile(data, options) { nodeFs.writeFileSync(this.fd, data, options); }
    async appendFile(data, options) { nodeFs.appendFileSync(this.fd, data, options); }
  }
  var fsNames = ["readFile", "writeFile", "appendFile", "copyFile", "cp", "access", "stat", "lstat", "readdir", "mkdir", "mkdtemp",
    "rmdir", "rm", "unlink", "rename", "truncate", "chmod", "utimes", "realpath", "readlink", "symlink", "link"];
  // The callback forms run the synchronous ones and answer on a later turn.
  fsNames.concat(["opendir", "open", "close", "fstat", "fsync", "fdatasync", "ftruncate"]).forEach(function (name) {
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
  // Looks again and again: a page has no notices of the system's.
  var watched = new Map();
  nodeFs.watchFile = function (path, options, listener) {
    if (typeof options === "function") listener = options, options = {};
    var none = { kind: "none", size: 0, mode: 0, atime: 0, mtime: 0, ctime: 0, birthtime: 0 };
    var look = () => nodeFs.statSync(path, { throwIfNoEntry: false }) || new Stats(none);
    var before = look(), key = pathText(path);
    var timer = setInterval(function () {
      var now = look();
      if (now.mtimeMs === before.mtimeMs && now.size === before.size && now.ino === before.ino) return;
      var last = before;
      before = now;
      listener(now, last);
    }, options.interval || 5007);
    watched.set(key, (watched.get(key) || []).concat({ timer, listener }));
  };
  nodeFs.unwatchFile = function (path, listener) {
    var key = pathText(path);
    var left = (watched.get(key) || []).filter(function (one) {
      if (listener && one.listener !== listener) return true;
      clearInterval(one.timer);
      return false;
    });
    if (left.length) watched.set(key, left);
    else watched.delete(key);
  };
  nodeFs.watch = function (path, options, listener) {
    if (typeof options === "function") listener = options, options = {};
    if (typeof options === "string") options = {};
    options = options || {};
    var watcher = new EventEmitter(), file = !nodeFs.statSync(path).isDirectory();
    if (listener) watcher.on("change", listener);
    // What is there: when it was changed, by its name.
    var look = function () {
      var there = new Map();
      try {
        if (file) there.set(nodePath.basename(pathText(path)), nodeFs.statSync(path));
        else for (const name of nodeFs.readdirSync(path, { recursive: options.recursive })) {
          var about = nodeFs.lstatSync(nodePath.join(pathText(path), name), { throwIfNoEntry: false });
          if (about) there.set(name, about);
        }
      } catch (error) {
        if (error.code !== "ENOENT") throw error;
      }
      return new Map([...there].map(([name, about]) => [name, about.mtimeMs + " " + about.size]));
    };
    var before = look();
    var timer = setInterval(function () {
      var now = look(), last = before;
      before = now;
      for (const name of new Set([...last.keys(), ...now.keys()])) {
        if (last.get(name) === now.get(name)) continue;
        watcher.emit("change", last.has(name) && now.has(name) ? "change" : "rename", name);
      }
    }, 1000);
    watcher.close = function () {
      clearInterval(timer);
      queueMicrotask(() => watcher.emit("close"));
    };
    watcher.ref = watcher.unref = () => watcher;
    return watcher;
  };
  nodeFs.exists = function (path, callback) {
    setTimeout(function () {
      callback(nodeFs.existsSync(path));
    }, 0);
  };
  nodeFs.promises = {
    constants: nodeFs.constants,
    open: async (...args) => new FileHandle(nodeFs.openSync(...args)),
    opendir: async path => new Dir(path),
  };
  Object.assign(nodeFs, { Stats, Dirent, Dir, F_OK: 0, R_OK: 4, W_OK: 2, X_OK: 1 });
  fsNames.forEach(function (name) {
    nodeFs.promises[name] = function () {
      var args = arguments;
      return new Promise(function (resolve) {
        if (args[0] instanceof FileHandle) args[0] = args[0].fd;
        resolve(nodeFs[name + "Sync"].apply(null, args));
      });
    };
  });

  // ---- path ----

  // Choose the syntax at import time, independent of the machine running
  // the panel. A drive or UNC share is a device, not a removable directory.
  function pathModule(win) {
    const slash = win ? "\\" : "/";
    const separators = win ? /[\\/]+/ : /\/+/;
    const trailing = win ? /[\\/]+$/ : /\/+$/;
    const canonical = path => win ? path.replace(/\//g, "\\") : path;
    const equal = (a, b) => win ? a.toLowerCase() === b.toLowerCase() : a === b;
    function splitRoot(path) {
      const device = win ? /^(?:[a-z]:|[\\/]{2}[^\\/]+[\\/]+[^\\/]+)/i.exec(path)?.[0] || "" : "";
      const separator = path[device.length] === "/" || (win && path[device.length] === "\\");
      const root = path.slice(0, device.length + Number(separator));
      return { device, root, absolute: separator || device.length > 2, tail: path.slice(root.length) };
    }
    function collapse(device, absolute, tail, keepSlash) {
      const parts = [];
      for (const part of tail.split(separators)) {
        if (part === "..") {
          if (parts.length && parts[parts.length - 1] !== "..") parts.pop();
          else if (!absolute) parts.push(part);
        } else if (part && part !== ".") parts.push(part);
      }
      const prefix = canonical(device) + (absolute ? slash : "");
      const name = parts.join(slash) || (absolute ? "" : ".");
      return prefix + name + (keepSlash && name && trailing.test(tail) ? slash : "");
    }
    function normalize(path) {
      const { device, absolute, tail } = splitRoot(path);
      return collapse(device, absolute, tail, true);
    }
    function resolve(...args) {
      let cwd = folder;
      if (!win && windows) cwd = cwd.replace(/\\/g, "/").replace(/^[a-z]:/i, "");
      let device = "", absolute = false, tail = "";
      for (let i = args.length - 1; i >= -1; --i) {
        const path = i < 0 ? cwd : args[i];
        if (!path) continue;
        const entry = splitRoot(path);
        if (entry.device && device && !equal(canonical(device), canonical(entry.device))) continue;
        if (!device) device = entry.device;
        if (!absolute) {
          tail = entry.tail + slash + tail;
          absolute = entry.absolute;
        }
        if (absolute && (!win || device)) break;
      }
      return collapse(device, true, tail, false);
    }
    function relative(from, to) {
      const dest = resolve(to);
      const a = splitRoot(resolve(from)), b = splitRoot(dest);
      if (!equal(a.device, b.device)) return dest;
      const left = a.tail.split(slash).filter(Boolean), right = b.tail.split(slash).filter(Boolean);
      let same = 0;
      while (same < left.length && same < right.length && equal(left[same], right[same])) same++;
      return left.slice(same).map(() => "..").concat(right.slice(same)).join(slash);
    }
    function parse(path) {
      const { root, tail } = splitRoot(path);
      const rest = tail.replace(trailing, "");
      const index = canonical(rest).lastIndexOf(slash);
      const dir = root + (index < 0 ? "" : rest.slice(0, index));
      const base = rest.slice(index + 1);
      const dot = base.lastIndexOf(".");
      const ext = dot > 0 && base !== ".." ? base.slice(dot) : "";
      return { root, dir, base, ext, name: base.slice(0, base.length - ext.length) };
    }
    return {
      sep: slash,
      delimiter: win ? ";" : ":",
      isAbsolute: path => splitRoot(path).absolute,
      normalize, resolve, relative, parse,
      join(...parts) {
        const names = parts.filter(Boolean);
        let path = names.join(slash);
        // Joining a root with a name must not accidentally create a UNC host.
        if (win && !/^[\\/]{2}[^\\/]/.test(names[0])) path = path.replace(/^[\\/]+/, slash);
        return normalize(path);
      },
      dirname: path => parse(path).dir || ".",
      basename(path, ext) {
        const base = (win ? path.replace(/^[a-z]:/i, "") : path).replace(trailing, "").split(separators).pop();
        return ext && base.endsWith(ext) ? base.slice(0, -ext.length) : base;
      },
      extname: path => parse(path).ext,
      format(o) {
        const base = o.base || (o.name || "") + (o.ext || "");
        const dir = o.dir || o.root || "";
        return dir + (dir && dir !== o.root ? slash : "") + base;
      },
      toNamespacedPath(path) {
        if (!win || typeof path !== "string" || !path) return path;
        const full = resolve(path);
        if (/^\\\\[^?.]/.test(full)) return "\\\\?\\UNC\\" + full.slice(2);
        if (/^[a-z]:\\/i.test(full)) return "\\\\?\\" + full;
        return path;
      },
    };
  }
  var win32 = pathModule(true), posix = pathModule(false);
  win32.posix = posix.posix = posix;
  win32.win32 = posix.win32 = win32;
  var nodePath = windows ? win32 : posix;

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

  // ---- process ----

  var startedAt = performance.now();
  var environment = null;
  // Never change BAE's process-wide umask on behalf of a WebView.
  var creationMask = windows ? 0 : 0o22;
  var nodeProcess = new EventEmitter();
  Object.assign(nodeProcess, {
    title: "BAE",
    umask: function (mask) {
      var previous = creationMask;
      if (mask !== undefined) {
        if (typeof mask === "string" && /^[0-7]+$/.test(mask)) mask = parseInt(mask, 8);
        if (!Number.isInteger(mask) || mask < 0 || mask > 0xffffffff) {
          throw Object.assign(new TypeError("Invalid mode"), { code: "ERR_INVALID_ARG_VALUE" });
        }
        creationMask = mask & 0o777;
      }
      return previous;
    },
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
      return folder;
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
  // On Windows `process.env.ComSpec` and `process.env.COMSPEC` are the same.
  function anyCase(variables) {
    const name = (all, asked) => {
      if (typeof asked !== "string" || asked in all) return asked;
      const upper = asked.toUpperCase();
      return Object.keys(all).find(key => key.toUpperCase() === upper) || asked;
    };
    return new Proxy(variables, {
      get: (all, asked) => all[name(all, asked)],
      has: (all, asked) => name(all, asked) in all,
      set(all, asked, value) { all[name(all, asked)] = String(value); return true; },
      deleteProperty: (all, asked) => delete all[name(all, asked)],
      getOwnPropertyDescriptor: (all, asked) => Object.getOwnPropertyDescriptor(all, name(all, asked)),
    });
  }
  // AE's pages see AE's environment; BAE's see BAE's (read when first used).
  Object.defineProperty(nodeProcess, "env", {
    enumerable: true,
    get: function () {
      if (!environment) {
        var result = host("util/env", {});
        environment = result.err === 0 ? result.data : {};
        if (windows) environment = anyCase(environment);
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
      pipes.delete(dest);
      source.off("data", data);
      source.off("end", end);
      source.off("close", cleanup);
      dest.off("drain", drain);
      dest.off("close", cleanup);
    }
    var pipes = (source._pipes = source._pipes || new Map());
    pipes.set(dest, cleanup);
    source.on("data", data);
    source.on("end", end);
    source.on("close", cleanup);
    dest.on("drain", drain);
    dest.on("close", cleanup);
    dest.emit("pipe", source);
    return dest;
  };
  Stream.prototype.unpipe = function (dest) {
    for (const [to, cleanup] of [...(this._pipes || [])]) {
      if (dest && to !== dest) continue;
      cleanup();
      to.emit("unpipe", this);
    }
    if (this.pause && !(this._pipes && this._pipes.size)) this.pause();
    return this;
  };
  Stream.prototype.destroyed = false;

  // What a page calls and BAE has not is named in BAE's log, also when the page
  // keeps the error to itself.
  function missing(name) {
    if (window.__bae_cep && window.__bae_cep.missing) window.__bae_cep.missing(name);
    var error = new Error("The " + name + " method is not implemented");
    error.code = "ERR_METHOD_NOT_IMPLEMENTED";
    return error;
  }
  // `names` of Node's `module` that `api` does not have: they say so when called.
  function lacks(module, api, names) {
    names.split(" ").forEach(function (name) {
      if (name in api) return;
      api[name] = function () { throw missing(module + "." + name); };
    });
    return api;
  }

  // Node wrappers and transpilers inspect exports before deciding whether
  // to call them. Preserve identity, including for detached methods.
  function core(name, exports) {
    var methods = new Map();
    return new Proxy(exports || Object.create(null), {
      get: function (target, key, receiver) {
        if (typeof key === "symbol" || ["__esModule", "default", "then", "toJSON"].includes(key)) {
          return undefined;
        }
        if (key in target) return Reflect.get(target, key, receiver);
        if (!methods.has(key)) {
          methods.set(key, function () {
            throw missing(name + "." + key);
          });
        }
        return methods.get(key);
      },
    });
  }

  // Byte streams for panel packages. Queued writes let a transform
  // finish asynchronously before the next chunk or the final flush.
  function Readable(options) {
    if (!(this instanceof Readable)) return new Readable(options);
    Stream.call(this);
    this.readable = true;
    this._chunks = [];
    this._flowing = false;
    this._objectMode = !!(options && options.objectMode);
    if (options && options.read) this._read = options.read;
  }
  nodeUtil.inherits(Readable, Stream);
  Readable.prototype.setEncoding = function (encoding) {
    this._decoder = new StringDecoder(encoding);
    return this;
  };
  Readable.prototype.push = function (chunk, encoding) {
    if (chunk === null) {
      var rest = this._decoder && this._decoder.end();
      if (rest) this._chunks.push(rest);
      this._chunks.push(null);
    } else if (this._objectMode) {
      this._chunks.push(chunk);
    } else {
      var bytes = Buffer.isBuffer(chunk) ? chunk : Buffer.from(chunk, encoding);
      var value = this._decoder ? this._decoder.write(bytes) : bytes;
      if (value.length) this._chunks.push(value);
    }
    this._drain();
    if (!this._flowing && this.listenerCount("readable")) this._tell();
    return this._flowing;
  };
  Readable.prototype.unshift = function (chunk) {
    this._chunks.unshift(chunk);
    this._drain();
  };
  Readable.prototype._tell = function () {
    queueMicrotask(() => { if (this._chunks.length) this.emit("readable"); });
  };
  Readable.prototype._ended = function () {
    this.readable = false;
    this.readableEnded = true;
    this.emit("end");
  };
  // What is there, or `size` bytes of it; null: nothing yet, or no more.
  Readable.prototype.read = function (size) {
    if (!this._chunks.length && this.readable && this._read) this._read(16384);
    var chunks = this._chunks;
    if (!chunks.length) return null;
    if (chunks[0] === null) {
      chunks.shift();
      queueMicrotask(() => this._ended());
      return null;
    }
    if (this._objectMode) return chunks.shift();
    var last = chunks[chunks.length - 1] === null;
    var parts = last ? chunks.slice(0, -1) : chunks;
    var all = typeof parts[0] === "string" ? parts.join("") : Buffer.concat(parts);
    if (size > all.length && !last) return null;
    var rest = size < all.length ? [all.slice(size)] : [];
    this._chunks = last ? rest.concat(null) : rest;
    if (last && !rest.length) this._tell();
    return rest.length ? all.slice(0, size) : all;
  };
  Readable.prototype.isPaused = function () { return !this._flowing; };
  Readable.prototype[Symbol.asyncIterator] = async function* () {
    var ready = [], error, wake = () => {}, done = !!this.readableEnded;
    var data = chunk => { ready.push(chunk); this.pause(); wake(); };
    var end = () => { done = true; wake(); };
    var fail = reason => { error = reason; end(); };
    this.on("data", data).on("end", end).on("close", end).on("error", fail);
    try {
      while (true) {
        while (ready.length) yield ready.shift();
        if (error) throw error;
        if (done) return;
        var next = new Promise(resolve => { wake = resolve; });
        this.resume();
        if (!ready.length && !done) await next;
      }
    } finally {
      this.off("data", data).off("end", end).off("close", end).off("error", fail);
      if (!done) this.destroy();
    }
  };
  Readable.prototype._drain = function () {
    while (this._flowing && this._chunks.length) {
      var chunk = this._chunks.shift();
      if (chunk === null) return this._ended();
      this.emit("data", chunk);
    }
  };
  Readable.prototype.pause = function () { this._flowing = false; return this; };
  Readable.prototype.resume = function () {
    this._flowing = true;
    this._drain();
    if (this.readable && !this._chunks.length && this._read) this._read(16384);
    return this;
  };
  Readable.prototype.on = Readable.prototype.addListener = function (type, listener) {
    Stream.prototype.on.call(this, type, listener);
    if (type === "data") queueMicrotask(() => this.resume());
    if (type === "readable") queueMicrotask(() => {
      if (!this._chunks.length && this.readable && this._read) this._read(16384);
      if (this._chunks.length) this.emit("readable");
    });
    return this;
  };
  Readable.from = function (iterable, options) {
    var stream = new Readable(Object.assign({ objectMode: true }, options));
    queueMicrotask(function () {
      if (typeof iterable === "string" || Buffer.isBuffer(iterable)) stream.push(iterable);
      else for (var chunk of iterable) stream.push(chunk);
      stream.push(null);
    });
    return stream;
  };
  Stream.prototype.destroy = function (error) {
    if (this.destroyed) return this;
    this.destroyed = true;
    this.readable = this.writable = false;
    if (error) this.emit("error", error);
    this.emit("close");
    return this;
  };
  function Writable(options) {
    if (!(this instanceof Writable || this instanceof Duplex)) return new Writable(options);
    if (!(this instanceof Duplex)) Stream.call(this);
    this.writable = true;
    this._writes = [];
    this._objectMode = !!(options && options.objectMode);
    if (options && options.write) this._write = options.write;
    if (options && options.final) this._final = options.final;
  }
  nodeUtil.inherits(Writable, Stream);
  Writable.prototype.write = function (chunk, encoding, callback) {
    if (typeof encoding === "function") { callback = encoding; encoding = undefined; }
    if (this.writableEnded) throw Object.assign(new Error("write after end"), { code: "ERR_STREAM_WRITE_AFTER_END" });
    if (!this._objectMode && !Buffer.isBuffer(chunk)) chunk = Buffer.from(chunk, encoding);
    this._writes.push({ chunk, callback });
    if (this._writes.length === 1) this._nextWrite();
    return true;
  };
  Writable.prototype._nextWrite = function () {
    var item = this._writes[0];
    if (item) {
      this._write(item.chunk, "buffer", (err) => {
        if (item.callback) item.callback(err);
        this._writes.shift();
        if (err) this.destroy(err);
        else this._nextWrite();
      });
    } else if (this.writableEnded) {
      var finish = (err) => {
        if (err) return this.destroy(err);
        this.writable = false;
        this.writableFinished = true;
        this.emit("finish");
      };
      if (this._final) this._final(finish);
      else finish();
    }
  };
  Writable.prototype.end = function (chunk, encoding, callback) {
    if (typeof chunk === "function") { callback = chunk; chunk = undefined; }
    if (typeof encoding === "function") { callback = encoding; encoding = undefined; }
    if (callback) this.once("finish", callback);
    if (chunk !== undefined && chunk !== null) this.write(chunk, encoding);
    this.writableEnded = true;
    if (!this._writes.length) this._nextWrite();
    return this;
  };
  // (Nothing is held back: there is no need to gather what is written.)
  Writable.prototype.cork = Writable.prototype.uncork = function () {};
  Writable.prototype.setDefaultEncoding = function () { return this; };
  Writable.prototype.destroySoon = Writable.prototype.end;
  // How full they are, as it is asked.
  const sizes = {
    readableFlowing: s => s._flowing, readableObjectMode: s => !!s._objectMode, readableHighWaterMark: () => 16384,
    readableLength: s => (s._chunks || []).reduce((n, c) => n + (c === null ? 0 : s._objectMode ? 1 : c.length), 0),
    writableObjectMode: s => !!s._objectMode, writableHighWaterMark: () => 16384, writableNeedDrain: () => false,
    writableLength: s => (s._writes || []).reduce((n, w) => n + (s._objectMode ? 1 : w.chunk.length), 0),
  };
  for (const name in sizes) Object.defineProperty(Stream.prototype, name, { get() { return sizes[name](this); } });
  function Duplex(options) {
    if (!(this instanceof Duplex)) return new Duplex(options);
    Readable.call(this, options);
    Writable.call(this, options);
  }
  nodeUtil.inherits(Duplex, Readable);
  Object.assign(Duplex.prototype, Writable.prototype);
  function Transform(options) {
    if (!(this instanceof Transform)) return new Transform(options);
    Duplex.call(this, options);
    if (options && options.transform) this._transform = options.transform;
    if (options && options.flush) this._flush = options.flush;
  }
  nodeUtil.inherits(Transform, Duplex);
  Transform.prototype._write = function (chunk, encoding, next) {
    this._transform(chunk, encoding, (error, data) => {
      if (!error && data != null) this.push(data);
      next(error);
    });
  };
  Transform.prototype._final = function (next) {
    var done = (error, data) => {
      if (!error && data != null) this.push(data);
      if (!error) this.push(null);
      next(error);
    };
    if (this._flush) this._flush(done);
    else done();
  };
  function PassThrough(options) {
    if (!(this instanceof PassThrough)) return new PassThrough(options);
    Transform.call(this, options);
  }
  nodeUtil.inherits(PassThrough, Transform);
  PassThrough.prototype._transform = function (chunk, encoding, next) { next(null, chunk); };
  Object.assign(Stream, { Readable, Writable, Duplex, Transform, PassThrough });
  // A file is piped into a digest, which comes out at the end.
  for (const kind of [Hash, Hmac]) {
    Object.setPrototypeOf(kind.prototype, Transform.prototype);
    kind.prototype._transform = function (chunk, encoding, next) { this.update(chunk); next(); };
    kind.prototype._flush = function (next) { next(null, this.digest()); };
  }

  function finished(stream, options, callback) {
    if (typeof options === "function") { callback = options; options = {}; }
    var read = options.readable !== false && !!stream.readable;
    var write = options.writable !== false && !!stream.writable;
    function cleanup() {
      stream.off("end", end).off("finish", finish).off("error", done).off("close", close);
      callback = null;
    }
    function done(error) {
      if (!callback) return;
      var cb = callback;
      cleanup();
      cb(error);
    }
    function end() { read = false; if (!write) done(); }
    function finish() { write = false; if (!read) done(); }
    function close() {
      done(read || write ? Object.assign(new Error("Premature close"), { code: "ERR_STREAM_PREMATURE_CLOSE" }) : undefined);
    }
    stream.on("end", end).on("finish", finish).on("error", done).on("close", close);
    if (!read && !write || stream.destroyed) queueMicrotask(close);
    return cleanup;
  }
  function pipeline(...streams) {
    var callback = streams.pop();
    if (Array.isArray(streams[0])) streams = streams[0];
    if (streams.length < 2 || typeof callback !== "function") throw new TypeError("Expected streams and a callback");
    var last = streams.length - 1, pending = streams.length;
    var cleanups = streams.map((stream, i) =>
      finished(stream, { readable: i !== last, writable: i !== 0 }, function (error) {
        if (!error && --pending) return;
        cleanups.forEach(cleanup => cleanup());
        if (error) streams.forEach(s => s.destroy());
        callback(error);
      }));
    return streams.reduce((from, to) => from.pipe(to));
  }
  var streamPromises = {
    finished: (stream, options = {}) => new Promise((resolve, reject) =>
      finished(stream, options, err => err ? reject(err) : resolve())),
    pipeline: (...streams) => new Promise((resolve, reject) =>
      pipeline(...streams, err => err ? reject(err) : resolve())),
  };
  async function consume(stream) {
    var chunks = [];
    if (stream[Symbol.asyncIterator]) {
      for await (var chunk of stream) chunks.push(Buffer.from(chunk));
    } else {
      var data = chunk => chunks.push(Buffer.from(chunk));
      stream.on("data", data);
      try { await streamPromises.finished(stream, { writable: false }); }
      finally { stream.off("data", data); }
    }
    return Buffer.concat(chunks);
  }
  var consumers = {
    buffer: consume,
    arrayBuffer: async stream => (await consume(stream)).buffer,
    text: async stream => new TextDecoder().decode(await consume(stream)),
    json: async stream => JSON.parse(await consumers.text(stream)),
    blob: async stream => new Blob([await consume(stream)]),
  };
  Object.assign(Stream, { pipeline, finished });

  function fileStream(stream, path, options, flags, done) {
    stream.path = path;
    stream.fd = options.fd ?? null;
    stream.pending = stream.fd === null;
    stream.autoClose = options.autoClose !== false;
    stream.close = function (cb) {
      if (cb) stream.once("close", cb);
      stream.destroy();
    };
    stream.destroy = function (error) {
      if (stream.destroyed) return stream;
      if (stream.fd !== null) {
        try { nodeFs.closeSync(stream.fd); }
        catch (err) { error = error || err; }
        stream.fd = null;
      }
      return Stream.prototype.destroy.call(stream, error);
    };
    stream.once(done, () => { if (stream.autoClose) queueMicrotask(() => stream.destroy()); });
    if (stream.pending) queueMicrotask(function () {
      if (stream.destroyed) return;
      try { stream.fd = nodeFs.openSync(path, options.flags || flags, options.mode); }
      catch (err) { stream.destroy(err); return; }
      stream.pending = false;
      stream.emit("open", stream.fd);
      stream.emit("ready");
    });
  }
  function ReadStream(path, options = {}) {
    if (!(this instanceof ReadStream)) return new ReadStream(path, options);
    Readable.call(this);
    fileStream(this, path, options, "r", "end");
    this.bytesRead = 0;
    if (typeof options === "string" || options.encoding) this.setEncoding(optionsEncoding(options));
    var pos = options.start ?? (options.end === undefined ? null : 0);
    var busy = false;
    this._read = () => {
      if (this.destroyed || busy || this.pending) return;
      var length = Math.min(options.highWaterMark || 65536, (options.end ?? Infinity) - pos + 1);
      if (length <= 0) return this.push(null);
      busy = true;
      nodeFs.read(this.fd, Buffer.alloc(length), 0, length, pos, (error, n, buffer) => {
        busy = false;
        if (this.destroyed) return;
        if (error) return this.destroy(error);
        if (!n) return this.push(null);
        this.bytesRead += n;
        if (pos !== null) pos += n;
        if (this.push(buffer.subarray(0, n))) this._read();
      });
    };
    this.once("ready", () => { if (this._flowing) this._read(); });
  }
  nodeUtil.inherits(ReadStream, Readable);
  function WriteStream(path, options = {}) {
    if (!(this instanceof WriteStream)) return new WriteStream(path, options);
    Writable.call(this);
    fileStream(this, path, options, "w", "finish");
    this.bytesWritten = 0;
    var pos = options.start ?? null;
    this._write = (chunk, _, next) => {
      if (this.pending) return this.once("ready", () => this._write(chunk, _, next));
      nodeFs.write(this.fd, chunk, 0, chunk.length, pos, (err, count) => {
        if (!err) {
          this.bytesWritten += count;
          if (pos !== null) pos += count;
        }
        next(err);
      });
    };
    this._final = next => { if (this.pending) this.once("ready", next); else next(); };
  }
  nodeUtil.inherits(WriteStream, Writable);
  Object.assign(nodeFs, { ReadStream, WriteStream, createReadStream: ReadStream, createWriteStream: WriteStream });

  function later(fn, callback) {
    queueMicrotask(function () {
      var value;
      try { value = fn(); }
      catch (error) { callback(error); return; }
      callback(null, value);
    });
  }

  // zlib codecs run in Rust. A transform buffers its input until end(),
  // so it emits one complete compressed stream, not one per write().
  var zlib = { constants: {
    Z_NO_FLUSH: 0, Z_PARTIAL_FLUSH: 1, Z_SYNC_FLUSH: 2, Z_FULL_FLUSH: 3, Z_FINISH: 4, Z_BLOCK: 5,
    Z_OK: 0, Z_STREAM_END: 1, Z_DATA_ERROR: -3, Z_DEFAULT_COMPRESSION: -1,
    Z_NO_COMPRESSION: 0, Z_BEST_SPEED: 1, Z_BEST_COMPRESSION: 9, Z_DEFAULT_STRATEGY: 0,
  } };
  Object.assign(zlib, zlib.constants);
  ["deflate", "inflate", "deflateRaw", "inflateRaw", "gzip", "gunzip", "unzip"].forEach(function (op) {
    function sync(input, options) {
      var data = Buffer.from(input).toString("base64");
      var result = host("util/zlib", {
        op, data, level: options && options.level, maxOutputLength: options && options.maxOutputLength,
      });
      if (result.err) throw Object.assign(new Error(op + ": " + result.err), { code: result.err });
      return Buffer.from(result.data, "base64");
    }
    function Codec(options) {
      if (!(this instanceof Codec)) return new Codec(options);
      Transform.call(this, options);
      this._input = [];
      this._options = options;
    }
    nodeUtil.inherits(Codec, Transform);
    Codec.prototype._transform = function (chunk, encoding, next) {
      this._input.push(chunk);
      next();
    };
    Codec.prototype._flush = function (next) {
      var input = Buffer.concat(this._input);
      this._input.length = 0;
      later(() => sync(input, this._options), next);
    };
    Codec.prototype.close = function () { this.destroy(); };
    var name = op[0].toUpperCase() + op.slice(1);
    zlib[name] = Codec;
    zlib["create" + name] = (options) => new Codec(options);
    zlib[op + "Sync"] = sync;
    zlib[op] = function (input, options, callback) {
      if (typeof options === "function") { callback = options; options = undefined; }
      later(() => sync(input, options), callback);
    };
  });

  // Local TCP sockets. Bytes travel as base64; events use the same page
  // outbox as child_process. Only the owning WebView can use its handles.
  var endpoints = new Map();
  function socketError(op, code) {
    return Object.assign(new Error(op + " " + code), { code, syscall: op });
  }
  function tcp(op, args) {
    fresh("net");
    var result = host("net/" + op, args);
    if (result.err) throw socketError(op, result.err);
    return result;
  }
  function endpointOptions(port, host) {
    if (typeof port === "object") return { port: Number(port.port), host: port.host };
    return { port: Number(port), host: typeof host === "string" ? host : undefined };
  }
  function Server(options, listener) {
    if (!(this instanceof Server)) return new Server(options, listener);
    EventEmitter.call(this);
    if (typeof options === "function") listener = options;
    if (listener) this.on("connection", listener);
    this.listening = false;
  }
  nodeUtil.inherits(Server, EventEmitter);
  Server.prototype.listen = function (port, host) {
    if (this.listening) throw socketError("listen", "ERR_SERVER_ALREADY_LISTEN");
    var callback = arguments[arguments.length - 1];
    if (typeof callback === "function") this.once("listening", callback);
    var info;
    try { info = tcp("listen", endpointOptions(port, host)); }
    catch (error) { queueMicrotask(() => this.emit("error", error)); return this; }
    this._info = info;
    endpoints.set(info.id, this);
    this.listening = true;
    queueMicrotask(() => { if (this.listening) this.emit("listening"); });
    return this;
  };
  Server.prototype.address = function () { return this.listening ? this._info.local : null; };
  Server.prototype.close = function (callback) {
    if (callback) this.once("close", callback);
    if (this.listening) {
      this.listening = false;
      endpoints.delete(this._info.id);
      tcp("close", { id: this._info.id });
    }
    queueMicrotask(() => this.emit("close"));
    return this;
  };
  function Socket() {
    if (!(this instanceof Socket)) return new Socket();
    Duplex.call(this);
    this.connecting = false;
    this.on("end", () => { if (!this.writableEnded) this.end(); this.destroy(); });
  }
  nodeUtil.inherits(Socket, Duplex);
  Socket.prototype._attach = function (info) {
    this._info = info;
    this.remoteAddress = info.peer.address;
    this.remotePort = info.peer.port;
    this.remoteFamily = info.peer.family;
    this.localAddress = info.local.address;
    this.localPort = info.local.port;
    endpoints.set(info.id, this);
    if (this._flowing) this._read();
  };
  Socket.prototype._read = function () {
    if (this._info && !this._reading) {
      this._reading = true;
      tcp("read", { id: this._info.id });
    }
  };
  Socket.prototype.connect = function (port, host) {
    var callback = arguments[arguments.length - 1];
    if (typeof callback === "function") this.once("connect", callback);
    this.connecting = true;
    queueMicrotask(() => {
      if (this.destroyed) return;
      this.connecting = false;
      try { this._attach(tcp("connect", endpointOptions(port, host))); }
      catch (error) { this.destroy(error); return; }
      this.emit("connect");
      this.emit("ready");
    });
    return this;
  };
  Socket.prototype.address = function () { return this._info ? this._info.local : {}; };
  Socket.prototype.setNoDelay = function (value) {
    if (this._info) tcp("noDelay", { id: this._info.id, value: value !== false });
    return this;
  };
  Socket.prototype._write = function (chunk, encoding, next) {
    if (this.connecting) { this.once("connect", () => this._write(chunk, encoding, next)); return; }
    if (!this._info) return next(socketError("write", "ERR_SOCKET_CLOSED"));
    try { tcp("write", { id: this._info.id, data: chunk.toString("base64") }); }
    catch (error) { next(error); return; }
    next();
  };
  Socket.prototype._final = function (next) {
    if (this.connecting) { this.once("connect", () => this._final(next)); return; }
    if (this._info) tcp("end", { id: this._info.id });
    next();
  };
  Socket.prototype.destroy = function (error) {
    if (this._info) {
      endpoints.delete(this._info.id);
      tcp("close", { id: this._info.id });
      this._info = null;
    }
    return Stream.prototype.destroy.call(this, error);
  };
  window.__baeSocket = function (event) {
    var endpoint = endpoints.get(event.id);
    if (!endpoint) {
      if (event.socket) tcp("close", { id: event.socket.id });
      return;
    }
    if (event.error) {
      var error = socketError("read", event.error.err);
      if (endpoint instanceof Socket) endpoint.destroy(error);
      else endpoint.emit("error", error);
    } else if (event.socket) {
      var socket = new Socket();
      socket._attach(event.socket);
      endpoint.emit("connection", socket);
    } else if (event.end) {
      endpoint.push(null);
    } else {
      endpoint._reading = false;
      if (endpoint.push(Buffer.from(event.data, "base64"))) endpoint._read();
    }
  };
  if (window.addEventListener) window.addEventListener("pagehide", function () {
    try {
      if (endpoints.size) tcp("reset", {});
      endpoints.clear();
      if (asked.fd) descriptor("reset", {});
    } catch (error) {}
  });
  function isIPv4(s) {
    return typeof s === "string" && s.split(".").length === 4 &&
      s.split(".").every(part => /^(0|[1-9]\d{0,2})$/.test(part) && Number(part) < 256);
  }
  function isIPv6(s) {
    if (typeof s !== "string" || !s.includes(":") || !/^[\da-f:.]+$/i.test(s)) return false;
    try { return new URL("http://[" + s + "]/").hostname.startsWith("["); }
    catch (_) { return false; }
  }
  function connect() { return Socket.prototype.connect.apply(new Socket(), arguments); }
  var net = { Socket, Server, connect, createConnection: connect, createServer: Server, isIPv4, isIPv6,
    isIP: (s) => isIPv4(s) ? 4 : isIPv6(s) ? 6 : 0 };
  function lookup(hostname, options, callback) {
    if (typeof options === "function") { callback = options; options = {}; }
    var family = typeof options === "number" ? options : options && options.family;
    queueMicrotask(function () {
      var response = host("net/lookup", { host: hostname });
      var addresses = (response.data || []).filter(a => !family || family === a.family);
      if (!addresses.length) callback(socketError("getaddrinfo", response.err || "ENOTFOUND"));
      else if (options && options.all) callback(null, addresses);
      else callback(null, addresses[0].address, addresses[0].family);
    });
  }
  var dnsPromises = {
    lookup: (name, options) => new Promise((resolve, reject) => {
      lookup(name, options, (err, address, family) => {
        if (err) reject(err);
        else resolve(Array.isArray(address) ? address : { address, family });
      });
    }),
  };

  // The system WebView handles TLS, certificates and origin policy.
  function httpModule(protocol) {
    function request(input, options, callback) {
      if (typeof options === "function") { callback = options; options = undefined; }
      var url;
      if (typeof input === "string" || input instanceof URL) url = new URL(input);
      else options = input;
      options = options || {};
      if (!url) url = new URL(protocol + "//" + (options.hostname || options.host || "localhost"));
      if (url.protocol !== protocol) throw socketError("request", "ERR_INVALID_PROTOCOL");
      if (options.port) url.port = options.port;
      if (options.path) url = new URL(options.path, url);
      var headers = Object.assign({}, options.headers);
      var chunks = [];
      var controller = new AbortController();
      var req = new Writable({
        write: function (chunk, encoding, next) { chunks.push(chunk); next(); },
        final: function (next) {
          fetch(url, { method: req.method, headers, signal: controller.signal,
            body: chunks.length ? Buffer.concat(chunks) : undefined, redirect: "manual" })
            .then(async function (response) {
              var incoming = new Readable();
              incoming.statusCode = response.status;
              incoming.statusMessage = response.statusText;
              incoming.headers = Object.fromEntries(response.headers.entries());
              req.emit("response", incoming);
              incoming.push(Buffer.from(await response.arrayBuffer()));
              incoming.push(null);
              req.emit("close");
            }).catch(error => req.emit("error", error));
          next();
        },
      });
      req.method = String(options.method || "GET").toUpperCase();
      req.setHeader = function (key, value) { headers[key] = value; return this; };
      req.getHeader = function (key) { return headers[key]; };
      req.removeHeader = function (key) { delete headers[key]; };
      req.abort = function () { controller.abort(); };
      if (callback) req.once("response", callback);
      return req;
    }
    return { request, get: function () { return request.apply(null, arguments).end(); } };
  }

  var builtins = {
    assert: assert,
    buffer: { Buffer: Buffer, kMaxLength: 4294967296, constants: { MAX_LENGTH: 4294967296 } },
    constants: nodeFs.constants,
    crypto: nodeCrypto,
    events: EventEmitter,
    fs: nodeFs,
    "fs/promises": nodeFs.promises,
    os: nodeOs,
    path: nodePath,
    "path/posix": posix,
    "path/win32": win32,
    process: nodeProcess,
    querystring: nodeQuerystring,
    stream: Stream,
    string_decoder: { StringDecoder: StringDecoder },
    timers: nodeTimers,
    url: nodeUrl,
    util: nodeUtil,
  };
  function createInterface(input, output) {
    if (input.input) { output = input.output; input = input.input; }
    var lines = new EventEmitter();
    var decoder = new StringDecoder("utf8"), pending = "", lastCR = false;
    function data(chunk) {
      var text = typeof chunk === "string" ? chunk : decoder.write(chunk);
      if (lastCR && text.startsWith("\n")) text = text.slice(1);
      lastCR = text.endsWith("\r");
      var parts = (pending + text).split(/\r\n|[\r\n]/);
      pending = parts.pop();
      parts.forEach(line => lines.emit("line", line));
    }
    function end() {
      pending += decoder.end();
      if (pending) lines.emit("line", pending);
      lines.close();
    }
    lines.close = function () {
      if (lines.closed) return;
      lines.closed = true;
      input.off("data", data);
      input.off("end", end);
      lines.emit("close");
    };
    lines.question = function (prompt, callback) {
      if (output) output.write(prompt);
      lines.once("line", callback);
    };
    input.on("data", data);
    input.on("end", end);
    return lines;
  }

  function promiseInterface(input, output) {
    var lines = createInterface(input, output);
    var question = lines.question;
    lines.question = prompt => new Promise((resolve, reject) => {
      if (lines.closed) reject(Object.assign(new Error("readline was closed"), { code: "ERR_USE_AFTER_CLOSE" }));
      else question(prompt, resolve);
    });
    return lines;
  }

  // An extension can group emitters and callbacks inside its own page.
  var domainStack = [];
  class Domain extends EventEmitter {
    constructor() {
      super();
      this.members = [];
    }
    add(emitter) {
      if (emitter === this || emitter.domain === this) return;
      for (var d = this; d; d = d.domain) if (d === emitter) return;
      if (emitter.domain) emitter.domain.remove(emitter);
      emitter.domain = this;
      this.members.push(emitter);
    }
    remove(emitter) {
      var i = this.members.indexOf(emitter);
      if (i >= 0) this.members.splice(i, 1);
      if (emitter.domain === this) emitter.domain = null;
    }
    enter() {
      domainStack.push(this);
      nodeProcess.domain = this;
    }
    exit() {
      var i = domainStack.lastIndexOf(this);
      if (i < 0) return;
      domainStack.splice(i);
      nodeProcess.domain = domainStack[domainStack.length - 1] || null;
    }
    run(fn, ...args) {
      this.enter();
      try { return fn.apply(this, args); }
      catch (err) { this.emit("error", err); }
      finally { this.exit(); }
    }
    bind(fn) {
      var owner = this;
      return function (...args) { return owner.run(fn.bind(this), ...args); };
    }
    intercept(fn) {
      var owner = this, call = this.bind(fn);
      return function (err, ...args) {
        if (err) return owner.emit("error", err);
        return call.apply(this, args);
      };
    }
  }
  var domain = { Domain, create: () => new Domain(), get active() { return nodeProcess.domain || null; } };
  domain.createDomain = domain.create;

  var channels = new Map();
  class Channel {
    constructor(name) {
      this.name = name;
      this.listeners = [];
    }
    get hasSubscribers() { return this.listeners.length !== 0; }
    subscribe(fn) { this.listeners.push(fn); }
    unsubscribe(fn) {
      var i = this.listeners.indexOf(fn);
      if (i < 0) return false;
      this.listeners.splice(i, 1);
      return true;
    }
    publish(value) {
      for (var fn of this.listeners.slice()) fn(value, this.name);
    }
  }
  function channel(name) {
    if (typeof name !== "string" && typeof name !== "symbol") throw new TypeError("Invalid channel name");
    if (!channels.has(name)) channels.set(name, new Channel(name));
    return channels.get(name);
  }

  function Script(code) { this.code = String(code); }
  Script.prototype.runInThisContext = function () { return (0, eval)(this.code); };
  var cluster = Object.assign(new EventEmitter(), {
    isMaster: true, isPrimary: true, isWorker: false, worker: undefined, workers: {}, settings: {},
    SCHED_NONE: 1, SCHED_RR: 2, schedulingPolicy: windows ? 1 : 2,
  });
  // Match Node's platform-specific open flags, including the flags used
  // by graceful-fs to identify file types and to retry exclusive opens.
  Object.assign(nodeFs.constants, {
    O_RDONLY: 0, O_WRONLY: 1, O_RDWR: 2, O_CREAT: windows ? 256 : 512, O_EXCL: windows ? 1024 : 2048,
    O_TRUNC: windows ? 512 : 1024, O_APPEND: 8, S_IFMT: 61440, S_IFREG: 32768, S_IFDIR: 16384,
    S_IFCHR: 8192, S_IFLNK: 40960, S_IWUSR: 128, S_IRUSR: 256, S_IXUSR: 64, S_IRWXU: 448,
    UV_FS_COPYFILE_EXCL: 1, COPYFILE_EXCL: 1, COPYFILE_FICLONE: 2, COPYFILE_FICLONE_FORCE: 4,
  });
  var v8 = {};
  if (performance.memory) {
    v8.getHeapStatistics = function () {
      var memory = performance.memory;
      return { total_heap_size: memory.totalJSHeapSize, used_heap_size: memory.usedJSHeapSize,
        heap_size_limit: memory.jsHeapSizeLimit };
    };
  }
  Object.assign(builtins, {
    "assert/strict": assert.strict,
    console: window.console,
    "util/types": nodeUtil.types,
    "stream/promises": core("stream/promises", streamPromises),
    "stream/consumers": core("stream/consumers", consumers),
    "stream/web": {
      ReadableStream: window.ReadableStream, WritableStream: window.WritableStream,
      TransformStream: window.TransformStream, TextEncoderStream: window.TextEncoderStream,
      TextDecoderStream: window.TextDecoderStream,
    },
    "timers/promises": {
      setTimeout: (delay, value) => new Promise(resolve => setTimeout(resolve, delay, value)),
      setImmediate: value => new Promise(resolve => window.setImmediate(resolve, value)),
    },
    domain: core("domain", domain),
    diagnostics_channel: core("diagnostics_channel", { channel, hasSubscribers: name => !!channels.get(name)?.hasSubscribers }),
    cluster: core("cluster", cluster),
    dns: core("dns", { lookup, promises: dnsPromises }),
    "dns/promises": dnsPromises,
    http: core("http", httpModule("http:")),
    https: core("https", httpModule("https:")),
    net: core("net", net),
    perf_hooks: core("perf_hooks", { performance, PerformanceObserver: window.PerformanceObserver,
      PerformanceEntry: window.PerformanceEntry }),
    readline: core("readline", { createInterface, Interface: createInterface }),
    "readline/promises": core("readline/promises", {
      createInterface: promiseInterface, Interface: promiseInterface,
    }),
    tty: core("tty", { isatty: () => false }),
    v8: core("v8", v8),
    vm: core("vm", {
      Script,
      createScript: code => new Script(code),
      runInThisContext: code => new Script(code).runInThisContext(),
    }),
    worker_threads: core("worker_threads", {
      isMainThread: true, threadId: 0, parentPort: null, workerData: null, resourceLimits: {},
      MessageChannel: window.MessageChannel, MessagePort: window.MessagePort,
    }),
    zlib: core("zlib", zlib),
  });
  ["async_hooks", "dgram", "http2", "inspector",
    "punycode", "repl",
    "tls", "trace_events", "wasi"].forEach(function (name) {
    builtins[name] = core(name);
  });
  Stream.promises = builtins["stream/promises"];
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
    const paths = [];
    let dir = nodePath.resolve(folder);
    while (true) {
      if (nodePath.basename(dir) !== "node_modules") paths.push(nodePath.join(dir, "node_modules"));
      const parent = nodePath.dirname(dir);
      if (parent === dir) return paths;
      dir = parent;
    }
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
    } else if (nodePath.isAbsolute(name)) {
      var absolute = nodePath.resolve(name);
      found = asFile(absolute) || asDirectory(absolute);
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
    var path = /^file:/i.test(filename) ? fileURLToPath(filename) : String(filename);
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
  // For node_more.js, which takes it away again.
  window.__bae_node = {
    host, builtins, core, lacks, missing, Buffer, EventEmitter, StringDecoder, Stream, FileHandle, Module, Script,
    inspect, format, encodingName, optionsEncoding, bytesOf, digestOf, hashName, hashNames, files, descriptor,
    nodeError, errno, pathText, modeOf, seconds, later, connect, lookup, Server, httpByFetch: httpModule,
    changeFolder: function (path) { folder = path; },
  };
})(BAE_CONSTANTS);

// ExtendScript file and project services supplied by the application.
(function (g) {
  "use strict";
  function host(op, args) {
    if (typeof __hostValue === "function") return __hostValue("application", {op:op,args:args || {}});
    return JSON.parse(__host("application", JSON.stringify({op:op,args:args || {}})));
  }
  // Without a window (`bae mcp`) a script that needs it can still have another project
  // opened in the open one's place, and save (`__unattended`).
  function desktop(op, args) {
    var able = typeof __uiWait === "function" && (!g.__unattended || op === "replaceProject" || op === "save");
    if (!able) throw new Error(op + " requires the application window");
    var result = JSON.parse(__uiWait(JSON.stringify({type:"application", op:op, args:args || {}})));
    if (result.error) throw new Error(result.error);
    return result.value;
  }
  // Paths as ExtendScript names them (checked against After Effects 26):
  // `fsName` is the platform path; `fullName` uses "~" for the home folder;
  // `absoluteURI`, `toString()`, `name` and `path` are URI-encoded.
  var home = null;
  function homeDir() { if (home === null) home = host("knownFolder",{name:"home"}) || ""; return home; }
  function decode(s) { try { return decodeURI(s); } catch (e) { return s; } }
  function absolute(path) {
    var s = String(path);
    if (File.fs === "Windows") {
      s = s.replace(/\\/g,"/").replace(/^file:\/\/\//i,"/");
      try { s = decodeURIComponent(s); } catch (e) { /* A literal percent in a native filename. */ }
      s = s.replace(/^\/([A-Za-z]):?(?=\/|$)/, "$1:");
      if (/^[A-Za-z]:($|\/)/.test(s)) {
        s = s[0].toUpperCase() + ":" + (s.slice(2) || "/");
      }
      if (/^[A-Z]:\//.test(s) && !/(^|\/)\.\.?(\/|$)/.test(s)) {
        s = s.replace(/\/+/g,"\\");
        return s.length > 3 ? s.replace(/\\$/,"") : s;
      }
      return host("absolute", {path:s.replace(/\//g,"\\")});
    }
    s = decode(s);
    return /^(?:[A-Za-z]:[\\/]|[\\/])/.test(s) && !/(^|[\\/])\.\.?([\\/]|$)/.test(s) ? s : host("absolute", {path:s});
  }
  function fullName(p) {
    p = p.replace(/\\/g,"/");
    if (File.fs === "Windows") {
      if (/^[A-Za-z]:\//.test(p)) p = "/" + p[0].toLowerCase() + (p.length === 3 ? "" : p.slice(2));
      return encode(p);
    }
    var h = homeDir().replace(/\\/g,"/");
    return h && (p === h || p.indexOf(h + "/") === 0) ? "~" + p.slice(h.length) : p;
  }
  function encode(s) { return encodeURI(s).replace(/%5B/g,"[").replace(/%5D/g,"]"); }
  function join(base, name) {return base.replace(/[\\/]$/, "") + "/" + name;}
  function fileOp(self, op, args) {
    args = args || {}; args.path = self.fsName;
    var v = host(op, args);
    self.error = v && v.error ? v.error : "";
    return v;
  }
  function File(path) {
    if (!(this instanceof File)) return new File(path);
    this.fsName = absolute(path === undefined ? "" : path);
    this._encoding = null;
    this.lineFeed = File.fs === "Windows" ? "Windows" : "Unix";
    this.error = "";
    this._mode = null;
    this._pos = 0;
  }
  // Reading a preset by its absolute path also works outside the desktop.
  // Ask for the ANSI code page only when a script needs text I/O.
  var defaultEncoding = null;
  function systemEncoding() {
    if (defaultEncoding === null)
      defaultEncoding = File.fs === "Windows" ? host("fileEncoding") : "UTF-8";
    return defaultEncoding;
  }
  Object.defineProperty(File.prototype, "encoding", {
    get:function () {return this._encoding === null ? systemEncoding() : this._encoding;},
    set:function (name) {this._encoding = String(name);}
  });
  function Folder(path) {
    if (!(this instanceof Folder)) return new Folder(path);
    this.fsName = absolute(path === undefined ? "" : path);
    this.error = "";
  }
  [File, Folder].forEach(function (ctor) {
    var proto = ctor.prototype;
    proto.toString = function () {return this.absoluteURI;};
    Object.defineProperties(proto, {
      fullName: {get:function () {return fullName(this.fsName);}},
      absoluteURI: {get:function () {return File.fs === "Windows" ? this.fullName : encode(this.fullName);}},
      name: {get:function () {return encode(this.displayName);}},
      displayName: {get:function () {return this.fsName.replace(/\\/g,"/").split("/").pop();}},
      path: {get:function () {var p = this.parent;return p ? p.absoluteURI : "";}},
      parent: {get:function () {var p = host("parent",{path:this.fsName}); return p ? new Folder(p) : null;}},
      exists: {get:function () {return host("exists",{path:this.fsName,folder:ctor === Folder});}},
      hidden: {get:function () {return this.displayName.charAt(0) === ".";}},
      readonly: {get:function () {var i = host("info",{path:this.fsName});return !!(i && i.readonly);}},
      modified: {get:function () {var i = host("info",{path:this.fsName});return i && i.modified !== null ? new Date(i.modified) : null;}},
      created: {get:function () {var i = host("info",{path:this.fsName});return i && i.created !== null ? new Date(i.created) : null;}},
      alias: {get:function () {return false;}}
    });
    proto.remove = function () {return fileOp(this,"remove");};
    proto.rename = function (name) {
      var v = fileOp(this,"rename",{to:String(name)});
      if (typeof v !== "string") return false;
      this.fsName = v; return true;
    };
    proto.resolve = function () {return null;};
    proto.getRelativeURI = function () {return this.absoluteURI;};
    ctor.encode = function (s) {return encodeURIComponent(String(s));};
    ctor.decode = function (s) {return decode(String(s)).replace(/%2F/gi,"/");};
    ctor.isEncodingAvailable = function (name) {
      name = String(name).toUpperCase();
      return /^(UTF-?8|BINARY|ASCII|ISO-8859-1|LATIN1)$/.test(name) ||
        File.fs === "Windows" && (/^(GBK|CP936|GB2312|WINDOWS-936|GB-2312-80|ISO-IR-58|CHINESE)$/.test(name) ||
          name === systemEncoding());
    };
  });
  var fs = null;
  [File, Folder].forEach(function (ctor) {
    Object.defineProperty(ctor, "fs", {get:function () {
      if (fs === null) fs = host("knownFolder",{name:"fs"});
      return fs;
    }});
  });
  ["desktop","myDocuments","userData","temp","trash","appData","commonFiles","system","startup","appPackage"].forEach(function (name) {
    Object.defineProperty(Folder, name, {get:function () {var p = host("knownFolder",{name:name});return p ? new Folder(p) : null;}});
  });
  Object.defineProperty(Folder,"current",{
    get:function () {return new Folder(host("current"));},
    set:function (f) {host("setCurrent",{path:f instanceof Folder ? f.fsName : absolute(f)});}
  });
  Object.defineProperty(File.prototype,"length",{get:function () {
    var i = host("info",{path:this.fsName});return i ? i.length : 0;
  }});
  Folder.selectDialog = function (title) {var p = desktop("folder",{title:title});return p ? new Folder(p) : null;};
  File.openDialog = function (title) {var p = desktop("pickFile",{title:title});return p ? new File(p) : null;};
  Folder.prototype.selectDlg = function (title) {return Folder.selectDialog(title);};
  File.prototype.openDlg = function (title) {return File.openDialog(title);};
  Folder.prototype.create = function () {return fileOp(this,"mkdir");};
  File.prototype.copy = function (target) {
    var to = target instanceof File ? target.fsName : absolute(target);
    return typeof fileOp(this,"copy",{to:to}) === "string";
  };
  Folder.prototype.getFiles = function (filter) {
    var files = host("list",{path:this.fsName}).map(function (r) {
      return r.folder ? new Folder(join(this.fsName,r.name)) : new File(join(this.fsName,r.name));
    },this);
    if (typeof filter === "function") return files.filter(filter);
    if (typeof filter !== "string") return files;
    var pattern = filter.split("*").map(function (s) {
      return Array.from(s).map(function (c) {return c === "?" ? "." : "\\u" + c.charCodeAt(0).toString(16).padStart(4,"0");}).join("");
    }).join(".*");
    var matcher = new RegExp("^" + pattern + "$","i");
    return files.filter(function (f) {return matcher.test(f.displayName);});
  };
  File.prototype.open = function (mode) {
    this.close();
    mode = String(mode || "r").toLowerCase();
    if (mode === "e") mode = "a";
    if (!/^[rwa]$/.test(mode)) throw new Error("unknown file mode");
    var value = host("open",{path:this.fsName,mode:mode,encoding:String(this.encoding)});
    if (value === null) {this.error = "File or folder does not exist"; return false;}
    this.error = "";
    this._mode = mode;
    if (mode === "r" && typeof value === "object") {
      this.encoding = value.encoding;
      value = value.text;
    }
    this._text = mode === "r" ? value : "";
    this._pos = 0;
    return true;
  };
  File.prototype.close = function () { var was = this._mode !== null; this._mode = null; this._text = ""; return was; };
  File.prototype.read = function (n) {
    if (this._mode !== "r") throw new Error("file is not open for reading");
    var text = this._text.slice(this._pos,n === undefined ? undefined : this._pos + Math.max(0,n));
    this._pos += text.length; return text;
  };
  File.prototype.readch = function () {return this.read(1);};
  File.prototype.readln = function () {
    if (this._mode !== "r") throw new Error("file is not open for reading");
    var m = /^[^\r\n]*(?:\r\n|\r|\n)?/.exec(this._text.slice(this._pos))[0];
    this._pos += m.length;return m.replace(/[\r\n]+$/,"");
  };
  File.prototype.seek = function (pos, mode) {
    if (this._mode !== "r") return false;
    var base = mode === 1 ? this._pos : mode === 2 ? this._text.length : 0;
    this._pos = Math.max(0, Math.min(this._text.length, base + Number(pos)));
    return true;
  };
  File.prototype.tell = function () {return this._pos;};
  Object.defineProperty(File.prototype,"eof",{get:function () {return this._mode !== "r" || this._pos >= this._text.length;}});
  File.prototype.write = function () {
    if (this._mode !== "w" && this._mode !== "a") throw new Error("file is not open for writing");
    return host("append",{path:this.fsName,text:Array.prototype.join.call(arguments,""),encoding:String(this.encoding)});
  };
  File.prototype.writeln = function () {
    return this.write(Array.prototype.join.call(arguments,""),this.lineFeed === "Windows" ? "\r\n" : this.lineFeed === "Macintosh" ? "\r" : "\n");
  };
  // PlugPlug is implemented by the host. Never load a native library from
  // a script path. Unsupported external objects remain explicit errors.
  function CSXSEvent() {
    this.type = "";
    this.data = "";
  }
  CSXSEvent.prototype.dispatch = function () {
    host("dispatchEvent", {type:String(this.type), data:String(this.data)});
  };
  function ExternalObject(specifier) {
    if (!/^lib:PlugPlugExternalObject(?:\.dll)?$/i.test(specifier))
      throw new Error("Unsupported external object: " + specifier);
    g.CSXSEvent = CSXSEvent;
  }
  g.ExternalObject = ExternalObject;

  function Socket() {
    this.connected = false;
    this.eof = false;
    this.timeout = 10;
    this.encoding = "ASCII";
    this.error = "";
  }
  // In a run with windows only what is done at once is done here: for the
  // rest the script waits as it does for a save, and the windows go on.
  function socketCall(client, op, args) {
    if (op !== "socketOpen") args.id = client._id;
    args.timeout = Math.floor(client.timeout * 1000);
    args.binary = /^(binary|ascii)$/i.test(client.encoding);
    args.now = g.__interactive === true;
    client.error = "";
    try {
      var result = host(op, args);
      if (result && result.waits) {
        args.now = false;
        // It is in the client's hands already.
        delete args.text;
        if (result.id) args.id = result.id;
        result = desktop(op, args);
      }
      return result;
    } catch (e) { client.error = e.message; return null; }
  }
  Socket.prototype.open = function (address, encoding) {
    if (this.connected) this.close();
    this.encoding = encoding || "ASCII";
    this.eof = false;
    this._id = socketCall(this, "socketOpen", {address:String(address)});
    this.connected = this._id !== null;
    return this.connected;
  };
  Socket.prototype.close = function () {
    if (!this.connected) return false;
    this.connected = false;
    return socketCall(this, "socketClose", {}) === true;
  };
  Socket.prototype.write = function (text) {
    return socketCall(this, "socketWrite", {text:String(text)}) === true;
  };
  Socket.prototype.writeln = function (text) { return this.write(String(text) + "\n"); };
  function socketRead(client, limit, line) {
    var result = socketCall(client, "socketRead", {limit:limit === undefined ? 1048576 : Number(limit), line:line});
    if (!result) return "";
    client.eof = result.eof;
    return line ? result.text.replace(/\r?\n$/, "") : result.text;
  }
  Socket.prototype.read = function (limit) { return socketRead(this, limit, false); };
  Socket.prototype.readln = function (limit) { return socketRead(this, limit, true); };
  g.Socket = Socket;

  // system.callSystem: runs a shell command and returns its output; needs the
  // same preference as writing files.
  g.system = g.system || {};
  // AE leaves system.osName blank on modern Windows, while $.os names the OS.
  Object.defineProperty(g.system, "osName", {get:function () {return File.fs === "Windows" ? "" : g.$.os;}});
  g.system.callSystem = function (command) {return host("callSystem",{command:String(command)});};
  // A script imports a file as footage; other settings than these are refused.
  function ImportOptions(file) {this.file = file || null; this.sequence = false; this.forceAlphabetical = false;}
  ImportOptions.prototype.canImportAs = function (type) {
    if ([3812,3813,3814,3815].indexOf(type) < 0)
      throw new Error("After Effects error: Unable to call \u201ccanImportAs\u201d because of parameter 1. The enum is of the incorrect type.");
    return type === 3813 || (type !== 3815 && LAYERED.test(this.file ? this.file.fsName : ""));
  };
  // Photoshop files come in as compositions too.
  var LAYERED = /\.ps[db]$/i;
  // The first number in a file's name; a File object has none (AE).
  ImportOptions.prototype.isFileNameNumbered = function (name) {
    var n = typeof name === "string" ? /\d+/.exec(name.split(/[\\/]/).pop()) : null;
    return {isNumbered:!!n, num:n ? parseInt(n[0], 10) : 0};
  };
  Object.defineProperty(ImportOptions.prototype, "importAs", {
    configurable: true,
    get:function () {return this._as || 3813;},
    set:function (v) {
      if ([3812,3813,3814,3815].indexOf(v) < 0) throw new Error("After Effects error: Unable to set \u201cimportAs\u201d. The enum is of the incorrect type.");
      if (!this.canImportAs(v)) {
        var name = {3812:"COMP_CROPPED_LAYERS",3814:"COMP",3815:"PROJECT"}[v];
        throw new Error("After Effects error: ImportAs type \u201c" + name + "\u201d is not available for \u201c" + (this.file ? this.file.fsName : "") + "\u201d.");
      }
      Object.defineProperty(this, "_as", {value:v, configurable:true});
    }
  });
  // A part of a numbered sequence, by its frame numbers; 0 and 0: all of it.
  ["rangeStart", "rangeEnd"].forEach(function (name) {
    Object.defineProperty(ImportOptions.prototype, name, {
      configurable: true,
      get:function () {return this["_" + name] || 0;},
      set:function (v) {
        if (typeof v !== "number" || v % 1) throw new Error("After Effects error: Unable to set \u201c" + name + "\u201d. " + v + " is not an integer.");
        if (v < 0) throw new Error("After Effects error: Sequence range " + (name === "rangeStart" ? "start" : "end") + " can not be negative.");
        Object.defineProperty(this, "_" + name, {value:v, configurable:true});
      }
    });
  });
  g.File = File; g.Folder = Folder; g.ImportOptions = ImportOptions;
  // The native engine reads OS paths. A File stringifies as an escaped
  // URI, while relative strings use the engine's script search path.
  if (typeof __hostValue === "function") {
    var evalFile = g.$.evalFile;
    g.$.evalFile = function (file) {
      if (file instanceof File) return evalFile(file.fsName);
      var path = String(file);
      return evalFile(File.fs === "Windows" && /^(?:file:|\/|~)/i.test(path) ? absolute(path) : path);
    };
  }
  var project = g.app.project;
  Object.defineProperty(g.app,"activeItem",{get:function () {return project.activeItem;}});
  project.importFile = function (options) {
    var kind = {3812:"retain_size",3814:"composition"}[options.importAs];
    if (kind) return new g.CompItem(host("photoshop",{path:options.file.fsName,kind:kind}));
    var args = {path:options.file.fsName,sequence:!!options.sequence,alphabetical:!!options.forceAlphabetical};
    if (options.sequence && (options.rangeStart || options.rangeEnd)) {
      if (options.rangeEnd < options.rangeStart)
        throw new Error("After Effects error: The range end can not be less than the range start.");
      args.range = [options.rangeStart, options.rangeEnd];
    }
    return new FootageItem(host("import", args));
  };
  // Footage by its file: what is in the project, and where the file is found.
  function fileArgument(call, file, more) {
    if (!(file instanceof File || file instanceof Folder))
      throw new Error("After Effects error: Unable to call \u201c" + call + "\u201d because of parameter 1. " + file + " is not a file or folder object.");
    if (!file.exists)
      throw new Error("After Effects error: Unable to call \u201c" + call + "\u201d because of parameter 1. The path is invalid. Path: \u201c" + file.fsName + "\u201d");
    more.path = file.fsName;
    return more;
  }
  // An Adobe Swatch Exchange file's colors; undefined for another file.
  g.app.parseSwatchFile = function (file) {
    var f = new File(fileArgument("parseSwatchFile", file, {}).path), at = 12, out = [];
    f.encoding = "BINARY";
    if (!f.open("r")) return undefined;
    var bytes = f.read();
    f.close();
    if (bytes.slice(0, 4) !== "ASEF") return undefined;
    function word() { at += 2; return bytes.charCodeAt(at - 2) * 256 + bytes.charCodeAt(at - 1); }
    function long() { return word() * 65536 + word(); }
    function float() {
      var bits = long(), power = Math.floor(bits / 8388608) % 256, part = bits % 8388608;
      if (!power && !part) return 0;
      return (bits >= 2147483648 ? -1 : 1) * (1 + part / 8388608) * Math.pow(2, power - 127);
    }
    var KINDS = {"RGB ":["RGB","r","g","b"], "CMYK":["CMYK","c","m","y","k"], "LAB ":["LAB","L","a","b"], "Gray":["Gray","gray"]};
    at = 4;
    var version = [word(), word()], count = long();
    while (count-- > 0 && at + 6 <= bytes.length) {
      var kind = word(), size = long(), next = at + size, name = "";
      if (kind === 1) {
        for (var n = word(); n > 1; n--) name += String.fromCharCode(word());
        word();
        var model = KINDS[bytes.slice(at, at + 4)], color = {name:name};
        at += 4;
        if (model) {
          color.type = model[0];
          for (var i = 1; i < model.length; i++) color[model[i]] = float();
          out.push(color);
        }
      }
      at = next;
    }
    return {majorVersion:version[0], minorVersion:version[1], values:out};
  };
  // On the selected layers, else on a new solid (AE).
  g.CompItem.prototype.applyPreset = function (file) {
    if (!(file instanceof File))
      throw new Error("After Effects error: Unable to call \u201capplyPreset\u201d because of parameter 1. " + file + " is not a file or folder object.");
    __lib.host("applyPreset", {comp:this._p, path:file.fsName});
  };
  function assetFile(item) {return host("assetFile",{item:item._p});}
  Object.defineProperties(g.FootageItem.prototype, {
    file: {configurable:true, get:function () {var f = assetFile(this).file; return f ? new File(f) : null;}},
    footageMissing: {configurable:true, get:function () {return assetFile(this).missing;}},
    replace: {value:function (file) {host("replaceFile",fileArgument("replace",file,{item:this._p}));}},
    replaceWithSequence: {value:function (file, alphabetical) {
      host("replaceFile",fileArgument("replaceWithSequence",file,{item:this._p,sequence:true,alphabetical:!!alphabetical}));
    }}
  });
  Object.defineProperties(g.FileSource.prototype, {
    missingFootagePath: {configurable:true, get:function () {var a = assetFile(this._item); return a.missing && a.file ? a.file : "";}},
    reload: {value:function () {
      var a = assetFile(this._item);
      if (!a.missing) host("replaceFile",{item:this._item._p,path:a.file,sequence:a.sequence,keep:true});
    }},
    guessAlphaMode: {value:function () {
      var found = this.hasAlpha ? host("guessAlpha",{item:this._item._p}) : null;
      if (found) this.alphaMode = found === "premultiplied" ? 5414 : 5412;
    }}
  });
  g.SolidSource.prototype.guessAlphaMode = g.PlaceholderSource.prototype.guessAlphaMode = function () {};
  // Proxies, of footage and compositions.
  [g.FootageItem, g.CompItem].forEach(function (AVItem) {
    Object.defineProperties(AVItem.prototype, {
      useProxy: {
        configurable:true,
        get:function () {return this._i().useProxy === true;},
        set:function (v) {
          if (!this._i().proxied) throw new Error("After Effects error: Unable to set the item to use a proxy, because it has no proxy.");
          g.bae.commands.invoke("item.set_proxy_enabled",{items:[this._p],enabled:!!v});
        }
      },
      proxySource: {configurable:true, get:function () {return this._i().proxied ? g.__proxySource(this) : null;}},
      setProxy: {value:function (file) {host("setProxy",fileArgument("setProxy",file,{item:this._p}));}},
      setProxyWithSequence: {value:function (file, alphabetical) {
        host("setProxy",fileArgument("setProxyWithSequence",file,{item:this._p,sequence:true,alphabetical:!!alphabetical}));
      }},
      setProxyToNone: {value:function () {if (this._i().proxied) host("setProxy",{item:this._p});}},
      setProxyWithPlaceholder: {value:function () {throw new Error("setProxyWithPlaceholder is not supported by BAE scripting yet");}},
      setProxyWithSolid: {value:function () {throw new Error("setProxyWithSolid is not supported by BAE scripting yet");}}
    });
  });
  Object.defineProperty(project,"file",{get:function () {
    var path = host("projectFile");return path ? new File(path) : null;
  }});
  // Names in expressions that give an error (as when a layer is renamed).
  project.autoFixExpressions = function (old, now) {__lib.host("fixExpressions", {old:String(old), "new":String(now)});};
  // Once the script is done, in the app's Layer and Footage panels.
  g.AVLayer.prototype.openInViewer = function () {
    if (this instanceof g.TextLayer || this instanceof g.ShapeLayer) return null;
    this.containingComp.openInViewer();
    host("post", {op:"openLayer", args:{layer:this._p}});
    return new g.Viewer(g.ViewerType.VIEWER_LAYER);
  };
  g.FootageItem.prototype.openInViewer = function () {
    host("post", {op:"openFootage", args:{item:this._p}});
    return new g.Viewer(g.ViewerType.VIEWER_FOOTAGE);
  };
  // File > Dependencies: how many items went.
  function cleanUp(id, params) { return g.bae.commands.invoke(id, params).removed; }
  project.consolidateFootage = function () { return cleanUp("item.consolidate"); };
  project.removeUnusedFootage = function () { return cleanUp("item.remove_unused"); };
  project.reduceProject = function (items) {
    if (!Array.isArray(items)) throw new Error("After Effects error: Unable to call \u201creduceProject\u201d because of parameter 1. Value is not an array.");
    if (!items.length) throw new Error("After Effects error: Array is empty.");
    return cleanUp("item.reduce", {items:items.map(function (i) {return i._p;})});
  };
  project.importFileWithDialog = function () {
    var file = File.openDialog();
    return file ? [this.importFile(new g.ImportOptions(file))] : null;
  };
  project.saveWithDialog = function () {
    var file = File.saveDialog();
    if (file) this.save(file);
    return !!file;
  };
  project.showWindow = project.setDefaultImportFolder = function () {return true;};
  // BAE's own working spaces.
  project.listColorProfiles = function () {return __lib.host("workingSpaces");};
  Object.defineProperties(project, {
    dirty:{configurable:true, enumerable:true, get:function () {
      if (__lib.host("context").changed) return true;
      try {return host("projectDirty");} catch (e) {return true;}
    }},
    revision:{configurable:true, enumerable:true, get:function () {return __lib.host("context").revision;}}
  });
  // Another project in the open one's place; the script goes on with it. Null:
  // the user kept the open one.
  function replaceProject(args) { return desktop("replaceProject", args) === false ? null : g.app.project; }
  function openProject(member, file) {
    var refused = "After Effects error: Unable to call \u201c" + member + "\u201d because ";
    if (!file && member === "openFast") throw new Error(refused + "the call requires 1 parameter.");
    if (!file && g.__unattended) throw new Error(refused + "there is no window to ask for the project in: name a file.");
    if (!file) return replaceProject({how:"open"});
    if (!(file instanceof File)) throw new Error(refused + "of parameter 1. " + file + " is not a File or Folder object.");
    if (!file.exists) throw new Error(refused + "of parameter 1. The path is not valid. Path: \u201c" + file.fsName + "\u201d");
    return replaceProject({how:"open", path:file.fsName});
  }
  g.app.newProject = function () { return replaceProject({how:"new"}); };
  g.app.open = function (file) { return openProject("open", file); };
  g.app.openFast = function (file) { return openProject("openFast", file); };
  // Without a window to wait in, the project closes after the script.
  var closeAfter = project.close;
  project.close = function (options) {
    var changes = {1212:"discard",1213:"ask",1214:"save"}[options];
    if (!changes || typeof __uiWait !== "function") return closeAfter.call(project, options);
    return desktop("replaceProject", {how:"close", changes:changes}) !== false;
  };
  project.save = function (file) {
    var args = {path:file ? file.fsName : null};
    // Without a window to wait in, the project is saved after the script.
    if (typeof __uiWait !== "function") { host("post", {op:"save", args:args}); return; }
    // What an After Effects project has no place for.
    var lacks = desktop("save", args);
    if (lacks) $.writeln(lacks);
  };
  g.app.settings = {
    haveSetting:function(s,k) {return host("setting",{section:String(s),key:String(k)}) !== null;},
    getSetting:function(s,k) {var v=host("setting",{section:String(s),key:String(k)});if(v === null) throw Error("unknown setting");return v;},
    saveSetting:function(s,k,v) {host("saveSetting",{section:String(s),key:String(k),value:String(v)});}
  };
  // app.preferences: what scripts check in After Effects' preferences. "Allow
  // Scripts to Write Files and Access Network" reads BAE's own preference, and
  // a script cannot change it. Other preferences a script saves are kept with
  // app.settings.
  var SECURITY = "Pref_SCRIPTING_FILE_NETWORK_SECURITY";
  function pref(s,k) {
    if (String(k) === SECURITY) return host("mayWrite") ? "1" : "0";
    var v=host("setting",{section:"Preferences/"+String(s),key:String(k)});
    if (v === null) throw Error("After Effects error: preference " + s + "/" + k + " is not set");
    return v;
  }
  function savePref(s,k,v) {
    if (String(k) === SECURITY) return;
    host("saveSetting",{section:"Preferences/"+String(s),key:String(k),value:String(v)});
  }
  g.PREFType = Object.freeze({PREF_Type_MACHINE_SPECIFIC:0,PREF_Type_MACHINE_INDEPENDENT:1,
    PREF_Type_MACHINE_INDEPENDENT_RENDER:2,PREF_Type_MACHINE_INDEPENDENT_OUTPUT:3,
    PREF_Type_MACHINE_INDEPENDENT_COMPOSITION:4,PREF_Type_MACHINE_SPECIFIC_TEXT:5,PREF_Type_MACHINE_SPECIFIC_PAINT:6});
  g.app.preferences = {
    havePref:function(s,k) {try {pref(s,k);return true;} catch (e) {return false;}},
    getPrefAsLong:function(s,k) {return parseInt(pref(s,k),10);},
    getPrefAsFloat:function(s,k) {return parseFloat(pref(s,k));},
    getPrefAsBool:function(s,k) {var v=pref(s,k);return v === "true" || v === "1";},
    getPrefAsString:function(s,k) {return String(pref(s,k));},
    savePrefAsLong:function(s,k,v) {savePref(s,k,Math.round(v));},
    savePrefAsFloat:function(s,k,v) {savePref(s,k,Number(v));},
    savePrefAsBool:function(s,k,v) {savePref(s,k,v ? "true" : "false");},
    savePrefAsString:function(s,k,v) {savePref(s,k,v);},
    deletePref:function(s,k) {savePref(s,k,"");},
    reload:function() {},
    saveToDisk:function() {}
  };
  // What After Effects says of itself, and what BAE looks after by itself.
  var facts = {
    appName:"After Effects", areToolTipsEnabled:true, buildNumber:2, isAnalyticsEnabled:false, isBeta:false,
    isProfessionalVersion:true, isStagingEnvironment:false, isUISuppressed:false,
    get memoryInUse() {return host("memoryInUse");},
    // GpuAccelType: Metal or OpenCL, and software.
    get availableGPUAccelTypes() {return [__lib.host("os") === "Mac OS" ? 1814 : 1812, 1816];}
  };
  Object.keys(facts).forEach(function (name) {
    Object.defineProperty(g.app, name, {configurable:true, enumerable:true, get:function () {return facts[name];}});
  });
  g.app.getenv = function (name) {return (g.$.getenv && g.$.getenv(String(name))) || "";};
  g.app.activate = g.app.setSavePreferencesOnQuit = g.app.setMemoryUsageLimits = g.app.setMultiFrameRenderingConfig = function () {};
  g.app.purge = function (target) {
    if (!(target >= 1412 && target <= 1415))
      throw new Error("After Effects error: Unable to call \u201cpurge\u201d because of parameter 1. The enum is of the incorrect type.");
    // Not the undo steps: the script's own is among them.
    if (target === 1412 || target === 1415) host("post",{op:"purge"});
  };
  g.app.findMenuCommandId = function (name) {return host("menuId",{name:String(name)});};
  // Edit's Copy, Cut, Paste and Duplicate run in this run's transaction (the
  // script reads the result at once); other commands in the app.
  g.app.executeCommand = function (id) {
    var args = {id:Number(id)};
    var done = typeof __hostValue === "function" ? __hostValue("scriptCommand", args)
      : JSON.parse(__host("scriptCommand", JSON.stringify(args)));
    if (!done) desktop("menu", args);
  };
  g.CompItem.prototype.saveFrameToPng = function (time, file) {
    host("saveFrameToPng", {comp:this._p, time:Number(time), path:file.fsName || String(file)});
  };
  g.CompItem.prototype.saveDraftFrameToPng = g.CompItem.prototype.saveFrameToPng;
  // The transform that puts a layer's upper left, upper right and lower left
  // corners at three points (AE 26.2.1).
  g.AVLayer.prototype.calculateTransformFromPoints = function () {
    var refused = "After Effects error: Unable to call \u201ccalculateTransformFromPoints\u201d because ", points = arguments, i;
    if (points.length !== 3) throw new Error(refused + "the call requires 3 parameters.");
    for (i = 0; i < 3; i++) {
      if (!Array.isArray(points[i])) throw new Error(refused + "of parameter " + (i + 1) + ". Value is not an array.");
      if (points[i].length !== 3) throw new Error(refused + "of parameter " + (i + 1) + ". Value array does not have 3 elements.");
    }
    function minus(a, b) { return [a[0] - b[0], a[1] - b[1], a[2] - b[2]]; }
    function dot(a, b) { return a[0] * b[0] + a[1] * b[1] + a[2] * b[2]; }
    function cross(a, b) { return [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]; }
    function times(a, k) { return [a[0] * k, a[1] * k, a[2] * k]; }
    var at = points[0], x = minus(points[1], at), y = minus(points[2], at), wide = Math.sqrt(dot(x, x)), high = Math.sqrt(dot(y, y));
    if (!wide || !high) throw new Error("After Effects error: Unable to normalize a zero vector.");
    x = times(x, 1 / wide);
    // What of the third point stands on the first side.
    var up = minus(y, times(x, dot(x, y))), tall = Math.sqrt(dot(up, up)), deep = tall / high;
    var scale = [100 * wide / this.width, 100 * tall / this.height, 100 * deep];
    if (tall < 1e-9 * high) return {anchorPoint:[0, 0, 0], position:at.slice(), xRotation:0, yRotation:0, zRotation:0, scale:[scale[0], 0, 0]};
    y = times(up, 1 / tall);
    var z = cross(x, y);
    // AE takes the first point off the third axis too, which only shows in the
    // depth of a flat layer, and turns the layer over where that is negative.
    scale[2] -= 100 * dot(z, at);
    if (scale[2] < 0) { scale = [-scale[0], -scale[1], scale[2]]; x = times(x, -1); y = times(y, -1); }
    var deg = 180 / Math.PI;
    return {
      anchorPoint:[0, 0, 0], position:at.slice(),
      xRotation:Math.atan2(-z[1], z[2]) * deg, yRotation:Math.asin(Math.max(-1, Math.min(1, z[0]))) * deg, zRotation:Math.atan2(-y[0], x[0]) * deg,
      scale:scale
    };
  };
  // app.setTimeout: a function once, after so many milliseconds. It runs as
  // app.scheduleTask's code does; in an engine that is another by then, from
  // its source.
  var timeouts = {}, timeout = 0;
  g.__timeout = function (n, source) {
    var f = timeouts[n] || source;
    delete timeouts[n];
    f();
  };
  g.app.setTimeout = function (f, delay) {
    if (!arguments.length || arguments.length > 2)
      throw new Error("After Effects error: Unable to call \u201csetTimeout\u201d because the call requires between 1 and 2 parameters.");
    var wait = Number(delay) || 0, n;
    if (typeof f !== "function") return g.app.scheduleTask(String(f), wait, false);
    n = ++timeout;
    timeouts[n] = f;
    return g.app.scheduleTask("__timeout(" + n + ", " + f + ")", wait, false);
  };
  g.app.cancelTimeout = function (id) {
    if (arguments.length !== 1)
      throw new Error("After Effects error: Unable to call \u201ccancelTimeout\u201d because the call requires 1 parameter.");
    g.app.cancelTask(id);
  };
  // As the Quit command: the app asks about unsaved changes (AE 26.2 too).
  g.app.quit = function () { host("quit"); };
  function row(id) {
    var data=host("queueItems").find(function (r) {return r.id === id;});
    if (!data) throw Error("render queue item was removed");return data;
  }
  function RenderQueue() {}

  // Render Settings and Output Module Settings by AE's names: an
  // enumeration's words and numbers, or what else a value is (AE 26.2.1's
  // GetSettingsFormat.SPEC). `readOnly` ones a script cannot set.
  var SWITCH = {"Off for All Layers":0,"On for Checked Layers":1,"Current Settings":2};
  var RENDER_SETTINGS = {
    "3:2 Pulldown": {Off:0,WSSWW:1,SSWWW:2,SWWWS:3,WWWSS:4,WWSSW:5},
    "Color Depth": {"Current Settings":-1,"8 bits per channel":0,"16 bits per channel":1,"32 bits per channel":2},
    "Disk Cache": {"Read Only":0,"Current Settings":2},
    Effects: {"All Off":0,"All On":1,"Current Settings":2},
    "Field Render": {Off:0,"Upper Field First":1,"Lower Field First":2},
    "Frame Blending": SWITCH,
    "Frame Rate": {"Use comp's frame rate":0,"Use this frame rate":1},
    "Guide Layers": {"All Off":0,"Current Settings":2},
    "Motion Blur": SWITCH,
    "Proxy Use": {"Use No Proxies":0,"Use All Proxies":1,"Current Settings":2,"Use Comp Proxies Only":3},
    Quality: {"Current Settings":-1,Wireframe:0,Draft:1,Best:2},
    Resolution: "size",
    "Skip Existing Files": "bool",
    "Solo Switches": {"All Off":0,"Current Settings":2},
    "Time Span": {"Length of Comp":0,"Work Area Only":1,Custom:2},
    "Time Span Duration": "double", "Time Span End": "double", "Time Span Start": "double",
    "Use comp's frame rate": "double", "Use this frame rate": "double"
  };
  var OUTPUT_SETTINGS = {
    "Audio Bit Depth": {"8 Bit":1,"16 Bit":2,"32 Bit":4},
    "Audio Channels": {Mono:1,Stereo:2},
    "Audio Sample Rate": {"8,000 kHz":8000,"11,025 kHz":11025,"16,000 kHz":16000,"22,050 kHz":22050,"24,000 kHz":24000,
      "32,000 kHz":32000,"44,100 kHz":44100,"48,000 kHz":48000,"88,200 kHz":88200,"96,000 kHz":96000},
    Channels: {RGB:0,"RGB + Alpha":1,Alpha:2},
    Color: {"Straight (Unmatted)":0,"Premultiplied (Matted)":1},
    Crop: "bool", "Crop Bottom": "int", "Crop Left": "int", "Crop Right": "int", "Crop Top": "int",
    Depth: {"Floating Point Gray":-32,"256 Colors":8,"Millions of Colors":24,"Millions of Colors+":32,"256 Grays":40,
      "Trillions of Colors":48,"Trillions of Colors+":64,"Floating Point":96,"Floating Point+":128},
    Format: {AIFF:0,"DPX/Cineon Sequence":1,"H.264":2,"IFF Sequence":3,"JPEG Sequence":4,MP3:5,"OpenEXR Sequence":6,
      "PNG Sequence":7,"Photoshop Sequence":8,QuickTime:9,"Radiance Sequence":10,"SGI Sequence":11,"TIFF Sequence":12,
      "Targa Sequence":13,WAV:14},
    "Include Project Link": "bool", "Include Source XMP Metadata": "bool", "Lock Aspect Ratio": "bool",
    "Output Audio": {Off:1,On:2,Auto:3},
    "Output File Info": "file",
    "Post-Render Action": {None:0,Import:1,"Import & Replace Usage":2,"Set Proxy":3},
    Resize: "bool", "Resize Quality": {Low:0,High:1}, "Resize to": "size",
    "Starting #": "int", "Use Comp Frame Number": "bool", "Use Region of Interest": "bool", "Video Output": "bool"
  };
  var READ_ONLY = {"Use comp's frame rate":1, Channels:1, Color:1, Depth:1, Format:1};
  var RESOLUTIONS = {"0,0":"Current Settings","1,1":"Full","2,2":"Half","3,3":"Third","4,4":"Quarter"};
  // What a movie file or a picture does not have, or what is off, is not
  // among the _SETTABLE ones.
  var ONLY_WITH = {"Crop Bottom":"Crop","Crop Left":"Crop","Crop Right":"Crop","Crop Top":"Crop","Use Region of Interest":"Crop",
    "Lock Aspect Ratio":"Resize","Resize Quality":"Resize","Resize to":"Resize"};
  // Settings with nothing of the result in them, by the member that keeps them.
  var KEPT = {"Disk Cache":"RenderQueueItem Disk Cache","Include Project Link":"OutputModule Include Project Link",
    "Include Source XMP Metadata":"OutputModule.includeSourceXMP"};

  function fail(why) { throw new Error("After Effects error: " + why); }
  function wordOf(kind, n) { for (var w in kind) if (kind[w] === n) return w; return String(n); }
  // 4 → "4.0", 0.50999348958 → "0.50999349".
  function decimal(n) { var t = String(parseFloat(n.toPrecision(8))); return /[.e]/.test(t) ? t : t + ".0"; }
  function written(name, kind, v) {
    if (typeof kind === "object") return wordOf(kind, v);
    if (kind === "double") return decimal(v);
    if (name === "Resolution" && RESOLUTIONS[v.x + "," + v.y]) return RESOLUTIONS[v.x + "," + v.y];
    return typeof v === "object" ? v : String(v);
  }
  function spec(kind) {
    var types = {bool:"bool",int:"int",double:"double",size:'{"x": <int>, "y": <int>}',
      file:{"Full Flat Path":"string","Base Path":"string","Subfolder Path":"string","File Name":"string","File Template":"string"}};
    if (typeof kind !== "object") return {type:types[kind]};
    var enums = {}, back = {}, all = [];
    for (var w in kind) { enums[w] = kind[w]; back[kind[w]] = w; all.push(kind[w]); }
    return {type:"int", enums:enums, "enums-reverse":back, range:[Math.min.apply(null, all), Math.max.apply(null, all)]};
  }
  function settable(name, now, table) {
    if (READ_ONLY[name] || name === "3:2 Pulldown") return false;
    if (table === RENDER_SETTINGS) return !(name === "Time Span" && now[name] === 2);
    if (ONLY_WITH[name]) return now[ONLY_WITH[name]];
    var picture = [4,6,7,12].indexOf(now.Format) >= 0;
    if (name === "Use Comp Frame Number") return picture;
    return name !== "Starting #" || picture && !now["Use Comp Frame Number"];
  }
  function current(o) {
    var now = o._row().settings;
    for (var name in KEPT) if (name in now) now[name] = g.__kept.get(o, KEPT[name], now[name]);
    return now;
  }
  function getSettings(o, table, format) {
    var F = g.GetSettingsFormat, now = current(o), out = {};
    if (format === undefined) format = F.STRING;
    if ([F.SPEC, F.NUMBER, F.NUMBER_SETTABLE, F.STRING, F.STRING_SETTABLE].indexOf(format) < 0)
      fail("Unable to call \u201cgetSettings\u201d because of parameter 1. The enum is of the incorrect type.");
    Object.keys(table).forEach(function (name) {
      if ((format === F.NUMBER_SETTABLE || format === F.STRING_SETTABLE) && !settable(name, now, table)) return;
      out[name] = format === F.SPEC ? spec(table[name]) :
        format === F.NUMBER || format === F.NUMBER_SETTABLE ? now[name] : written(name, table[name], now[name]);
    });
    return out;
  }
  function getSetting(o, table, name) {
    if (!(name in table)) fail("Invalid Key: <" + name + ">");
    var v = current(o)[name];
    if (typeof v !== "object") return table[name] === "double" ? decimal(v) : String(v);
    return "({" + Object.keys(v).map(function (k) {return JSON.stringify(k) + ":" + JSON.stringify(v[k]);}).join(",") + "})";
  }
  // A value as the number, truth or size `setSettings` means by it.
  function meant(name, kind, v) {
    var bad = function () { fail("Invalid Value: <" + v + "> for key: <" + name + ">"); };
    if (READ_ONLY[name]) fail("Invalid Value for key: <" + name + ">.  Property is read-only");
    if (kind === "bool") {
      if (typeof v === "string") { if (!/^(true|false)$/i.test(v)) bad(); return v.toLowerCase() === "true"; }
      return !!v;
    }
    if (kind === "file") {
      if (v === null || typeof v !== "object") bad();
      return v;
    }
    if (kind === "size") {
      if (typeof v === "string") {
        for (var r in RESOLUTIONS) if (name === "Resolution" && RESOLUTIONS[r] === v) v = r;
        v = v.split(",");
      }
      var x = Array.isArray(v) ? v[0] : v && v.x, y = Array.isArray(v) ? v[1] : v && v.y;
      if (!(Number(x) >= 0 && Number(y) >= 0)) bad();
      return {x:Math.floor(Number(x)), y:Math.floor(Number(y))};
    }
    if (typeof kind === "object" && typeof v === "string" && v in kind) v = kind[v];
    var n = typeof v === "boolean" ? NaN : parseFloat(v);
    if (!isFinite(n)) bad();
    if (typeof kind === "object" && wordOf(kind, n) === String(n) || name === "Time Span" && n === 2) bad();
    if (kind === "int" && (n % 1 !== 0 || /^Crop/.test(name) && n < 0)) bad();
    return n;
  }
  function setSettings(o, table, values) {
    if (values === null || typeof values !== "object") return;
    var set = {}, any = false;
    Object.keys(values).sort().forEach(function (name) {
      if (!(name in table)) fail("Invalid Key: <" + name + "> (Ignored Value: <" + values[name] + ">)");
      var v = meant(name, table[name], values[name]);
      if (KEPT[name]) { g.__kept.set(o, KEPT[name], v); return; }
      set[name] = v;
      any = true;
    });
    if (any) o._set(set);
  }
  // The members a queue item and an output module both have.
  function shared(proto, table, templates) {
    proto.getSettings = function (format) {return getSettings(this, table, format);};
    proto.getSetting = function (name) {return getSetting(this, table, name);};
    proto.setSettings = function (values) {setSettings(this, table, values);};
    proto.setSetting = function (name, value) {var o = {}; o[name] = value; setSettings(this, table, o);};
    proto.applyTemplate = function (name) {this._set({template:String(name)});};
    Object.defineProperty(proto, "templates", {configurable:true, get:function () {return host("queueTemplates")[templates];}});
  }
  function enumValue(name, first, count, v) {
    if (typeof v !== "number" || !(v >= first && v < first + count) || v % 1 !== 0)
      fail("Unable to set \u201c" + name + "\u201d. The enum is of the incorrect type.");
    return v - first;
  }
  function seconds(name, v) {
    var n = parseFloat(v);
    if (!isFinite(n)) fail("Unable to set \u201c" + name + "\u201d. " + v + " is not a number.");
    var set = {}; set[name] = n;
    return set;
  }

  function RenderQueueItem(id) { Object.defineProperty(this, "_id", {value:id}); }
  RenderQueueItem.prototype = {
    constructor: RenderQueueItem,
    _row:function () {return row(this._id);},
    _set:function (values) {host("queueSet",{id:this._id,set:values});},
    get comp() {return new CompItem(this._row().comp);},
    get render() {return this._row().render;},
    set render(v) {this._set({render:!!v});},
    get status() {return this._row().status;},
    get startTime() {var t = this._row().started; return t === null ? null : new Date(t);},
    get elapsedSeconds() {return this._row().elapsed;},
    get comment() {return this._row().comment;},
    set comment(v) {this._set({comment:String(v)});},
    get logType() {return 3212 + this._row().log;},
    set logType(v) {this._set({log:enumValue("logType",3212,3,v)});},
    get queueItemNotify() {return this._row().notify;},
    set queueItemNotify(v) {this._set({notify:!!v});},
    get skipFrames() {return this._row().skip;},
    set skipFrames(v) {
      if (typeof v !== "number" || !(v >= 0) || v % 1 !== 0) fail("Unable to set \u201cskipFrames\u201d. " + v + " is not an unsigned integer.");
      if (v > 99) fail("Unable to set \u201cskipFrames\u201d. Value " + v + " out of range 0 to 99.");
      this._set({skip:v});
    },
    get timeSpanStart() {return this._row().settings["Time Span Start"];},
    set timeSpanStart(v) {this._set(seconds("timeSpanStart",v));},
    get timeSpanDuration() {return this._row().settings["Time Span Duration"];},
    set timeSpanDuration(v) {this._set(seconds("timeSpanDuration",v));},
    get numOutputModules() {return this._row().outputs.length;},
    outputModule:function (i) {
      var count = this.numOutputModules;
      if (!Number.isInteger(i) || i < 1 || i > count)
        fail("Unable to call \u201coutputModule\u201d because of parameter 1. Value " + i + " out of range 1 to " + count + ".");
      return new OutputModule(this._id, i - 1);
    },
    get outputModules() {
      var item = this;
      return __lib.indexed({add:function () {return item.outputModule(host("queueAddOutput",{id:item._id}));},
        get length() {return item.numOutputModules;}}, function (i) {return item.outputModule(i);});
    },
    duplicate:function () {return queueItem(host("queueDuplicate",{id:this._id}));},
    saveAsTemplate:function (name) {host("queueSaveTemplate",{id:this._id,name:String(name)});},
    // Called when a render the script waits for leaves the item otherwise.
    get onStatusChanged() {return watchers[this._id];},
    set onStatusChanged(f) {watchers[this._id] = f;},
    remove:function () {host("queueRemove",{id:this._id});}
  };
  shared(RenderQueueItem.prototype, RENDER_SETTINGS, "render");
  function OutputModule(id, index) { Object.defineProperties(this, {_id:{value:id}, _index:{value:index}}); }
  OutputModule.prototype = {
    constructor: OutputModule,
    _row:function () {
      var out = row(this._id).outputs[this._index];
      if (!out) throw Error("output module was removed");
      return out;
    },
    _set:function (values) {host("queueSet",{id:this._id,module:this._index,set:values});},
    get name() {return this._row().name;},
    get file() {var p=this._row().file;return p ? new File(p) : null;},
    set file(v) {
      if (!(v instanceof File || v instanceof Folder)) fail("Unable to set \u201cfile\u201d. " + v + " is not a file or folder object.");
      this._set({path:v.fsName});
    },
    get postRenderAction() {return 3612 + this._row().settings["Post-Render Action"];},
    set postRenderAction(v) {this._set({"Post-Render Action":enumValue("postRenderAction",3612,4,v)});},
    saveAsTemplate:function (name) {host("queueSaveTemplate",{id:this._id,module:this._index,name:String(name)});},
    remove:function () {this._set({remove:true});}
  };
  shared(OutputModule.prototype, OUTPUT_SETTINGS, "output");
  g.RenderQueue = RenderQueue;
  g.RenderQueueItem = RenderQueueItem;
  g.OutputModule = OutputModule;
  // By item: what a script has called when its status changes.
  var watchers = {};
  function queueItem(id) { return new RenderQueueItem(id); }
  var queue = {
    get rendering() {return host("queueRunning");},
    render:function () {
      var before = {};
      host("queueItems").forEach(function (r) {before[r.id] = r.status;});
      desktop("render");
      host("queueItems").forEach(function (r) {
        if (typeof watchers[r.id] === "function" && r.status !== before[r.id]) watchers[r.id].call(queueItem(r.id));
      });
    },
    showWindow:function (show) {
      if (show === undefined) fail("Unable to call \u201cshowWindow\u201d because the call requires 1 parameter.");
      host("post", {op:"queueWindow", args:{show:!!show}});
    },
    stopRendering:function () {host("queueStop");},
    pauseRendering:function (pause) {
      if (pause && this.rendering) throw new Error("RenderQueue.pauseRendering is not supported by BAE scripting yet");
    },
    get numItems() {return host("queueItems").length;},
    item:function (i) {var r=host("queueItems")[i-1];return r ? queueItem(r.id) : null;},
    get items() {
      return __lib.indexed({add:function (comp) {return queueItem(host("queueAdd",{comp:comp._p}));},
        get length() {return queue.numItems;}},function (i) {return queue.item(i);});
    }
  };
  Object.setPrototypeOf(queue, RenderQueue.prototype);
  project.renderQueue = queue;
})(globalThis);

// ExtendScript file and project services supplied by the application.
(function (g) {
  "use strict";
  function host(op, args) {
    if (typeof __hostValue === "function") return __hostValue("application", {op:op,args:args || {}});
    return JSON.parse(__host("application", JSON.stringify({op:op,args:args || {}})));
  }
  function desktop(op, args) {
    if (typeof __uiWait !== "function") throw new Error(op + " requires the application window");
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
  function ImportOptions(file) {this.file = file || null; this.sequence = false;}
  [["importAs", 3813], ["forceAlphabetical", false], ["rangeStart", 0], ["rangeEnd", 0]].forEach(function (d) {
    Object.defineProperty(ImportOptions.prototype, d[0], {
      get:function () {return d[1];},
      set:function (v) {if (v !== d[1]) throw new Error("ImportOptions." + d[0] + " = " + v + " is not supported by BAE scripting yet");}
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
    return new FootageItem(host("import",{path:options.file.fsName,sequence:!!options.sequence}));
  };
  Object.defineProperty(project,"file",{get:function () {
    var path = host("projectFile");return path ? new File(path) : null;
  }});
  project.save = function (file) { desktop("save",{path:file ? file.fsName : null}); };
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
  // As the Quit command: the app asks about unsaved changes (AE 26.2 too).
  g.app.quit = function () { host("quit"); };
  function row(id) {
    var data=host("queueItems").find(function (r) {return r.id === id;});
    if (!data) throw Error("render queue item was removed");return data;
  }
  function RenderQueue() {}
  function RenderQueueItem(id) { Object.defineProperty(this, "_id", {value:id}); }
  RenderQueueItem.prototype = {
    constructor: RenderQueueItem,
    get comp() {return new CompItem(row(this._id).comp);},
    get render() {return row(this._id).render;},
    set render(v) {host("queueSet",{id:this._id,render:!!v});},
    get numOutputModules() {return row(this._id).outputs.length;},
    outputModule:function (i) {
      if (!Number.isInteger(i) || i < 1 || i > this.numOutputModules) throw RangeError("invalid output module index");
      return new OutputModule(this._id, i - 1);
    },
    remove:function () {host("queueRemove",{id:this._id});}
  };
  function OutputModule(id, index) { Object.defineProperties(this, {_id:{value:id}, _index:{value:index}}); }
  OutputModule.prototype = {
    constructor: OutputModule,
    get file() {var p=row(this._id).outputs[this._index];return p ? new File(p) : null;},
    set file(v) {host("queueSet",{id:this._id,module:this._index,path:v.fsName});}
  };
  g.RenderQueue = RenderQueue;
  g.RenderQueueItem = RenderQueueItem;
  g.OutputModule = OutputModule;
  function queueItem(id) { return new RenderQueueItem(id); }
  var queue = {
    get rendering() {return host("queueRunning");},
    render:function () {desktop("render");},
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

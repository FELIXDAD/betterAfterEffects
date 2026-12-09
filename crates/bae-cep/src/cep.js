// BAE's window.cep (cep.fs, cep.encoding, cep.util) for every CEP page, and
// for pages whose manifest asks for Node (--enable-nodejs) a stand-in for
// Node's fs, path and os modules. File calls are synchronous requests to
// BAE (`BAE.hostOrigin + "/__host/…"`), which answers with CEP's
// {err, data}.
(function (BAE) {
  "use strict";

  // CEP's pages are file: pages, so with --allow-file-access-from-files
  // they read other files by file: URL (XHR, fetch). BAE's pages are not:
  // such URLs are read through BAE instead.
  if (BAE.fileAccess) {
    var fileUrl = function (url) {
      var match = /^file:(\/\/[^?#]*)/i.exec(String(url));
      if (!match) {
        return null;
      }
      var path = match[1];
      if (path.indexOf("///") === 0) {
        path = path.substring(2);
        if (/^\/[A-Za-z]:/.test(path)) {
          path = path.substring(1);
        }
      }
      try {
        path = decodeURIComponent(path);
      } catch (error) {}
      return BAE.hostOrigin + "/__file/" + encodeURIComponent(path);
    };
    var open = XMLHttpRequest.prototype.open;
    XMLHttpRequest.prototype.open = function (method, url) {
      var args = Array.prototype.slice.call(arguments);
      args[1] = fileUrl(url) || url;
      return open.apply(this, args);
    };
    var fetchUrl = window.fetch;
    window.fetch = function (input, init) {
      var url = typeof input === "string" ? input : input && input.url;
      var local = fileUrl(url);
      return fetchUrl.call(window, local || input, init);
    };
  }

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

  var cep = (window.cep = window.cep || {});
  cep.encoding = {
    UTF8: "UTF-8",
    Base64: "Base64",
    convertion: {
      utf8_to_b64: function (text) {
        return window.btoa(unescape(encodeURIComponent(text)));
      },
      b64_to_utf8: function (base64) {
        return decodeURIComponent(escape(window.atob(base64)));
      },
      binary_to_b64: function (binary) {
        return window.btoa(binary);
      },
      b64_to_binary: function (base64) {
        return window.atob(base64);
      },
      ascii_to_b64: function (ascii) {
        return window.btoa(ascii);
      },
    },
  };
  cep.fs = {
    NO_ERROR: 0,
    ERR_UNKNOWN: 1,
    ERR_INVALID_PARAMS: 2,
    ERR_NOT_FOUND: 3,
    ERR_CANT_READ: 4,
    ERR_UNSUPPORTED_ENCODING: 5,
    ERR_CANT_WRITE: 6,
    ERR_OUT_OF_SPACE: 7,
    ERR_NOT_FILE: 8,
    ERR_NOT_DIRECTORY: 9,
    ERR_FILE_EXISTS: 10,
    readFile: function (path, encoding) {
      return fs("readFile", { path: String(path), encoding: encoding });
    },
    writeFile: function (path, data, encoding) {
      return fs("writeFile", { path: String(path), data: String(data), encoding: encoding });
    },
    makedir: function (path) {
      return fs("makedir", { path: String(path) });
    },
    rename: function (oldPath, newPath) {
      return fs("rename", { from: String(oldPath), to: String(newPath) });
    },
    readdir: function (path) {
      return fs("readdir", { path: String(path) });
    },
    stat: function (path) {
      var result = fs("stat", { path: String(path) });
      if (result.err === 0) {
        var s = result.data;
        result.data = {
          isFile: function () {
            return s.isFile;
          },
          isDirectory: function () {
            return s.isDirectory;
          },
          mtime: new Date(s.mtime),
          size: s.size,
        };
      }
      return result;
    },
    deleteFile: function (path) {
      return fs("deleteFile", { path: String(path) });
    },
    chmod: function (path, mode) {
      return fs("chmod", { path: String(path), mode: mode });
    },
    showOpenDialog: function (allowMultiple, chooseDirectory, title, initialPath, fileTypes) {
      return host("dialog/open", {
        allowMultiple: !!allowMultiple,
        chooseDirectory: !!chooseDirectory,
        title: title || "",
        initialPath: initialPath || "",
        fileTypes: fileTypes || [],
      });
    },
    showOpenDialogEx: function (allowMultiple, chooseDirectory, title, initialPath, fileTypes, friendlyFilePrefix) {
      return host("dialog/open", {
        allowMultiple: !!allowMultiple,
        chooseDirectory: !!chooseDirectory,
        title: title || "",
        initialPath: initialPath || "",
        fileTypes: fileTypes || [],
        friendlyFilePrefix: friendlyFilePrefix || "",
      });
    },
    showSaveDialogEx: function (title, initialPath, fileTypes, defaultName, friendlyFilePrefix) {
      return host("dialog/save", {
        title: title || "",
        initialPath: initialPath || "",
        fileTypes: fileTypes || [],
        defaultName: defaultName || "",
        friendlyFilePrefix: friendlyFilePrefix || "",
      });
    },
  };
  var unloadCallbacks = [];
  cep.util = {
    NO_ERROR: 0,
    ERR_UNKNOWN: 1,
    ERR_INVALID_PARAMS: 2,
    ERR_INVALID_URL: 201,
    openURLInDefaultBrowser: function (url) {
      return host("util/openURL", { url: String(url) });
    },
    registerExtensionUnloadCallback: function (callback) {
      if (typeof callback === "function") {
        unloadCallbacks.push(callback);
      }
    },
    storeProxyCredentials: function () {},
  };
  window.addEventListener("beforeunload", function () {
    unloadCallbacks.forEach(function (callback) {
      callback();
    });
  });

  // Programs a page starts: their output arrives through
  // window.__bae_cep.process(pid, kind, data), kept until a callback asks.
  var programs = {};
  function program(pid) {
    return (programs[pid] = programs[pid] || { stdout: null, stderr: null, quit: null, queue: [] });
  }
  window.__bae_cep.process = function (pid, kind, data) {
    var p = program(pid);
    if (p[kind]) {
      p[kind](data);
    } else {
      p.queue.push([kind, data]);
    }
  };
  function listen(pid, kind, callback) {
    var p = program(pid);
    p[kind] = callback;
    p.queue = p.queue.filter(function (item) {
      if (item[0] !== kind) {
        return true;
      }
      callback(item[1]);
      return false;
    });
    return { err: 0 };
  }
  cep.process = {
    createProcess: function () {
      return host("process/create", { args: Array.prototype.map.call(arguments, String) });
    },
    stdout: function (pid, callback) {
      return listen(pid, "stdout", callback);
    },
    stderr: function (pid, callback) {
      return listen(pid, "stderr", callback);
    },
    onquit: function (pid, callback) {
      return listen(pid, "quit", callback);
    },
    isRunning: function (pid) {
      return host("process/isRunning", { pid: pid });
    },
    terminate: function (pid) {
      return host("process/terminate", { pid: pid });
    },
    waitfor: function (pid) {
      return host("process/waitfor", { pid: pid });
    },
    stdin: function (pid, data) {
      return host("process/stdin", { pid: pid, data: String(data) });
    },
    getWorkingDirectory: function () {
      return { err: 0, data: BAE.extensionFolder };
    },
  };

  if (!BAE.node) {
    return;
  }

  // ---- Node stand-ins (--enable-nodejs) ----
  var windows = BAE.platform === "win32";
  var sep = windows ? "\\" : "/";

  function nodeError(code, syscall, path) {
    var names = { 3: "ENOENT", 4: "EACCES", 6: "EACCES", 8: "EISDIR", 9: "ENOTDIR", 10: "EEXIST" };
    var name = names[code] || "EIO";
    var error = new Error(name + ": " + syscall + " '" + path + "'");
    error.code = name;
    error.syscall = syscall;
    error.path = path;
    return error;
  }

  function encodingOf(options) {
    var encoding = typeof options === "string" ? options : options && options.encoding;
    return encoding ? String(encoding).toLowerCase().replace("utf-8", "utf8") : null;
  }

  // A minimal Buffer: bytes with toString("utf8" | "base64").
  function bytesOf(base64) {
    var text = atob(base64);
    var bytes = new Uint8Array(text.length);
    for (var i = 0; i < text.length; i++) {
      bytes[i] = text.charCodeAt(i);
    }
    bytes.toString = function (encoding) {
      if (String(encoding).toLowerCase() === "base64") {
        return base64;
      }
      return new TextDecoder("utf-8").decode(this);
    };
    return bytes;
  }

  function base64Of(bytes) {
    var text = "";
    for (var i = 0; i < bytes.length; i++) {
      text += String.fromCharCode(bytes[i]);
    }
    return btoa(text);
  }

  function check(result, syscall, path) {
    if (result.err !== 0) {
      throw nodeError(result.err, syscall, path);
    }
    return result.data;
  }

  var nodeFs = {
    readFileSync: function (path, options) {
      var encoding = encodingOf(options);
      var data = check(fs("readFile", { path: String(path), encoding: encoding === "utf8" ? "UTF-8" : "Base64" }), "open", path);
      if (encoding === "utf8") {
        return data;
      }
      return encoding === "base64" ? data : bytesOf(data);
    },
    writeFileSync: function (path, data, options) {
      var args = { path: String(path) };
      if (data instanceof Uint8Array) {
        args.data = base64Of(data);
        args.encoding = "Base64";
      } else {
        args.data = String(data);
        args.encoding = encodingOf(options) === "base64" ? "Base64" : "UTF-8";
      }
      check(fs("writeFile", args), "open", path);
    },
    existsSync: function (path) {
      return fs("stat", { path: String(path) }).err === 0;
    },
    statSync: function (path) {
      var s = check(fs("stat", { path: String(path) }), "stat", path);
      return {
        isFile: function () {
          return s.isFile;
        },
        isDirectory: function () {
          return s.isDirectory;
        },
        size: s.size,
        mtime: new Date(s.mtime),
        mtimeMs: s.mtime,
      };
    },
    readdirSync: function (path) {
      return check(fs("readdir", { path: String(path) }), "scandir", path);
    },
    mkdirSync: function (path) {
      check(fs("makedir", { path: String(path) }), "mkdir", path);
    },
    unlinkSync: function (path) {
      check(fs("deleteFile", { path: String(path) }), "unlink", path);
    },
    renameSync: function (from, to) {
      check(fs("rename", { from: String(from), to: String(to) }), "rename", from);
    },
  };
  // The callback forms run the synchronous ones and answer on a later turn.
  ["readFile", "writeFile", "stat", "readdir", "mkdir", "unlink", "rename"].forEach(function (name) {
    nodeFs[name] = function () {
      var args = Array.prototype.slice.call(arguments);
      var callback = typeof args[args.length - 1] === "function" ? args.pop() : function () {};
      setTimeout(function () {
        try {
          callback(null, nodeFs[name + "Sync"].apply(null, args));
        } catch (error) {
          callback(error);
        }
      }, 0);
    };
  });
  nodeFs.exists = function (path, callback) {
    setTimeout(function () {
      callback(nodeFs.existsSync(path));
    }, 0);
  };
  nodeFs.promises = {};
  ["readFile", "writeFile", "stat", "readdir", "mkdir", "unlink", "rename"].forEach(function (name) {
    nodeFs.promises[name] = function () {
      var args = arguments;
      return new Promise(function (resolve) {
        resolve(nodeFs[name + "Sync"].apply(null, args));
      });
    };
  });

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
      return normalize(isAbsolute(path) ? path : BAE.extensionFolder + sep + path);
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
  };
  nodePath.posix = nodePath;
  nodePath.win32 = nodePath;

  var nodeOs = {
    EOL: windows ? "\r\n" : "\n",
    platform: function () {
      return BAE.platform;
    },
    type: function () {
      return windows ? "Windows_NT" : "Darwin";
    },
    homedir: function () {
      return BAE.home;
    },
    tmpdir: function () {
      return BAE.temp;
    },
  };

  var shell = windows ? ["cmd", "/C"] : ["/bin/sh", "-c"];
  function commandError(command, code, stderr) {
    var error = new Error("Command failed: " + command + (stderr ? "\n" + stderr : ""));
    error.code = code;
    error.status = code;
    error.stderr = stderr;
    return error;
  }
  // A started program as Node shows it: stdout / stderr 'data', 'close'.
  function started(args) {
    var result = cep.process.createProcess.apply(null, args);
    if (result.err !== 0) {
      throw commandError(args.join(" "), result.err, "");
    }
    var pid = result.data;
    function emitter() {
      var handlers = {};
      return {
        on: function (event, handler) {
          (handlers[event] = handlers[event] || []).push(handler);
          return this;
        },
        emit: function (event, value) {
          (handlers[event] || []).forEach(function (handler) {
            handler(value);
          });
        },
      };
    }
    var child = emitter();
    child.pid = pid;
    child.stdout = emitter();
    child.stderr = emitter();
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
      return encodingOf(options) ? stdout : bytesOf(btoa(unescape(encodeURIComponent(stdout))));
    },
  };

  var modules = { fs: nodeFs, path: nodePath, os: nodeOs, child_process: childProcess };
  window.require = function (name) {
    var module = modules[String(name).replace(/^node:/, "")];
    if (!module) {
      throw new Error("Cannot find module '" + name + "' (BAE offers fs, path, os and child_process to CEP panels)");
    }
    return module;
  };
  window.process = window.process || {
    platform: BAE.platform,
    env: {},
    argv: [],
    versions: {},
    cwd: function () {
      return BAE.extensionFolder;
    },
  };
  window.__dirname = BAE.pageFolder;
  window.__filename = BAE.pageFile;
})(BAE_CONSTANTS);

// BAE's window.cep (cep.fs, cep.encoding, cep.process, cep.util) for every
// CEP page (pages whose manifest asks for Node also get node.js). File calls
// are synchronous requests to BAE (`BAE.hostOrigin + "/__host/…"`), which
// answers with CEP's {err, data}.
(function (BAE) {
  "use strict";
  if (location.href.replace(/[^\/]*$/, "") === BAE.hostOrigin.replace(/[^\/]*$/, "")) {
    // The page that gives BAE what older versions kept (`Message::Stored`).
    return;
  }

  // XHR and fetch of a file: page reach no files, not even its own. BAE reads those of
  // the extension for it, and with --allow-file-access-from-files any other.
  {
    var folder = String(BAE.extensionFolder).replace(/\\/g, "/").replace(/\/$/, "") + "/";
    var fileUrl = function (url) {
      var match = null;
      try {
        match = /^file:(\/\/[^?#]*)/i.exec(new URL(String(url), document.baseURI).href);
      } catch (error) {}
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
      if (path.toLowerCase().indexOf(folder.toLowerCase()) === 0) {
        return BAE.hostOrigin + "/" + path.substring(folder.length).split("/").map(encodeURIComponent).join("/");
      }
      return BAE.fileAccess ? BAE.hostOrigin + "/__file/" + encodeURIComponent(path) : null;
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

  // What the pages kept while BAE served all of them (up to 0.2.4).
  try {
    var kept = (location.protocol === "file:" && host("stored/take").data) || {};
    Object.keys(kept).forEach(function (key) {
      if (localStorage.getItem(key) === null) {
        localStorage.setItem(key, kept[key]);
      }
    });
  } catch (error) {}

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
      b64_to_ascii: function (base64) {
        return window.atob(base64);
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
    DEPRECATED_API: 202,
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
  // (node_more.js waits for it.)
  window.__bae_cep.processClosed = function (pid, callback) {
    listen(pid, "closed", callback);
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
    ERR_EXCEED_MAX_NUM_PROCESS: 101,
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
})(BAE_CONSTANTS);

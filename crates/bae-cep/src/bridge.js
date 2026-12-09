// BAE's window.__adobe_cep__: what CSInterface.js calls in a CEP panel.
// `BAE` holds the answers known when the page loads (host environment,
// system paths, extensions, resource bundle); everything else goes to BAE
// through window.ipc.postMessage and comes back through window.__bae_cep.
(function (BAE) {
  "use strict";
  if (window.__adobe_cep__) {
    return;
  }
  var post = function (message) {
    window.ipc.postMessage(JSON.stringify(message));
  };
  var callbacks = {};
  var nextCallback = 1;
  var listeners = {};
  var environment = BAE.hostEnvironment;
  var title = BAE.title;
  var scaleHandler = null;

  function remember(fn) {
    if (typeof fn !== "function") {
      return 0;
    }
    var id = nextCallback++;
    callbacks[id] = fn;
    return id;
  }

  function deliver(event) {
    var list = (listeners[event.type] || []).slice();
    for (var i = 0; i < list.length; i++) {
      try {
        if (list[i].obj) {
          list[i].fn.call(list[i].obj, event);
        } else {
          list[i].fn(event);
        }
      } catch (error) {
        console.error(error);
      }
    }
  }

  // BAE calls these (WebView.evaluate_script).
  window.__bae_cep = {
    reply: function (id, result) {
      var fn = callbacks[id];
      delete callbacks[id];
      if (fn) {
        fn(result);
      }
    },
    dispatch: function (event) {
      deliver(event);
    },
    environment: function (json) {
      environment = json;
    },
    scale: function (factor) {
      if (scaleHandler) {
        scaleHandler(factor);
      }
    },
  };

  function eventData(data) {
    if (data === undefined || data === null) {
      return "";
    }
    return typeof data === "object" ? JSON.stringify(data) : String(data);
  }

  function extensionsMatching(ids) {
    if (typeof ids === "string" && ids) {
      try {
        ids = JSON.parse(ids);
      } catch (error) {
        ids = [ids];
      }
    }
    var list = BAE.extensions;
    if (Array.isArray(ids) && ids.length) {
      list = list.filter(function (e) {
        return ids.indexOf(e.id) >= 0;
      });
    }
    return JSON.stringify(list);
  }

  window.__adobe_cep__ = {
    getHostEnvironment: function () {
      return environment;
    },
    evalScript: function (script, callback) {
      post({ op: "eval", id: remember(callback), script: String(script) });
    },
    addEventListener: function (type, fn, obj) {
      (listeners[type] = listeners[type] || []).push({ fn: fn, obj: obj });
    },
    removeEventListener: function (type, fn, obj) {
      var list = listeners[type];
      if (list) {
        listeners[type] = list.filter(function (l) {
          return !(l.fn === fn && l.obj === obj);
        });
      }
    },
    dispatchEvent: function (event) {
      post({
        op: "event",
        event: {
          type: String(event.type),
          scope: event.scope || "APPLICATION",
          appId: event.appId || "",
          extensionId: event.extensionId || BAE.extensionId,
          data: eventData(event.data),
        },
      });
    },
    requestOpenExtension: function (id, params) {
      post({ op: "open", extension: String(id), params: params === undefined ? "" : String(params) });
    },
    closeExtension: function () {
      post({ op: "close" });
    },
    getExtensionId: function () {
      return BAE.extensionId;
    },
    getExtensions: function (ids) {
      return extensionsMatching(ids);
    },
    getSystemPath: function (type) {
      return BAE.systemPaths[type] || "";
    },
    getCurrentApiVersion: function () {
      return BAE.apiVersion;
    },
    initResourceBundle: function () {
      return JSON.stringify(BAE.resourceBundle);
    },
    getScaleFactor: function () {
      return window.devicePixelRatio || 1;
    },
    getMonitorScaleFactor: function () {
      return window.devicePixelRatio || 1;
    },
    setScaleFactorChangedHandler: function (handler) {
      scaleHandler = typeof handler === "function" ? handler : null;
    },
    getNetworkPreferences: function () {
      return JSON.stringify({});
    },
    getCurrentImsUserId: function () {
      return "";
    },
    dumpInstallationInfo: function () {
      return "";
    },
    resizeContent: function () {},
    setPanelFlyoutMenu: function () {},
    invokeSync: function (command, data) {
      switch (command) {
        case "isWindowVisible":
          return "true";
        case "getWindowTitle":
          return title;
        case "setWindowTitle":
          title = String(data);
          post({ op: "title", title: title });
          return "";
        default:
          return "";
      }
    },
    invokeAsync: function (command, data, callback) {
      if (typeof callback === "function") {
        setTimeout(function () {
          callback("");
        }, 0);
      }
    },
  };
})(BAE_CONSTANTS);

/* Talks to BAE. While it runs, a file of the user's says at which port of this computer it
   listens, and the word it wants to hear. Nothing leaves the computer. */
(function (g) {
  'use strict';
  function stateFile(userData) {
    // Windows: the state folder is in Local, not in Roaming.
    return String(userData).replace(/\\/g, '/').replace(/\/$/, '').replace(/\/Roaming$/i, '/Local') + '/BAE/State/premiere-link.json';
  }
  /* `read`: the text of a file, or null. */
  function Bae(read, userData, fetch) {
    var link = null;
    function find() {
      try {
        var info = JSON.parse(read(stateFile(userData)));
        return info.port > 0 && info.token ? info : null;
      } catch (error) { return null; }
    }
    /* Resolves to the answer; to null where BAE is not there. An answer with `error` is one. */
    this.ask = function (what, more, limit) {
      link = link || find();
      if (!link) { return Promise.resolve(null); }
      var abort = new AbortController(), timer = setTimeout(function () { abort.abort(); }, limit || 3000);
      var body = Object.assign({token: link.token, 'do': what}, more);
      // (Plain text is a request a page may make without asking first.)
      return fetch('http://127.0.0.1:' + link.port + '/link', {
        method: 'POST', headers: {'Content-Type': 'text/plain'}, body: JSON.stringify(body), signal: abort.signal
      }).then(function (reply) {
        if (!reply.ok) { throw new Error(String(reply.status)); }
        return reply.json();
      }).then(function (reply) { clearTimeout(timer); return reply; }, function () {
        // Closed, or started anew with another port.
        clearTimeout(timer);
        link = null;
        return null;
      });
    };
  }
  g.BaeLink = {Bae: Bae, stateFile: stateFile};
}(typeof window === 'undefined' ? module.exports : window));

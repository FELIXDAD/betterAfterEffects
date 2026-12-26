/* Keeps Premiere's timeline and BAE's comps together. Knows nothing of the page: `bae.ask` asks
   BAE, `host` calls a function of host.jsx, `show` tells the user. */
(function (g) {
  'use strict';
  /* What `show` is told: idle, no-bae, no-sequence, waiting, rendering {name, done, total},
     sending, done {what, name}, failed {why}. */
  function Sync(bae, host, show) {
    var self = this;
    /* Newer movies take the place of the ones in the project by themselves. */
    this.auto = true;
    /* Comps that are to go on the timeline when their movie is there: {id, at, cover}. */
    var wanted = [];
    /* By comp: the movie Premiere was given last. */
    var given = {};
    var project = null, playhead = null, busy = false, again = false;
    /* Old movies that were still in use when Premiere was closed the last time: looked at once. */
    var left = true;

    function failed(error) { show({state: 'failed', why: String(error.message || error)}); }

    function asked(reply) {
      if (!reply) { throw new Error('no-bae'); }
      if (reply.error) { throw new Error(reply.error); }
      return reply;
    }

    /* The comp that is open in BAE, at the playhead. */
    this.place = function () {
      show({state: 'sending'});
      return host('state').then(function (now) {
        if (!now.sequence) { throw new Error('no-sequence'); }
        return bae.ask('send', {}, 10000).then(asked).then(function (reply) {
          wanted.push({id: reply.id, at: now.sequence.playhead, cover: null});
          return self.look();
        });
      }).catch(failed);
    };

    /* The selected clips: a comp in BAE, and its movie above them. */
    this.take = function () {
      show({state: 'sending'});
      return bae.ask('hello').then(asked).then(function (hello) {
        if (hello.why_not) { throw new Error(hello.why_not); }
        return host('take', {file: hello.take_to});
      }).then(function (taken) {
        return bae.ask('take', taken, 60000).then(asked).then(function (reply) {
          var pictures = taken.clips.filter(function (c) { return c.kind === 'video'; });
          var all = pictures.length ? pictures : taken.clips;
          var first = all.reduce(function (a, b) { return Number(b.start) < Number(a.start) ? b : a; });
          wanted.push({id: reply.id, at: first.start, cover: pictures, left: reply.left_out});
          return self.look();
        });
      }).catch(failed);
    };

    /* A comp's movie on the timeline. */
    function put(comp, of) {
      var ticks = Math.round(comp.frames * comp.rate[1] / comp.rate[0] * 254016000000);
      return host('place', {file: comp.file, name: comp.name, at: of.at, duration: String(ticks)}).then(function () {
        given[comp.id] = comp.file;
        return of.cover && of.cover.length ? host('cover', {clips: of.cover}) : null;
      }).then(function () { show({state: 'done', what: 'placed', name: comp.name, left: of.left || []}); });
    }

    /* The newer movie instead of the ones before; those can go then. */
    function change(comp) {
      if (given[comp.id] === comp.file || !comp.old.length) { given[comp.id] = comp.file; return null; }
      return host('used', {files: comp.old}).then(function (used) {
        if (!used.length) { return false; }
        return host('swap', {files: used.map(function (f) { return {from: f, to: comp.file}; })}).then(function (done) {
          var left = done.filter(function (d) { return d.items && !d.done; });
          if (left.length) { throw new Error('Premiere: ' + left[0].from); }
          return true;
        });
      }).then(function (changed) {
        given[comp.id] = comp.file;
        if (changed) { show({state: 'done', what: 'changed', name: comp.name}); }
        return changed;
      });
    }

    function each(all, f) {
      return all.reduce(function (before, one) { return before.then(function () { return f(one); }); }, Promise.resolve());
    }

    function look(force) {
      return host('state').then(function (now) {
        var at = now.sequence ? now.sequence.id + now.sequence.playhead : null;
        // While Premiere plays nothing is changed under it.
        var plays = playhead !== null && at !== null && at !== playhead;
        playhead = at;
        if (now.id !== project) {
          if (project !== null) { wanted = []; }
          project = now.id;
          given = {};
          left = true;
        }
        return bae.ask('comps').then(function (reply) {
          if (!reply) { show({state: 'no-bae'}); return null; }
          if (reply.error) { throw new Error(reply.error); }
          var comps = reply.comps;
          var changes = 0;
          return each(comps, function (comp) {
            var state = comp.state, mine = wanted.filter(function (w) { return w.id === comp.id; })[0];
            if (state.failed && mine) {
              wanted.splice(wanted.indexOf(mine), 1);
              throw new Error(state.failed);
            }
            if (!comp.file || (mine && state !== 'ready')) { return null; }
            if (mine) { wanted.splice(wanted.indexOf(mine), 1); return put(comp, mine); }
            if ((plays || !self.auto) && !force) { return null; }
            return Promise.resolve(change(comp)).then(function (changed) { changes += changed ? 1 : 0; });
          }).then(function () {
            var files = comps.reduce(function (all, c) { return all.concat(c.old); }, []);
            if (!files.length || !(changes || left)) { return null; }
            // BAE deletes the old ones that nothing here shows any more. (Windows keeps those that
            // Premiere has had open. A project that shows none of the movies says nothing of them.)
            var now = comps.map(function (c) { return c.file; }).filter(Boolean);
            return host('used', {files: files.concat(now)}).then(function (used) {
              left = false;
              return used.length ? bae.ask('shown', {files: used}) : null;
            });
          }).then(function () {
            var at = comps.filter(function (c) { return c.state.rendering; })[0];
            if (at) { show({state: 'rendering', name: at.name, done: at.state.rendering.done, total: at.state.rendering.total}); }
            else if (wanted.length) { show({state: 'waiting'}); }
            else { show({state: 'idle', comps: comps.length, sequence: Boolean(now.sequence)}); }
          });
        });
      });
    }

    /* Once in a while. `force`: whatever is new, now. */
    this.look = function (force) {
      if (busy) { again = again || Boolean(force); return Promise.resolve(); }
      busy = true;
      return look(force).catch(failed).then(function () {
        busy = false;
        if (again) { again = false; return self.look(true); }
      });
    };
  }
  g.BaeSync = Sync;
}(typeof window === 'undefined' ? module.exports : window));

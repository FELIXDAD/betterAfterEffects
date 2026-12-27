// What BAE's panel does in Premiere: puts the movies BAE renders on the
// timeline, changes them for newer ones, and hands selected clips to BAE.
//
// ExtendScript (ES3, ASCII only). Every function answers with a string: JSON,
// or "BAE_ERROR:" and what is wrong. Times are ticks, as strings: Premiere
// counts 254016000000 a second, which a number of JavaScript does not hold
// exactly after ten hours.
(function (g) {
    "use strict";
    var BIN = "BAE";

    function quote(text) {
        return '"' + String(text).replace(/[\\"]/g, "\\$&").replace(/[\u0000-\u001f\u007f-\uffff]/g, function (c) {
            return "\\u" + ("000" + c.charCodeAt(0).toString(16)).slice(-4);
        }) + '"';
    }

    function json(v) {
        var out = [], i, k;
        if (v === null || v === undefined || typeof v === "function") { return "null"; }
        if (typeof v === "number") { return isFinite(v) ? String(v) : "null"; }
        if (typeof v === "boolean") { return String(v); }
        if (typeof v !== "object") { return quote(v); }
        if (v instanceof Array) {
            for (i = 0; i < v.length; i += 1) { out.push(json(v[i])); }
            return "[" + out.join(",") + "]";
        }
        for (k in v) {
            if (v.hasOwnProperty(k)) { out.push(quote(k) + ":" + json(v[k])); }
        }
        return "{" + out.join(",") + "}";
    }

    function open() {
        if (!app.project || !app.project.rootItem) { throw new Error("no project is open"); }
        return app.project;
    }

    function current() {
        var s = open().activeSequence;
        if (!s) { throw new Error("no sequence is open"); }
        return s;
    }

    function each(all, f) {
        var i;
        for (i = 0; i < all.numItems; i += 1) { f(all[i], i); }
    }

    /* Ticks as numbers: exact to 10 hours, close enough beyond to tell what overlaps. */
    function ticks(time) { return Number(time.ticks); }

    function tracks(sequence) {
        var out = [], i;
        for (i = 0; i < sequence.videoTracks.numTracks; i += 1) { out.push(sequence.videoTracks[i]); }
        return out;
    }

    function same(a, b) {
        function plain(p) { return String(p).replace(/^\\\\\?\\/, "").replace(/\\/g, "/").toLowerCase(); }
        return plain(a) === plain(b);
    }

    /* The items that show `file`. (findItemsMatchingMediaPath answers 0 for none.) */
    function showing(file) {
        var out = [];
        function look(item) {
            if (item.children && item.children.numItems) { each(item.children, look); }
            // 2: a bin; 3: the project itself.
            if (item.type === 2 || item.type === 3) { return; }
            try { if (same(item.getMediaPath(), file)) { out.push(item); } } catch (e) { /* has none */ }
        }
        look(open().rootItem);
        return out;
    }

    function bin() {
        var root = open().rootItem, found = null;
        each(root.children, function (c) { if (c.type === 2 && c.name === BIN) { found = c; } });
        return found || root.createBin(BIN);
    }

    function brought(file) {
        var there = showing(file);
        if (there.length) { return there[0]; }
        if (!new File(file).exists) { throw new Error("no such file: " + file); }
        app.project.importFiles([file], true, bin(), false);
        there = showing(file);
        if (!there.length) { throw new Error("Premiere did not import " + file); }
        return there[0];
    }

    /* The lowest track above everything between two times; one is added where there is none. */
    function above(sequence, from, to) {
        var all = tracks(sequence), top = -1;
        var i;
        function meets(c) { if (ticks(c.start) < to && ticks(c.end) > from) { top = i; } }
        for (i = 0; i < all.length; i += 1) { each(all[i].clips, meets); }
        if (top + 1 < all.length) { return top + 1; }
        app.enableQE();
        qe.project.getActiveSequence().addTracks(1, all.length, 0);
        if (sequence.videoTracks.numTracks <= all.length) { throw new Error("no free track, and none could be added"); }
        return all.length;
    }

    /* The lowest track of sounds that has nothing between two times; one is added where there is
       none. */
    function quiet(sequence, from, to) {
        var all = sequence.audioTracks, before = all.numTracks, i, busy;
        function meets(c) { if (ticks(c.start) < to && ticks(c.end) > from) { busy = true; } }
        for (i = 0; i < before; i += 1) {
            busy = false;
            each(all[i].clips, meets);
            if (!busy) { return i; }
        }
        app.enableQE();
        // (1: a stereo track.)
        qe.project.getActiveSequence().addTracks(0, 0, 1, 1, before);
        if (sequence.audioTracks.numTracks <= before) { throw new Error("no free track for the sound, and none could be added"); }
        return before;
    }

    var api = {
        /* What is open and where the playhead is. */
        state: function () {
            var p = open(), s = p.activeSequence, chosen;
            var out = {version: app.version, project: p.path, id: p.documentID, sequence: null};
            if (s) {
                chosen = s.getSelection();
                out.sequence = {
                    id: s.sequenceID, name: s.name, playhead: s.getPlayerPosition().ticks, frame: s.timebase,
                    width: s.frameSizeHorizontal, height: s.frameSizeVertical, selected: chosen ? chosen.length : 0
                };
            }
            return out;
        },

        /* {file, name, at, sound}: a movie on the timeline, above what is there; `sound`: it has
           some, which goes on a track that is free. `at`: ticks; the playhead's without it. */
        place: function (a) {
            var s = current(), item = brought(a.file), at = String(a.at || s.getPlayerPosition().ticks);
            var to = Number(at) + Math.max(Number(a.duration || 0), 1), track, sound = null, seconds = false, clip = null;
            function there() {
                each(s.videoTracks[track].clips, function (c) { if (Math.abs(ticks(c.start) - Number(at)) < Number(s.timebase)) { clip = c; } });
                return clip;
            }
            if (a.name) { item.name = a.name; }
            track = above(s, Number(at), to);
            if (a.sound) {
                sound = quiet(s, Number(at), to);
                s.overwriteClip(item, at, track, sound);
                // (For a sequence the manual says seconds. Ticks taken for those are beyond the end
                // of time: nothing was put anywhere then.)
                seconds = !there();
                if (seconds) { s.overwriteClip(item, String(Number(at) / 254016000000), track, sound); }
            } else {
                s.videoTracks[track].overwriteClip(item, at);
            }
            there();
            if (!clip) { throw new Error("Premiere did not put the clip on the timeline"); }
            return {track: track, sound: sound, seconds: seconds, start: clip.start.ticks, end: clip.end.ticks, item: item.nodeId};
        },

        /* {files: [{from, to}]}: the items that show `from` show `to`. Their clips keep their
           place, length and effects. */
        swap: function (a) {
            var out = [], i;
            function one(pair) {
                var items = showing(pair.from), done = 0, k;
                for (k = 0; k < items.length; k += 1) {
                    if (items[k].canChangeMediaPath() && items[k].changeMediaPath(pair.to, true) === 0) {
                        items[k].refreshMedia();
                        done += 1;
                    }
                }
                // (Some versions say nothing: what the items show now counts.)
                if (items.length && !done) { done = showing(pair.to).length; }
                return {from: pair.from, to: pair.to, items: items.length, done: done};
            }
            for (i = 0; i < a.files.length; i += 1) { out.push(one(a.files[i])); }
            return out;
        },

        /* {files: [path]}: which of them the project still has. */
        used: function (a) {
            var out = [], i;
            for (i = 0; i < a.files.length; i += 1) { if (showing(a.files[i]).length) { out.push(a.files[i]); } }
            return out;
        },

        /* {file}: the open sequence as a project of its own, and the clips that are selected.
           BAE reads it: it has what an XML leaves out. */
        take: function (a) {
            var s = current(), clips = [];
            function of(all, kind) {
                var i;
                for (i = 0; i < all.numTracks; i += 1) {
                    each(all[i].clips, function (c) {
                        if (c.isSelected()) { clips.push({kind: kind, track: i, start: c.start.ticks, end: c.end.ticks}); }
                    });
                }
            }
            of(s.videoTracks, "video");
            of(s.audioTracks, "audio");
            if (!clips.length) { throw new Error("nothing is selected"); }
            if (!s.exportAsProject(a.file) && !new File(a.file).exists) { throw new Error("Premiere could not write the sequence"); }
            return {file: a.file, sequence: s.name, clips: clips};
        },

        /* {clips: [{kind, track, start}], sound}: switched off, for what BAE made of them lies
           above; the sounds only where that has them. */
        cover: function (a) {
            var s = current(), done = 0, i;
            function one(of) {
                var all = of.kind === "video" ? s.videoTracks : s.audioTracks;
                if (of.track >= all.numTracks) { return; }
                each(all[of.track].clips, function (c) {
                    if (c.start.ticks === of.start) { c.disabled = true; done += 1; }
                });
            }
            for (i = 0; i < a.clips.length; i += 1) { if (a.clips[i].kind === "video" || a.sound) { one(a.clips[i]); } }
            return {done: done};
        }
    };

    g.BAEPremiere = {
        json: json,
        api: api,
        call: function (name, argument) {
            try {
                return json(api[name](argument || {}));
            } catch (e) {
                return "BAE_ERROR:" + String(e.message || e);
            }
        }
    };
}($.global));

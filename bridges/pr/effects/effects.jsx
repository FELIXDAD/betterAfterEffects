// Every effect and every transition Premiere has, asked of a real one: what it is called
// inside, its parameters, and what a transition makes of two pictures. The runner of ../check
// runs it in check.jsx's place: BAECheck.run(name) for each of BAECheck.steps(). ExtendScript
// (ES3, ASCII only); host.jsx first.
(function (g) {
    "use strict";
    var TICKS = 254016000000, RATE = 25, PAIR = 5, PART = 25;
    // Those to look at closely, as they are called in Chinese and in English (pack.py).
    var CLOSE = "@CLOSE@";
    var json = g.BAEPremiere.json;
    var ROOT = g.BAECheckRoot, OUT = ROOT + "/results";

    function say(e) { return String(e.message || e) + (e.line ? " (line " + e.line + ")" : ""); }
    function attempt(f) { try { return f(); } catch (e) { return {error: say(e)}; } }
    function folder(path) { var f = new Folder(path); if (!f.exists) { f.create(); } return f.fsName; }
    function onDisk(path) { return new File(path).fsName; }
    function wait(ms) { $.sleep(ms); }
    function at(time) { return Math.round(Number(time.ticks) / TICKS * 1e4) / 1e4; }

    function find(name) {
        var all = app.project.sequences, i;
        for (i = 0; i < all.numSequences; i += 1) { if (all[i].name === name) { return all[i]; } }
        throw new Error("no sequence " + name);
    }

    function show(name) {
        var s = find(name);
        app.project.openSequence(s.sequenceID);
        app.project.activeSequence = s;
        app.enableQE();
        return s;
    }

    function names(kind) {
        var all = qe.project[kind](), out = [], i;
        for (i = 0; i < all.length; i += 1) { out.push(String(all[i])); }
        return out;
    }

    /* The clip of a QE track that starts at a time. (Gaps are items there too.) */
    function clipAt(track, seconds) {
        var i, one;
        for (i = 0; i < track.numItems; i += 1) {
            one = track.getItemAt(i);
            if (one.type !== "Empty" && Math.abs(Number(one.start.ticks) / TICKS - seconds) < 0.02) { return one; }
        }
        throw new Error("no clip starts at " + seconds);
    }

    function frame(s, number, name) {
        var base = onDisk(OUT + "/frames/" + name), q, k;
        s.setPlayerPosition(String(Math.round(number * TICKS / RATE)));
        q = qe.project.getActiveSequence();
        q.exportFramePNG(q.CTI.timecode, base);
        for (k = 0; k < 120; k += 1) {
            if (new File(base + ".png").exists) { return true; }
            wait(25);
        }
        return false;
    }

    /* Whether a name is one of those to look at closely. */
    function close(name) {
        var i;
        for (i = 0; i < CLOSE.length; i += 1) { if (CLOSE[i] === name) { return true; } }
        return false;
    }

    function value(p) {
        return attempt(function () {
            var v = p.getValue();
            return v && v.length !== undefined && typeof v !== "string" ? [].concat(v).join(" ") : String(v).slice(0, 80);
        });
    }

    /* Effects first..first+PART: each on a clip of its own. */
    function effects(first) {
        var s = show("Effects"), q = qe.project.getActiveSequence().getVideoTrackAt(0), all = names("getVideoEffectList"), out = [], i;
        function one(i) {
            var said = attempt(function () { return String(clipAt(q, i).addVideoEffect(qe.project.getVideoEffectByName(all[i]))); }), c, last, k, params = [];
            c = s.videoTracks[0].clips[i];
            last = c.components[c.components.numItems - 1];
            for (k = 0; k < last.properties.numItems; k += 1) { params.push([last.properties[k].displayName, value(last.properties[k])]); }
            return {n: i, name: all[i], said: said, components: c.components.numItems, match: last.matchName, shown: last.displayName, params: params};
        }
        for (i = first; i < Math.min(first + PART, all.length); i += 1) { out.push(attempt(function () { return one(i); })); }
        return {of: all.length, effects: out};
    }

    /* A transition on the cut of pair i of a sequence; or, on a clip alone, at its beginning
       or its end. */
    function add(sequence, name, i, where) {
        var q = qe.project.getActiveSequence().getVideoTrackAt(0), t = qe.project.getVideoTransitionByName(name), start = i * PAIR;
        if (where === "in") { return String(clipAt(q, start).addTransition(t, true, "00:00:01:00", "00:00:00:00", 0, true, true)); }
        if (where === "out") { return String(clipAt(q, start).addTransition(t, false, "00:00:01:00", "00:00:00:00", 1, true, true)); }
        return String(clipAt(q, start + 2).addTransition(t, true, "00:00:01:00", "00:00:00:00", 0.5, false, true));
    }

    function transitions(sequence, first, where, all) {
        var s = show(sequence), out = [], i;
        folder(OUT + "/frames");
        function one(i) {
            var name = all[i], said = attempt(function () { return add(sequence, name, i, where); }), got = null, k, t = s.videoTracks[0].transitions, zero, which, missing = [];
            var near = i * PAIR + (where === "in" ? 0 : where === "out" ? 3 : 1.5);
            for (k = 0; k < t.numItems; k += 1) { if (Math.abs(at(t[k].start) - near) < 0.2) { got = {start: at(t[k].start), end: at(t[k].end), name: String(t[k].name), match: String(t[k].matchName)}; } }
            if (!got) { return {n: i, name: name, said: said}; }
            zero = Math.round(got.start * RATE);
            which = close(name) ? (where ? [0, 6, 12, 18, 24] : [-1, 0, 2, 4, 6, 8, 10, 12, 14, 16, 18, 20, 22, 24, 25]) : where ? [12] : [5, 12, 19];
            for (k = 0; k < which.length; k += 1) {
                if (!frame(s, zero + which[k], sequence + (where || "") + "-" + ("00" + i).slice(-3) + "-" + (which[k] < 0 ? "b" : ("0" + which[k]).slice(-2)))) { missing.push(which[k]); }
            }
            return {n: i, name: name, said: said, is: got, missing: missing};
        }
        for (i = first; i < Math.min(first + PART, all.length); i += 1) { out.push(attempt(function () { return one(i); })); }
        return {of: all.length, transitions: out};
    }

    /* Only those to look at closely: each where it is in the whole list. */
    function closely(sequence, first, where) {
        var all = names("getVideoTransitionList"), out = [], i, r;
        for (i = first; i < Math.min(first + 2 * PART, all.length); i += 1) {
            if (close(all[i])) {
                r = transitions(sequence, i, where, all.slice(0, i + 1));
                out.push(r.transitions[0]);
            }
        }
        return out;
    }

    /* Clips with blend modes of their own in a dissolve. */
    function mixed() {
        var s = show("Mixed"), q = qe.project.getActiveSequence().getVideoTrackAt(1), out = [], i, k, all = names("getVideoTransitionList"), name = null;
        for (i = 0; i < all.length && !name; i += 1) { if (all[i] === CLOSE[0] || all[i] === CLOSE[1]) { name = all[i]; } }
        folder(OUT + "/frames");
        for (i = 0; i < 4; i += 1) {
            out.push(attempt(function () { return String(clipAt(q, i * PAIR + 2).addTransition(qe.project.getVideoTransitionByName(name), true, "00:00:01:00", "00:00:00:00", 0.5, false, true)); }));
            for (k = -1; k <= 25; k += 5) { frame(s, i * PAIR * RATE + 38 + k, "Mixed-" + i + "-" + (k < 0 ? "b" : ("0" + k).slice(-2))); }
        }
        return {name: name, said: out};
    }

    var steps = {
        about: function () {
            app.enableQE();
            return {version: app.version, build: app.build, language: $.locale};
        },
        lists: function () { return {effects: names("getVideoEffectList"), transitions: names("getVideoTransitionList")}; },
        // (Again when Premiere was started anew: with what was added before.)
        open: function () {
            var k, all = [], ours = OUT + "/effects.prproj", again = new File(ours).exists;
            app.openDocument(onDisk(again ? ours : ROOT + "/files/effects.prproj"), true, true, true, true);
            for (k = 0; k < 100 && !(app.project && app.project.sequences.numSequences > 4); k += 1) { wait(200); }
            for (k = 0; k < app.project.sequences.numSequences; k += 1) { all.push(app.project.sequences[k].name); }
            if (!again) { app.project.saveAs(onDisk(ours)); }
            return all;
        }
    }, k, n;
    function part(prefix, count, f) {
        for (n = 0; n < count; n += 1) { (function (n) { steps[prefix + n] = function () { return f(n); }; }(n)); }
    }
    part("effects_", 8, function (n) { return effects(n * PART); });
    part("places_", 6, function (n) { return transitions("Places", n * PART, "", names("getVideoTransitionList")); });
    part("tones_", 3, function (n) { return closely("Tones", 2 * n * PART, ""); });
    part("alone_in_", 3, function (n) { return closely("Alone", 2 * n * PART, "in"); });
    part("alone_out_", 3, function (n) { return closely("Alone", 2 * n * PART, "out"); });
    steps.mixed = mixed;
    steps.save = function () {
        app.project.save();
        return new File(OUT + "/effects.prproj").length;
    };

    g.BAECheck = {
        steps: function () {
            var out = [];
            for (k in steps) {
                if (steps.hasOwnProperty(k)) { out.push({name: k, needs: k === "about" || k === "lists" || k === "open" ? null : "open", minutes: /^(effects|places|tones|alone)_/.test(k) ? 6 : 2}); }
            }
            return json(out);
        },
        run: function (name) {
            var started = new Date().getTime(), out = {step: name};
            folder(OUT);
            try { out.result = steps[name](); } catch (e) { out.error = say(e); }
            if (/^(effects|places|tones|alone)_|^mixed$/.test(name)) { attempt(function () { app.project.save(); }); }
            out.seconds = (new Date().getTime() - started) / 1000;
            return json(out);
        }
    };
}($.global));

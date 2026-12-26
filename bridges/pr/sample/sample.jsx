// What docs/spec/pr/edit-model.md, 0 has no evidence for yet, asked of a real
// Premiere. The runner of ../check runs it in check.jsx's place: BAECheck.run(name)
// for each of BAECheck.steps(). ExtendScript (ES3, ASCII only); host.jsx first.
(function (g) {
    "use strict";
    var TICKS = 254016000000;
    var json = g.BAEPremiere.json;
    var ROOT = g.BAECheckRoot, OUT = ROOT + "/results";
    var RATES = {R23976: 24000 / 1001, R25: 25, R2997: 30000 / 1001, R60: 60};

    function say(e) { return String(e.message || e) + (e.line ? " (line " + e.line + ")" : ""); }
    function attempt(f) { try { return f(); } catch (e) { return {error: say(e)}; } }
    function folder(path) { var f = new Folder(path); if (!f.exists) { f.create(); } return f.fsName; }
    function onDisk(path) { return new File(path).fsName; }
    function wait(ms) { $.sleep(ms); }
    function at(time) { return Math.round(Number(time.ticks) / TICKS * 1e4) / 1e4; }
    function ticks(seconds) { return String(Math.round(seconds * TICKS)); }
    function moment(seconds) { var t = new Time(); t.ticks = ticks(seconds); return t; }

    function each(all, f) {
        var i, n = all.numItems === undefined ? all.length : all.numItems;
        for (i = 0; i < n; i += 1) { f(all[i], i); }
    }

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

    /* An item of the project, by its name. */
    function item(name, bin) {
        var found = null;
        each((bin || app.project.rootItem).children, function (one) {
            if (found) { return; }
            if (one.name === name && one.type !== 2) { found = one; } else if (one.children && one.type === 2) { found = item(name, one); }
        });
        return found;
    }

    /* Keys of a clip's opacity: when and what. */
    function keys(c) {
        var out = null;
        each(c.components, function (one) {
            if (one.matchName !== "AE.ADBE Opacity") { return; }
            var p = one.properties[0], k, i;
            if (!p.isTimeVarying()) { return; }
            k = p.getKeys() || [];
            out = [];
            for (i = 0; i < k.length; i += 1) { out.push([at(k[i]), p.getValueAtKey(k[i])]); }
        });
        return out;
    }

    /* A sequence in short: each clip as start, end, in, out. */
    function cut(s) {
        var out = {};
        function tracks(all, letter) {
            var i;
            function one(t, name) {
                var list = [];
                each(t.clips, function (c) {
                    var row = [at(c.start), at(c.end), at(c.inPoint), at(c.outPoint)], k = attempt(function () { return keys(c); });
                    if (k) { row.push(k); }
                    list.push(row);
                });
                attempt(function () { each(t.transitions, function (x) { list.push(["transition", at(x.start), at(x.end)]); }); });
                if (list.length) { out[name] = list; }
            }
            for (i = 0; i < all.numTracks; i += 1) { one(all[i], letter + (i + 1)); }
        }
        tracks(s.videoTracks, "V");
        tracks(s.audioTracks, "A");
        return out;
    }

    /* Does something to a sequence: what is there before and after. */
    function done(name, f) {
        var s = show(name), out = {before: cut(s)};
        out.said = attempt(function () { var r = f(s, qe.project.getActiveSequence()); return r === undefined ? null : String(r); });
        wait(200);
        out.after = cut(find(name));
        return out;
    }

    /* The clip of a QE track that starts at a time. (Gaps are items there too.) */
    function clipAt(t, seconds) {
        var i, one;
        for (i = 0; i < t.numItems; i += 1) {
            one = t.getItemAt(i);
            if (one.type !== "Empty" && Math.abs(Number(one.start.ticks) / TICKS - seconds) < 0.02) { return one; }
        }
        throw new Error("no clip starts at " + seconds);
    }

    function dissolve(q, seconds) {
        var names = ["Cross Dissolve", "\u4ea4\u53c9\u6eb6\u89e3"], i, t;
        for (i = 0; i < names.length; i += 1) {
            t = attempt(function () { return qe.project.getVideoTransitionByName(names[i]); });
            if (t && !t.error && t.name) { return clipAt(q.getVideoTrackAt(0), seconds).addTransition(t, true, "00:00:01:00", "00:00:00:00", 0.5, false, true); }
        }
        throw new Error("no dissolve");
    }

    function frame(s, time, name) {
        var base = onDisk(OUT + "/frames/" + name), q, k;
        s.setPlayerPosition(time);
        q = qe.project.getActiveSequence();
        q.exportFramePNG(q.CTI.timecode, base);
        for (k = 0; k < 80; k += 1) {
            if (new File(base + ".png").exists) { return true; }
            wait(25);
        }
        return false;
    }

    /* Every frame of a sequence of mixtures. */
    function run(name) {
        var s = show(name), n, count = 256, missing = [], one = TICKS / RATES[name];
        folder(OUT + "/frames");
        for (n = 0; n < count; n += 1) {
            if (!frame(s, String(Math.round(n * one)), name + "-" + ("000" + n).slice(-4))) { missing.push(n); }
            if (missing.length > 5) { break; }
        }
        return {frames: n, missing: missing, timebase: s.timebase};
    }

    function wav(name) {
        var presets = [], best = null, i, s = show(name), file = OUT + "/" + name + ".wav";
        function look(dir) {
            var all = dir.getFiles(), n;
            for (n = 0; n < all.length; n += 1) {
                if (all[n] instanceof Folder) { look(all[n]); } else if (/^WAV.*\.epr$|^Waveform.*\.epr$/i.test(decodeURI(all[n].name))) { presets.push(all[n]); }
            }
        }
        look(new Folder(app.path + "/MediaIO/systempresets"));
        for (i = 0; i < presets.length; i += 1) { if (!best || /48.*16/.test(presets[i].name)) { best = presets[i]; } }
        if (!best) { throw new Error("no preset for sound"); }
        return {said: String(s.exportAsMediaDirect(onDisk(file), best.fsName, 0)), written: new File(file).exists};
    }

    /* An item in the source monitor, with an in and an out point. */
    function source(one, from, to) {
        if (!one) { throw new Error("no such item"); }
        one.setInPoint(ticks(from), 4);
        one.setOutPoint(ticks(to), 4);
        app.sourceMonitor.openProjectItem(one);
    }

    /* A sequence Premiere makes itself of some items; its item. */
    function own(name, items) {
        var list = [], i, s;
        for (i = 0; i < items.length; i += 1) { list.push(item(items[i])); }
        s = app.project.createNewSequenceFromClips(name, [list[0]], app.project.rootItem);
        if (list[1]) { s.audioTracks[0].overwriteClip(list[1], ticks(0)); }
        return s.projectItem || item(name);
    }

    var waiting = {};
    /* Makes a sequence ready for a key: the clip of V1 and of A1 that starts at a time is selected
       (`picks`) or the playhead is there; cuts get a dissolve first. */
    function keyed(name, seconds, picks, command, dissolves) {
        var s = show(name), i, one;
        for (i = 0; dissolves && i < dissolves.length; i += 1) { dissolve(qe.project.getActiveSequence(), dissolves[i]); }
        each([s.videoTracks, s.audioTracks], function (all) {
            var t, k;
            for (t = 0; t < all.numTracks; t += 1) {
                attempt(function () { all[t].setTargeted(t === 0, true); });
                for (k = 0; k < all[t].clips.numItems; k += 1) {
                    one = all[t].clips[k];
                    one.setSelected(picks && t === 0 && Math.abs(at(one.start) - seconds) < 0.02, true);
                }
            }
        });
        if (seconds === null) { s.setInPoint(5); s.setOutPoint(6); } else { s.setPlayerPosition(ticks(seconds)); }
        waiting[name] = json(cut(s));
        // Again with the timeline to the front, where nothing happened.
        return {sequence: name, before: cut(s), press: [[command], ["uif.window.Timelines", command]]};
    }

    var steps = {
        about: function () {
            app.enableQE();
            return {version: app.version, build: app.build, language: $.locale, spaces: attempt(function () { return app.getWorkspaces(); })};
        },
        lists: function () {
            var p = qe.project, out = {};
            function names(f) { return attempt(function () { return String(p[f]()).split(",").join("|"); }); }
            out.video_transitions = names("getVideoTransitionList");
            out.audio_transitions = names("getAudioTransitionList");
            out.video_effects = names("getVideoEffectList");
            out.audio_effects = names("getAudioEffectList");
            return out;
        },
        open_sample: function () {
            var file = onDisk(ROOT + "/files/sample.prproj"), k, all = [];
            app.openDocument(file, true, true, true, true);
            for (k = 0; k < 100 && !(app.project && app.project.sequences.numSequences > 5); k += 1) { wait(200); }
            for (k = 0; k < app.project.sequences.numSequences; k += 1) { all.push(app.project.sequences[k].name); }
            return all;
        },
        run_23976: function () { return run("R23976"); },
        run_25: function () { return run("R25"); },
        run_2997: function () { return run("R2997"); },
        run_60: function () { return run("R60"); },
        volume: function () { return wav("Volume"); },
        edges: function () {
            var s = show("Edges"), times = [0.52, 0.96, 1.52, 2.52, 2.96, 3.52, 4.52, 5.52, 6.52, 7.52], i, out = [];
            folder(OUT + "/frames");
            for (i = 0; i < times.length; i += 1) { out.push([times[i], frame(s, ticks(times[i]), "edge-" + Math.round(times[i] * 100))]); }
            return out;
        },

        ripple_delete: function () { return done("RippleDelete", function (s, q) { return clipAt(q.getVideoTrackAt(0), 4).rippleDelete(); }); },
        ripple_delete_free: function () { return done("RippleDeleteFree", function (s, q) { return clipAt(q.getVideoTrackAt(0), 4).rippleDelete(); }); },
        remove: function () { return done("Remove", function (s) { return s.videoTracks[0].clips[1].remove(true, true); }); },
        insert: function () { return done("Insert", function (s) { return s.insertClip(item("coded_60.mov"), ticks(6), 0, 0); }); },
        overwrite: function () {
            return done("Overwrite", function (s, q) {
                dissolve(q, 4);
                dissolve(q, 8);
                var film = item("coded_60.mov");
                film.setInPoint(ticks(1), 4);
                film.setOutPoint(ticks(3), 4);
                // Over the first cut, half a second behind it on.
                return s.overwriteClip(film, ticks(4.2), 0, 1);
            });
        },
        razor: function () {
            return done("Razor", function (s, q) {
                var said = [];
                said.push(q.getVideoTrackAt(0).razor("00:00:05:00"));
                said.push(q.getAudioTrackAt(0).razor("00:00:05:00"));
                return said.join();
            });
        },
        trim_end: function () { return done("TrimEnd", function (s, q) { dissolve(q, 4); s.videoTracks[0].clips[0].end = moment(3.8); }); },
        trim_start: function () { return done("TrimStart", function (s, q) { dissolve(q, 4); s.videoTracks[0].clips[1].start = moment(5); }); },
        move_away: function () { return done("Transitions", function (s, q) { dissolve(q, 4); dissolve(q, 8); s.videoTracks[0].clips[1].move(moment(20)); }); },
        nest_quiet: function () { return done("Nest", function (s) { return s.overwriteClip(item("Quiet"), ticks(14), 0, 0); }); },
        nest_loud: function () { return done("NestLoud", function (s) { return s.overwriteClip(item("Loud"), ticks(14), 0, 0); }); },
        lift: function () {
            return done("Lift", function (s, q) {
                s.setInPoint(5);
                s.setOutPoint(6);
                return attempt(function () { return q.lift("00:00:05:00", "00:00:06:00", true); });
            });
        },
        extract: function () {
            return done("Extract", function (s, q) {
                s.setInPoint(5);
                s.setOutPoint(6);
                return attempt(function () { return q.extract("00:00:05:00", "00:00:06:00", true); });
            });
        },

        // What these look like in the file.
        submix: function () {
            var q = (show("Quiet"), qe.project.getActiveSequence()), out = [], before = find("Quiet").audioTracks.numTracks;
            out.push(attempt(function () { return String(q.addTracks(0, 0, 0, 1, 0, 1, 1)); }));
            out.push([before, find("Quiet").audioTracks.numTracks]);
            return out;
        },
        captions: function () {
            var s = show("Loud"), names = ["SUBTITLE", "608", "708", "TELETEXT", "OPEN_EBU", "OP42", "OP47"], out = {}, i, words;
            app.project.importFiles([onDisk(ROOT + "/files/media/two.srt")], true, app.project.rootItem, false);
            wait(500);
            words = item("two.srt");
            if (!words) { throw new Error("the captions did not come in"); }
            for (i = 0; i < names.length; i += 1) {
                out[names[i]] = attempt(function () {
                    var kind = Sequence["CAPTION_FORMAT_" + names[i]];
                    return [String(kind), String(s.createCaptionTrack(words, 0, kind))];
                });
            }
            return out;
        },
        hold: function () {
            var before = app.project.sequences.numSequences, k;
            app.project.importFiles([onDisk(ROOT + "/files/hold.xml")], true, app.project.rootItem, false);
            for (k = 0; k < 50 && app.project.sequences.numSequences === before; k += 1) { wait(200); }
            return {came: app.project.sequences.numSequences - before, cut: cut(find("Hold"))};
        },

        // The same with real keys (keys.ps1): what the script interface does is something else.
        key_ripple_free: function () { return keyed("KeyRippleFree", 4, true, "cmd.edit.rippledelete"); },
        key_ripple_music: function () { return keyed("KeyRippleMusic", 4, true, "cmd.edit.rippledelete"); },
        key_ripple_titles: function () { return keyed("KeyRippleTitles", 4, true, "cmd.edit.rippledelete"); },
        key_ripple_gap: function () { return keyed("KeyRippleGap", 4, true, "cmd.edit.rippledelete"); },
        key_insert: function () { source(item("coded_60.mov"), 1, 3); return keyed("KeyInsert", 6, false, "cmd.clip.insert"); },
        key_over_quiet: function () { source(own("OwnQuiet", ["coded_25.mov"]), 0, 2); return keyed("KeyOverQuiet", 14, false, "cmd.clip.overlay"); },
        key_over_loud: function () { source(own("OwnLoud", ["coded_25.mov", "tone10.wav"]), 0, 2); return keyed("KeyOverLoud", 14, false, "cmd.clip.overlay"); },
        key_razor: function () { return keyed("KeyRazor", 5, false, "cmd.sequence.razorateditline"); },
        key_clear: function () { return keyed("KeyClear", 4, true, "cmd.edit.clear", [4, 8]); },
        key_trim: function () { return keyed("KeyTrim", 5, false, "cmd.sequence.rippletrimpreviousedittoplayhead", [4, 8]); },
        key_nudge: function () { return keyed("KeyNudge", 4, true, "cmd.timeline.nudge.right.one", [4, 8]); },
        key_lift: function () { return keyed("KeyLift", null, false, "cmd.sequence.lift"); },
        key_extract: function () { return keyed("KeyExtract", null, false, "cmd.sequence.extract"); },

        // Two keys and nothing between them: forty decibels in four seconds.
        volume_two: function () {
            var s = show("Volume2"), out = {}, level = null, said;
            each(s.audioTracks[0].clips[0].components, function (c) {
                each(c.properties, function (p) { if (!level && /Level|\u7ea7\u522b/.test(p.displayName)) { level = p; } });
            });
            if (!level) { throw new Error("no level"); }
            level.setTimeVarying(true);
            each([[2, 0.1778279410038923], [6, 0.001778279410038923]], function (k) {
                level.addKey(k[0]);
                level.setValueAtKey(k[0], k[1], true);
            });
            out.keys = [];
            each(level.getKeys() || [], function (k) { out.keys.push([at(k), level.getValueAtKey(k)]); });
            said = wav("Volume2");
            out.said = said.said;
            out.written = said.written;
            return out;
        },
        // Ten seconds, all of them, half as fast and backwards: the last frames.
        slow_back: function () {
            var s = show("SlowBack"), n, out = [];
            folder(OUT + "/frames");
            for (n = 494; n < 501; n += 1) { out.push([n, frame(s, String(Math.round(n * TICKS / 25)), "slow-" + n)]); }
            return out;
        },
        submix_more: function () {
            var q, out = [], i, ways = [[0, 0, 0, 1, 0, 1, 1, 0], [0, 0, 0, 0, 0, 1, 0, 0], [0, 1, 0, 1, 1, 1, 1, 1]];
            show("KeyRippleFree");
            q = qe.project.getActiveSequence();
            for (i = 0; i < ways.length; i += 1) {
                out.push(attempt(function () { return String(q.addTracks.apply(q, ways[i])); }));
            }
            return out;
        },
        save: function () {
            app.project.saveAs(onDisk(OUT + "/sampled.prproj"));
            return new File(OUT + "/sampled.prproj").length;
        }
    };

    g.BAECheck = {
        /* The second half of a step whose keys were pressed. */
        after: function (step) {
            var said = attempt(function () {
                var name = "Key" + step.replace(/^key/, "").replace(/_(.)/g, function (all, c) { return c.toUpperCase(); }), now = cut(find(name));
                var active = app.project.activeSequence ? app.project.activeSequence.name : "";
                // (The timeline's key goes on to the next open one.)
                if (active !== name) { show(name); }
                return json({changed: json(now) !== waiting[name], active: active, cut: now});
            });
            return typeof said === "string" ? said : json(said);
        },
        steps: function () {
            var out = [], k, slow = /^run_|^key_/;
            for (k in steps) {
                if (steps.hasOwnProperty(k)) { out.push({name: k, needs: k === "about" || k === "lists" || k === "open_sample" ? null : "open_sample", minutes: slow.test(k) ? 4 : 1}); }
            }
            return json(out);
        },
        run: function (name) {
            var started = new Date().getTime(), out = {step: name};
            folder(OUT);
            try { out.result = steps[name](); } catch (e) { out.error = say(e); }
            out.seconds = (new Date().getTime() - started) / 1000;
            return json(out);
        }
    };
}($.global));

// What only a real Premiere can answer, one step at a time. The runner
// (extension/runner.js) calls BAECheck.run(name) for each of BAECheck.steps()
// and keeps the answers. ExtendScript (ES3, ASCII only); host.jsx first.
(function (g) {
    "use strict";
    var TICKS = 254016000000;
    var json = g.BAEPremiere.json, bae = g.BAEPremiere.api;
    var ROOT = g.BAECheckRoot, OUT = ROOT + "/results";
    var presets = null;

    function say(e) { return String(e.message || e) + (e.line ? " (line " + e.line + ")" : ""); }

    /* What an attempt gives, or why it did not. */
    function attempt(f) { try { return f(); } catch (e) { return {error: say(e)}; } }

    function folder(path) {
        var f = new Folder(path);
        if (!f.exists) { f.create(); }
        return f.fsName;
    }

    function onDisk(path) { return new File(path).fsName; }

    function each(all, f) {
        var i, n = all.numItems === undefined ? all.length : all.numItems;
        for (i = 0; i < n; i += 1) { f(all[i], i); }
    }

    function wait(ms) { $.sleep(ms); }

    /* Seconds, to a tenth of a millisecond. */
    function at(time) { return Math.round(Number(time.ticks) / TICKS * 1e4) / 1e4; }

    function value(v) {
        if (v && typeof v === "object") { return v instanceof Array ? v.slice(0, 8) : String(v); }
        return v;
    }

    function parameter(p) {
        var out = {name: p.displayName}, keys, i;
        out.value = attempt(function () { return value(p.getValue()); });
        if (attempt(function () { return p.isTimeVarying(); }) === true) {
            keys = p.getKeys() || [];
            out.keys = [];
            for (i = 0; i < keys.length && i < 40; i += 1) {
                out.keys.push([at(keys[i]), attempt(function () { return value(p.getValueAtKey(keys[i])); })]);
            }
        }
        return out;
    }

    function component(c) {
        var out = {name: c.displayName, match: c.matchName, params: []};
        each(c.properties, function (p, i) { if (i < 60) { out.params.push(parameter(p)); } });
        return out;
    }

    function clip(c) {
        var out = {name: c.name, start: at(c.start), end: at(c.end), "in": at(c.inPoint), out: at(c.outPoint)};
        out.speed = attempt(function () { return c.getSpeed(); });
        out.reversed = attempt(function () { return c.isSpeedReversed(); });
        out.disabled = attempt(function () { return c.disabled; });
        out.file = attempt(function () { return c.projectItem.getMediaPath(); });
        out.offline = attempt(function () { return c.projectItem.isOffline(); });
        out.components = attempt(function () {
            var all = [];
            each(c.components, function (one) { all.push(component(one)); });
            return all;
        });
        return out;
    }

    function track(t) {
        var out = {name: t.name, muted: attempt(function () { return t.isMuted(); }), clips: [], transitions: []};
        each(t.clips, function (c) { out.clips.push(clip(c)); });
        attempt(function () {
            each(t.transitions, function (x) {
                out.transitions.push({name: x.name, match: attempt(function () { return x.matchName; }), start: at(x.start), end: at(x.end)});
            });
        });
        return out;
    }

    function sequence(s) {
        var out = {name: s.name, size: [s.frameSizeHorizontal, s.frameSizeVertical], frame: s.timebase, video: [], audio: []};
        var i;
        for (i = 0; i < s.videoTracks.numTracks; i += 1) { out.video.push(track(s.videoTracks[i])); }
        for (i = 0; i < s.audioTracks.numTracks; i += 1) { out.audio.push(track(s.audioTracks[i])); }
        return out;
    }

    function find(name) {
        var all = app.project.sequences, i;
        for (i = 0; i < all.numSequences; i += 1) { if (all[i].name === name) { return all[i]; } }
        throw new Error("no sequence " + name + " in the project");
    }

    function show(name) {
        var s = find(name);
        app.project.openSequence(s.sequenceID);
        app.project.activeSequence = s;
        app.enableQE();
        return s;
    }

    /* Presets for whole movies, the best first; and one for sound. */
    function preset(kind) {
        var wanted = kind === "sound" ? [/^WAV.*48.*16/i, /^WAV/i] :
            [/ProRes 4444/i, /ProRes 422 HQ/i, /ProRes 422/i, /Match Source.*High/i, /High Quality 1080p/i];
        var i, k;
        function look(dir) {
            var all = dir.getFiles(), n;
            for (n = 0; n < all.length; n += 1) {
                if (all[n] instanceof Folder) { look(all[n]); } else if (/\.epr$/i.test(all[n].name)) { presets.push(all[n]); }
            }
        }
        if (!presets) {
            presets = [];
            look(new Folder(app.path + "/MediaIO/systempresets"));
            if (!presets.length) { look(new Folder(app.path + "/Contents/MediaIO/systempresets")); }
        }
        for (i = 0; i < wanted.length; i += 1) {
            for (k = 0; k < presets.length; k += 1) {
                if (wanted[i].test(decodeURI(presets[k].name))) { return presets[k]; }
            }
        }
        throw new Error("no preset for " + kind + " among " + presets.length);
    }

    /* The whole sequence as a movie or as sound. */
    function render(s, name, kind) {
        var p = preset(kind), ending = kind === "sound" ? "wav" : String(attempt(function () { return s.getExportFileExtension(p.fsName); }));
        var file = OUT + "/" + name + "." + (/^\w{3,4}$/.test(ending) ? ending : "mov"), started = new Date().getTime(), said;
        said = s.exportAsMediaDirect(onDisk(file), p.fsName, 0);
        return {
            file: name, preset: decodeURI(p.name), said: String(said), written: new File(file).exists,
            bytes: new File(file).length, seconds: (new Date().getTime() - started) / 1000
        };
    }

    /* One frame as a PNG. */
    function frame(s, seconds, name) {
        var base = onDisk(OUT + "/frames/" + name), q, k, tries = [base, base + ".png"];
        s.setPlayerPosition(String(Math.round(seconds * TICKS)));
        q = qe.project.getActiveSequence();
        q.exportFramePNG(q.CTI.timecode, base);
        for (k = 0; k < 40; k += 1) {
            if (new File(tries[1]).exists) { return {at: seconds, file: name + ".png"}; }
            if (new File(tries[0]).exists) { new File(tries[0]).rename(name + ".png"); return {at: seconds, file: name + ".png"}; }
            wait(100);
        }
        return {at: seconds, error: "no file"};
    }

    function frames(s, name, times) {
        var out = [], i;
        folder(OUT + "/frames");
        for (i = 0; i < times.length; i += 1) {
            out.push(attempt(function () { return frame(s, times[i], name + "-" + ("000" + Math.round(times[i] * 100)).slice(-4)); }));
            // It does not work in this version: no use in trying them all.
            if (i === 0 && out[0].error) { break; }
        }
        return out;
    }

    /* What is open is a copy in the results: saved, so that nothing asks. */
    function settle() { attempt(function () { if (app.project && app.project.path) { app.project.save(); } }); }

    function openProject(file) {
        settle();
        var before = app.project ? app.project.path : "", name = file.replace(/^.*\//, "").replace(/\.prproj$/, "");
        /* One of an older version is converted: into another file, named after it. */
        function there() {
            var now = app.project ? String(app.project.path) : "";
            return same(now, onDisk(file)) || (now !== before && now.replace(/^.*[\\\/]/, "").indexOf(name) === 0);
        }
        var said = app.openDocument(onDisk(file), true, true, true, true), k;
        for (k = 0; k < 100 && !there(); k += 1) { wait(200); }
        if (!there()) { throw new Error("not opened (" + said + "); open now: " + (app.project ? app.project.path : "nothing")); }
        return {said: String(said), project: app.project.path, sequences: app.project.sequences.numSequences};
    }

    function same(a, b) {
        function plain(p) { return String(p).replace(/^\\\\\?\\/, "").replace(/\\/g, "/").toLowerCase(); }
        return plain(a) === plain(b);
    }

    /* A new project of Premiere's own. */
    function fresh(name) {
        var file = onDisk(OUT + "/" + name + ".prproj"), k;
        settle();
        app.newProject(file);
        for (k = 0; k < 50 && !same(app.project.path, file); k += 1) { wait(200); }
        if (!same(app.project.path, file)) { throw new Error("no new project; open now: " + app.project.path); }
    }

    function read(file) {
        var text = null;
        file.encoding = "UTF-8";
        if (file.open("r")) { text = file.read(); file.close(); }
        return text;
    }

    /* What Premiere says about an XML it took: a text file it puts into the project. */
    function reports() {
        var out = [];
        each(app.project.rootItem.children, function (one) {
            if (!/^FCP|\.txt$/i.test(one.name)) { return; }
            var file = new File(String(one.getMediaPath()));
            if (!file.exists) { file = new File(Folder.myDocuments.fsName + "/" + one.name); }
            out.push({name: one.name, text: String(read(file)).slice(0, 4000)});
        });
        return out;
    }

    /* The footage in the project that is not connected. */
    function offline(bin, out) {
        each(bin.children, function (one) {
            if (one.children) { offline(one, out); return; }
            attempt(function () { if (one.isOffline()) { out.push([one.name, one.getMediaPath()]); } });
        });
        return out;
    }

    function importFile(file) {
        var before = app.project.sequences.numSequences, all = app.project.sequences, i;
        var said = app.project.importFiles([onDisk(file)], true, app.project.rootItem, false), k, out;
        for (k = 0; k < 50 && app.project.sequences.numSequences === before; k += 1) { wait(200); }
        out = {said: String(said), sequences: app.project.sequences.numSequences - before, names: [], reports: attempt(reports)};
        out.offline = attempt(function () { return offline(app.project.rootItem, []); });
        if (!out.sequences) { throw new Error("no sequence came: " + json(out)); }
        for (i = 0; i < all.numSequences; i += 1) { out.names.push([all[i].name, all[i].videoTracks.numTracks, all[i].audioTracks.numTracks]); }
        return out;
    }

    /* BAE's project; where it does not open, the same as XML: the rest is worth knowing all
       the same. */
    function openOne(name) {
        var out = attempt(function () { return openProject(ROOT + "/files/" + name + ".prproj"); });
        if (!out.error) { return out; }
        fresh(name + "_from_xml");
        return {project: out, xml: importFile(ROOT + "/files/" + name + ".xml")};
    }

    /* Names in the language Premiere speaks; what is there is in the answer of "lists". */
    function named(get, names) {
        var i, one;
        for (i = 0; i < names.length; i += 1) {
            one = attempt(function () { return get(names[i]); });
            if (one && !one.error && one.name) { return one; }
        }
        throw new Error("none of " + names.join(", "));
    }

    var CHINESE = {
        cross: "\u4ea4\u53c9\u6eb6\u89e3", legacy: "\uff08\u65e7\u7248\uff09", black: "\u6e10\u9690\u4e3a\u9ed1\u8272",
        white: "\u6e10\u9690\u4e3a\u767d\u8272", power: "\u6052\u5b9a\u529f\u7387", gain: "\u6052\u5b9a\u589e\u76ca",
        exponential: "\u6307\u6570\u6de1\u5316", crop: "\u88c1\u526a", levels: "\u8272\u9636", blur: "\u9ad8\u65af\u6a21\u7cca",
        transform: "\u53d8\u6362", lumetri: "Lumetri \u989c\u8272"
    };

    /* The item of a QE track that starts at a time. (Gaps are items there too.) */
    function item(t, seconds) {
        var i, one;
        for (i = 0; i < t.numItems; i += 1) {
            one = t.getItemAt(i);
            if (one.type !== "Empty" && Math.abs(Number(one.start.ticks) / TICKS - seconds) < 0.02) { return one; }
        }
        throw new Error("no clip starts at " + seconds);
    }

    function videoTransition(names, trackNumber, seconds, lasts, atStart, alignment) {
        return attempt(function () {
            var t = named(function (n) { return qe.project.getVideoTransitionByName(n); }, names);
            var said = item(qe.project.getActiveSequence().getVideoTrackAt(trackNumber), seconds)
                .addTransition(t, atStart, lasts, "00:00:00:00", alignment, false, true);
            return {name: t.name, at: seconds, said: String(said)};
        });
    }

    function audioTransition(names, seconds, lasts) {
        return attempt(function () {
            var t = named(function (n) { return qe.project.getAudioTransitionByName(n); }, names);
            var said = item(qe.project.getActiveSequence().getAudioTrackAt(0), seconds)
                .addTransition(t, true, lasts, "00:00:00:00", 0.5, false, true);
            return {name: t.name, at: seconds, said: String(said)};
        });
    }

    /* An effect, and values for its parameters by number. */
    function effect(s, names, seconds, values) {
        return attempt(function () {
            var e = named(function (n) { return qe.project.getVideoEffectByName(n); }, names);
            var said = item(qe.project.getActiveSequence().getVideoTrackAt(0), seconds).addVideoEffect(e), last, k;
            each(s.videoTracks[0].clips, function (c) {
                if (Math.abs(at(c.start) - seconds) < 0.02) { last = c.components[c.components.numItems - 1]; }
            });
            for (k in values) { if (values.hasOwnProperty(k)) { last.properties[Number(k)].setValue(values[k], true); } }
            return {name: e.name, at: seconds, said: String(said), made: component(last)};
        });
    }

    var CHECK = [0.5, 1.48, 1.52, 1.76, 2, 2.24, 2.48, 2.52, 5.6, 6, 6.4, 8.88, 9, 9.12, 10.52, 10.76, 11, 11.24, 11.6, 11.96,
        12, 12.96, 13, 13.96, 14, 14.52, 15.96, 18.48, 20.48, 21.48, 22.48, 23.48, 24.48, 25, 25.52, 26, 26.52, 26.96, 27, 27.48, 27.96];
    var MAIN = [0, 1.2, 2.4, 3.2, 5.2, 6.8, 8.8, 10.4, 16];

    var steps = {
        about: function () {
            app.enableQE();
            return {
                version: app.version, build: app.build, language: $.locale, os: $.os, project: app.project ? app.project.path : null,
                movie: attempt(function () { return decodeURI(preset("movie").name); }),
                sound: attempt(function () { return decodeURI(preset("sound").name); }), presets: presets ? presets.length : 0
            };
        },
        lists: function () {
            var p = qe.project, out = {};
            function names(f) { return attempt(function () { return String(p[f]()).split(",").join("|"); }); }
            out.video_transitions = names("getVideoTransitionList");
            out.audio_transitions = names("getAudioTransitionList");
            out.effects = names("getVideoEffectList");
            return out;
        },

        // BAE's own project of what "transitions" and "effects" change.
        open_base: function () { return openOne("base"); },
        describe_base: function () { return sequence(show("Check")); },
        frames_base: function () { return frames(show("Check"), "base", CHECK); },
        sound_base: function () { return render(show("Check"), "base", "sound"); },
        movie_base: function () { return render(show("Check"), "base", "movie"); },

        transitions: function () {
            show("Check");
            var c = CHINESE;
            return [
                videoTransition(["Cross Dissolve", c.cross], 0, 2, "00:00:01:00", true, 0.5),
                videoTransition(["Cross Dissolve (Legacy)", c.cross + c.legacy, "Film Dissolve"], 0, 6, "00:00:01:00", true, 0.5),
                videoTransition(["Dip to Black", c.black], 0, 11, "00:00:01:00", true, 0.5),
                videoTransition(["Dip to White", c.white], 0, 11, "00:00:00:12", false, 1),
                videoTransition(["Cross Dissolve", c.cross], 1, 9, "00:00:00:12", true, 0.5),
                audioTransition(["Constant Power", c.power], 2, "00:00:01:00"),
                audioTransition(["Constant Gain", c.gain], 6, "00:00:01:00"),
                audioTransition(["Exponential Fade", c.exponential], 13, "00:00:01:00")
            ];
        },
        effects: function () {
            var s = show("Check"), c = CHINESE;
            return [
                effect(s, ["Crop", c.crop], 18, {0: 20, 5: 50}),
                effect(s, ["Levels", c.levels], 20, {0: 40, 1: 220, 4: 150}),
                effect(s, ["Gaussian Blur", c.blur], 21, {0: 40}),
                effect(s, ["Gaussian Blur (Legacy)", c.blur + c.legacy], 22, {0: 40}),
                effect(s, ["Transform", c.transform], 23, {}),
                effect(s, ["Lumetri Color", c.lumetri], 24, {})
            ];
        },
        describe_check: function () { return sequence(show("Check")); },
        save_check: function () {
            var file = OUT + "/check.prproj", s = show("Check");
            app.project.saveAs(onDisk(file));
            return {
                written: new File(file).exists,
                xml: attempt(function () { return s.exportAsFinalCutProXML(onDisk(OUT + "/check.xml"), true); }),
                alone: attempt(function () { return s.exportAsProject(onDisk(OUT + "/check_alone.prproj")); })
            };
        },
        // (From here on the file: it is there again should Premiere have to be started anew.)
        open_check: function () { return openProject(OUT + "/check.prproj"); },
        movie_check: function () { return render(show("Check"), "check", "movie"); },
        sound_check: function () { return render(show("Check"), "check", "sound"); },
        frames_check: function () { return frames(show("Check"), "check", CHECK); },

        // A comp of BAE in the three formats.
        open_comp: function () { return openOne("Main"); },
        describe_comp: function () { return sequence(show("Main")); },
        frames_comp: function () { return frames(show("Main"), "prproj", MAIN); },
        movie_comp: function () { return render(show("Main"), "prproj", "movie"); },
        save_comp: function () {
            app.project.saveAs(onDisk(OUT + "/Main_saved.prproj"));
            return {written: new File(OUT + "/Main_saved.prproj").exists};
        },

        // BAE's panel: a movie on the timeline, changed for a newer one.
        panel_place: function () {
            var s = show("Main");
            s.setPlayerPosition(String(2 * TICKS));
            return bae.place({file: onDisk(ROOT + "/files/live/a.mov"), name: "Live", duration: String(4 * TICKS)});
        },
        panel_swap: function () {
            var s = show("Main"), a = onDisk(ROOT + "/files/live/a.mov"), b = onDisk(ROOT + "/files/live/b.mov");
            var out = {before: frame(s, 3, "live-before")}, started = new Date().getTime(), k;
            out.swap = bae.swap({files: [{from: a, to: b}]});
            out.milliseconds = new Date().getTime() - started;
            out.after = [];
            for (k = 0; k < 8; k += 1) {
                out.after.push({ms: new Date().getTime() - started, frame: frame(s, 3, "live-after" + k)});
                wait(250);
            }
            out.used = bae.used({files: [a, b]});
            // (26.0.2 does not let go of the old one within 20 s.)
            out.gone = new File(a).remove();
            return out;
        },
        // Clips with a trim, an effect and a scale keep them through a change.
        panel_describe: function () { return sequence(show("Main")).video.pop(); },
        panel_take: function () {
            var s = show("Main"), started = new Date().getTime(), out;
            s.videoTracks[0].clips[0].setSelected(true, true);
            out = {taken: bae.take({file: onDisk(OUT + "/taken.prproj")})};
            out.milliseconds = new Date().getTime() - started;
            out.cover = bae.cover({clips: out.taken.clips});
            out.disabled = s.videoTracks[0].clips[0].disabled;
            return out;
        },

        import_xml: function () {
            fresh("xml");
            return importFile(ROOT + "/files/Main.xml");
        },
        describe_xml: function () { return sequence(show("Main")); },
        frames_xml: function () { return frames(show("Main"), "xml", MAIN); },
        sound_xml: function () { return render(show("Main"), "xml", "sound"); },
        movie_xml: function () { return render(show("Main"), "xml", "movie"); },
        import_otio: function () {
            fresh("otio");
            return importFile(ROOT + "/files/Main.otio");
        },
        describe_otio: function () { return sequence(show("Main")); },
        frames_otio: function () { return frames(show("Main"), "otio", MAIN); },
        movie_otio: function () { return render(show("Main"), "otio", "movie"); },
        // One movie of it was offline in the first run: is it its name, or that it is the first?
        import_otio_named: function () {
            var media = ROOT + "/files/main-otio-Media/", text, file;
            new File(media + "Main 2.mov").copy(media + "Main two.mov");
            text = read(new File(ROOT + "/files/Main.otio")).replace(/Main%202\.mov/g, "Main%20two.mov").replace(/"Main 2/g, "\"Main two");
            file = new File(ROOT + "/files/Main-named.otio");
            file.encoding = "UTF-8";
            file.open("w");
            file.write(text);
            file.close();
            fresh("otio_named");
            text = attempt(function () { return importFile(ROOT + "/files/Main-named.otio"); });
            return {named: text, again: importFile(ROOT + "/files/Main.otio")};
        },

        // BAE's XML of what "open_base" opens: speeds, clips that run backwards, keys.
        import_base_xml: function () {
            fresh("base_from_xml");
            return importFile(ROOT + "/files/base.xml");
        },
        describe_base_xml: function () { return sequence(show("Check")); },
        frames_base_xml: function () { return frames(show("Check"), "basexml", CHECK); },
        // Its own, back again.
        xml_premiere: function () {
            fresh("premiere_from_xml");
            return importFile(ROOT + "/files/premiere.xml");
        },

        // The same with the versions of Premiere 25: does a newer one take it, or ask to convert it?
        open_older: function () { return openProject(ROOT + "/files/base25.prproj"); },
        // The one After Effects wrote.
        open_ae: function () { return openProject(ROOT + "/files/ae.prproj"); },
        describe_ae: function () { return sequence(app.project.sequences[0]); }
    };

    g.BAECheck = {
        /* In order, with what each needs and how many minutes it may take. */
        steps: function () {
            var minutes = {movie_base: 8, movie_check: 10, movie_comp: 8, movie_xml: 8, movie_otio: 8, frames_base: 6, frames_check: 6};
            var needs = {
                describe_base: "open_base", frames_base: "open_base", sound_base: "open_base", movie_base: "open_base", transitions: "open_base", effects: "open_base",
                describe_check: "open_base", save_check: "open_base", open_check: "save_check",
                movie_check: "open_check", sound_check: "open_check", frames_check: "open_check",
                describe_comp: "open_comp", frames_comp: "open_comp", movie_comp: "open_comp", save_comp: "open_comp", panel_place: "open_comp",
                panel_swap: "panel_place", panel_describe: "panel_place", panel_take: "open_comp",
                describe_xml: "import_xml", frames_xml: "import_xml", sound_xml: "import_xml", movie_xml: "import_xml",
                describe_otio: "import_otio", frames_otio: "import_otio", movie_otio: "import_otio",
                describe_base_xml: "import_base_xml", frames_base_xml: "import_base_xml", describe_ae: "open_ae"
            };
            var out = [], k;
            for (k in steps) {
                if (steps.hasOwnProperty(k)) { out.push({name: k, needs: needs[k] || null, minutes: minutes[k] || 3}); }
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

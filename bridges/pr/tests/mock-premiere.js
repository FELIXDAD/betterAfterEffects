// A small stand-in for Premiere's scripting: what host.jsx and check.jsx use, as Adobe's manual
// describes it. The scripts run in a context of their own with ES3's functions only.
'use strict';
const fs = require('fs');
const path = require('path');
const vm = require('vm');

const TICKS = 254016000000;
const time = (seconds) => ({ seconds, ticks: String(Math.round(seconds * TICKS)) });
// Premiere's lists: numItems and indices, no length.
const list = (all, count = 'numItems') => new Proxy(all, {
    get: (t, k) => (k === count ? t.length : k === 'length' ? undefined : t[k]),
});

function premiere(options = {}) {
    const state = { frames: 0, exports: [], log: [], next: 1 };
    const id = () => 'n' + state.next++;

    function projectItem(name, file) {
        const item = {
            name, type: 1, nodeId: id(), children: undefined, media: file,
            getMediaPath: () => item.media,
            canChangeMediaPath: () => true,
            changeMediaPath(to) { if (!fs.existsSync(to)) { return 1; } item.media = to; return 0; },
            refreshMedia: () => 0,
            isOffline: () => !fs.existsSync(item.media),
        };
        return item;
    }
    function bin(name, type = 2) {
        const all = [];
        return {
            name, type, nodeId: id(), all, children: list(all), getMediaPath: () => '',
            createBin(n) { const b = bin(n); all.push(b); return b; },
        };
    }
    const property = (displayName, value) => ({
        displayName, getValue: () => value, setValue(v) { value = v; return true; }, isTimeVarying: () => false,
    });
    function component(displayName, matchName, names) {
        return { displayName, matchName, properties: list(names.map((n) => property(n, 0))) };
    }
    function clip(item, start, end) {
        const components = [component('Opacity', 'AE.ADBE Opacity', ['Opacity', 'Blend Mode']), component('Motion', 'AE.ADBE Motion', ['Position', 'Scale'])];
        const c = {
            name: item.name, projectItem: item, start: time(start), end: time(end), inPoint: time(0), outPoint: time(end - start),
            disabled: false, chosen: false, components: list(components), own: components, getSpeed: () => 1, isSpeedReversed: () => 0,
            isSelected: () => c.chosen, setSelected(on) { c.chosen = !!on; },
        };
        return c;
    }
    function track(name) {
        const clips = [];
        return {
            name, all: clips, clips: list(clips), transitions: list([]), isMuted: () => false,
            overwriteClip(item, at) {
                if (typeof at !== 'string') { throw new Error('time: a string of ticks'); }
                const from = Number(at) / TICKS;
                clips.push(clip(item, from, from + 4));
                return true;
            },
        };
    }
    function sequence(name, starts) {
        const video = [track('Video 1'), track('Video 2')], audio = [track('Audio 1')];
        const item = projectItem('clip_a.mov', path.join(options.root || '/', 'files', 'media', 'clip_a.mov'));
        for (const [n, from, to] of starts) { (n === 'a' ? audio[0] : video[n]).all.push(clip(item, from, to)); }
        let playhead = 0;
        const s = {
            name, sequenceID: id(), timebase: String(TICKS / 25), frameSizeHorizontal: 1920, frameSizeVertical: 1080, video,
            videoTracks: list(video, 'numTracks'), audioTracks: list(audio, 'numTracks'),
            // As the manual has it: a time in seconds, as text.
            overwriteClip(item, at, v, a) {
                if (typeof at !== 'string') { throw new Error('time: text'); }
                if (Number(at) > 86400) { return false; }
                for (const t of [video[v], audio[a]]) { t.all.push(clip(item, Number(at), Number(at) + 4)); }
                return true;
            },
            audio,
            getPlayerPosition: () => time(playhead), setPlayerPosition(t) { playhead = Number(t) / TICKS; },
            getSelection: () => [...video, ...audio].flatMap((t) => t.all.filter((c) => c.chosen)),
            exportAsProject(file) { fs.writeFileSync(file, 'project'); return true; },
            exportAsFinalCutProXML(file) { fs.writeFileSync(file, '<xmeml/>'); return true; },
            getExportFileExtension: () => 'mov',
            exportAsMediaDirect(file, preset) {
                if (!fs.existsSync(preset)) { return 'no preset'; }
                state.exports.push(file); fs.writeFileSync(file, 'movie'); return 'No Error';
            },
        };
        return s;
    }

    const CHECK = [[0, 0, 2], [0, 2, 4], [0, 4, 6], [0, 6, 8], [1, 8, 9], [1, 9, 10], [0, 10, 11], [0, 11, 12], [0, 12, 13], [0, 13, 14],
        [0, 14, 16], [0, 18, 20], [0, 20, 21], [0, 21, 22], [0, 22, 23], [0, 23, 24], [0, 24, 25],
        ['a', 0, 2], ['a', 2, 4], ['a', 4, 6], ['a', 6, 8], ['a', 12, 13], ['a', 13, 14]];
    const MAIN = [[0, 0, 5], [0, 5, 8], [1, 1, 3], ['a', 0, 5]];
    function project(file, sequences) {
        const root = bin('root', 3), all = sequences.slice();
        const p = {
            name: path.basename(file), path: file, documentID: id(), rootItem: root,
            sequences: list(all, 'numSequences'), activeSequence: all[0] || null,
            openSequence(sid) { p.activeSequence = all.find((s) => s.sequenceID === sid); return true; },
            importFiles(files, quiet, into) {
                for (const f of files) {
                    if (!fs.existsSync(f)) { return false; }
                    if (/\.(xml|otio)$/.test(f)) { all.push(/base/.test(f) ? sequence('Check', CHECK) : sequence('Main', MAIN)); } else { into.all.push(projectItem(path.basename(f), f)); }
                }
                return true;
            },
            save() { return true; },
            saveAs(to) { fs.writeFileSync(to, 'project'); p.path = to; return true; },
        };
        return p;
    }

    const app = {
        version: '26.2.0', build: '1', path: options.app || '/', project: project(options.start || '/start.prproj', []),
        enableQE() { context.qe = qe; },
        openDocument(file) {
            if (!fs.existsSync(file) && !options.anyFile) { return false; }
            app.project = project(file, [sequence(/Main/.test(file) ? 'Main' : 'Check', /Main/.test(file) ? MAIN : CHECK)]);
            return true;
        },
        newProject(file) { app.project = project(file, []); return true; },
        openFCPXML(file, to) { app.project = project(to, [sequence('Main', MAIN)]); return true; },
    };
    const named = (names) => (n) => (names.includes(n) ? { name: n } : { name: '' });
    const EFFECTS = ['Crop', 'Levels', 'Gaussian Blur', 'Gaussian Blur (Legacy)', 'Transform', 'Lumetri Color'];
    function qeTrack(t, sound) {
        const items = t.all.slice().sort((a, b) => a.start.seconds - b.start.seconds);
        return {
            numItems: items.length,
            getItemAt: (i) => ({
                type: 'Clip', start: items[i].start,
                addTransition: (x, atStart, long) => { if (!/^\d\d:\d\d:\d\d:\d\d$/.test(long)) { throw new Error('duration ' + long); } return true; },
                addVideoEffect: (e) => { items[i].own.push(component(e.name, 'AE.' + e.name, ['a', 'b', 'c', 'd', 'e', 'f'])); return true; },
            }),
            sound,
        };
    }
    const qe = {
        project: {
            getVideoTransitionList: () => ['Cross Dissolve'], getAudioTransitionList: () => ['Constant Power'], getVideoEffectList: () => EFFECTS,
            getVideoTransitionByName: named(['Cross Dissolve', 'Cross Dissolve (Legacy)', 'Dip to Black', 'Dip to White']),
            getAudioTransitionByName: named(['Constant Power', 'Constant Gain', 'Exponential Fade']),
            getVideoEffectByName: named(EFFECTS),
            getActiveSequence: () => {
                const s = app.project.activeSequence;
                return {
                    CTI: { timecode: '00:00:00:00' },
                    getVideoTrackAt: (i) => qeTrack(s.video[i]), getAudioTrackAt: (i) => qeTrack(s.audioTracks[i], true),
                    addTracks(n, after, sounds) {
                        for (let i = 0; i < n; i += 1) { s.video.push(track('Video ' + (s.video.length + 1))); }
                        for (let i = 0; i < (sounds || 0); i += 1) { s.audio.push(track('Audio ' + (s.audio.length + 1))); }
                    },
                    exportFramePNG(at, file) { state.frames += 1; fs.writeFileSync(file + '.png', 'png'); },
                };
            },
        },
    };

    // ExtendScript's files.
    function File(p) {
        if (!(this instanceof File)) { return new File(p); }
        this.fsName = path.resolve(String(p)); this.name = encodeURI(path.basename(this.fsName));
    }
    Object.defineProperties(File.prototype, {
        exists: { get() { return fs.existsSync(this.fsName); } }, length: { get() { return this.exists ? fs.statSync(this.fsName).size : 0; } },
    });
    File.prototype.rename = function (n) { fs.renameSync(this.fsName, path.join(path.dirname(this.fsName), n)); return true; };
    File.prototype.copy = function (to) { try { fs.copyFileSync(this.fsName, to); return true; } catch (e) { return false; } };
    File.prototype.open = function (mode) { this.writes = mode === 'w'; this.text = ''; return this.writes || this.exists; };
    File.prototype.read = function () { return fs.readFileSync(this.fsName, 'utf8'); };
    File.prototype.write = function (text) { this.text += text; return true; };
    File.prototype.close = function () { if (this.writes) { fs.writeFileSync(this.fsName, this.text); } return true; };
    File.prototype.remove = function () { try { fs.unlinkSync(this.fsName); return true; } catch (e) { return false; } };
    function Folder(p) { this.fsName = path.resolve(String(p)); this.name = encodeURI(path.basename(this.fsName)); }
    Object.defineProperty(Folder.prototype, 'exists', { get() { return fs.existsSync(this.fsName); } });
    Folder.prototype.create = function () { fs.mkdirSync(this.fsName, { recursive: true }); return true; };
    Folder.prototype.getFiles = function () {
        if (!this.exists) { return []; }
        return fs.readdirSync(this.fsName, { withFileTypes: true }).map((e) => new (e.isDirectory() ? Folder : File)(path.join(this.fsName, e.name)));
    };

    const context = vm.createContext({ app, File, Folder });
    const run = (file) => vm.runInContext(fs.readFileSync(file, 'utf8'), context, { filename: file });
    context.$ = { sleep: () => {}, locale: 'en_US', os: 'mock', evalFile: (f) => run(f.fsName) };
    context.$.global = vm.runInContext('this', context);
    run(path.join(__dirname, '..', '..', 'ai', 'tests', 'es3-guard.js'));
    return { app, state, context, run, eval: (script) => vm.runInContext(script, context) };
}

module.exports = { premiere, TICKS };

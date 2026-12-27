// node harness.js: host.jsx and check.jsx against mock-premiere.js.
'use strict';
const fs = require('fs');
const os = require('os');
const path = require('path');
const { premiere, TICKS } = require('./mock-premiere.js');

let checks = 0, failed = 0;
function same(what, got, wanted) {
    checks += 1;
    if (JSON.stringify(got) !== JSON.stringify(wanted)) { failed += 1; console.log(`FAILED ${what}\n  got    ${JSON.stringify(got)}\n  wanted ${JSON.stringify(wanted)}`); }
}
const here = fs.mkdtempSync(path.join(os.tmpdir(), 'bae-pr-'));
const file = (name) => { const f = path.join(here, name); fs.writeFileSync(f, name); return f; };
const a = file("a '1' \u4e00.mov"), b = file('b \u4e8c.mov');
const pr = premiere();
pr.run(path.join(__dirname, '..', 'panel', 'host.jsx'));
const raw = (name, arg) => pr.eval(`BAEPremiere.call(${JSON.stringify(name)}, ${JSON.stringify(arg || {})})`);
const call = (name, arg) => { const r = raw(name, arg); return r.startsWith('BAE_ERROR:') ? r : JSON.parse(r); };

// ExtendScript keeps all of ES3's words to itself, the unused ones too: a script with one of them as
// a name does not load. (node does not mind. Found out in a real Premiere.)
const KEPT = ('abstract boolean byte char class const debugger double enum export extends final float goto implements import int ' +
    'interface long native package private protected public short static super synchronized throws transient volatile let yield').split(' ');
for (const f of ['panel/host.jsx', 'check/check.jsx', 'check/ae.jsx']) {
    const text = fs.readFileSync(path.join(__dirname, '..', f), 'utf8')
        .replace(/\/\*[^]*?\*\/|\/\/.*|"(?:[^"\\\n]|\\.)*"|'(?:[^'\\\n]|\\.)*'/g, ' ');
    same(`${f}: names that ExtendScript keeps`, KEPT.filter((w) => new RegExp('(^|[^.\\w$])' + w + '(?![\\w$])').test(text)), []);
}

same('no sequence', call('place', { file: a }), 'BAE_ERROR:no sequence is open');
pr.app.openDocument(file('Main.prproj'));
const s = pr.app.project.activeSequence;
same('state', call('state').sequence, { id: s.sequenceID, name: 'Main', playhead: '0', frame: String(TICKS / 25), width: 1920, height: 1080, selected: 0 });
same('missing file', call('place', { file: path.join(here, 'none.mov') }), 'BAE_ERROR:no such file: ' + path.join(here, 'none.mov'));

// At 2 s both tracks have clips: a third is made. At 6 s the second one is free.
s.setPlayerPosition(String(2 * TICKS));
let r = call('place', { file: a, name: 'Title', duration: String(4 * TICKS) });
same('placed above everything', [r.track, r.start, r.end], [2, String(2 * TICKS), String(6 * TICKS)]);
r = call('place', { file: a, at: String(6 * TICKS), duration: String(TICKS) });
same('placed on the lowest free track', r.track, 1);
// One with sound: on A1 there is something until 5 s, so a second track is made; after it A1 is free.
r = call('place', { file: a, at: String(3 * TICKS), duration: String(TICKS), sound: true });
same('its sound on a track of its own', [r.track, s.audio.length, s.audio[1].all.map((c) => c.start.seconds), s.audio[0].all.length], [3, 2, [3], 1]);
r = call('place', { file: a, at: String(12 * TICKS), duration: String(TICKS), sound: true });
same('its sound where there is room', [r.track, s.audio[0].all.map((c) => c.start.seconds)], [0, [0, 12]]);
for (const t of [...s.video, ...s.audio]) { t.all.splice(0, t.all.length, ...t.all.filter((c) => ![3, 12].includes(c.start.seconds))); }
s.video.pop(); s.audio.pop();
const bin = pr.app.project.rootItem.all[0];
same('one item in one bin', [bin.name, bin.all.map((i) => i.name)], ['BAE', ['Title']]);

same('swap', call('swap', { files: [{ from: a.toUpperCase(), to: b }] }), [{ from: a.toUpperCase(), to: b, items: 1, done: 1 }]);
same('the clips show the new one', s.video[2].all[0].projectItem.media, b);
same('used', call('used', { files: [a, b] }), [b]);
same('swap to a file that is not there', call('swap', { files: [{ from: b, to: b + 'x' }] })[0].done, 0);

same('nothing selected', call('take', { file: path.join(here, 't.prproj') }), 'BAE_ERROR:nothing is selected');
s.video[0].all[1].chosen = true;
r = call('take', { file: path.join(here, 't.prproj') });
same('taken', [r.sequence, r.clips], ['Main', [{ kind: 'video', track: 0, start: String(5 * TICKS), end: String(8 * TICKS) }]]);
same('covered', [call('cover', { clips: r.clips }), s.video[0].all.map((c) => c.disabled)], [{ done: 1 }, [false, true]]);
const heard = [{ kind: 'audio', track: 0, start: '0', end: String(5 * TICKS) }];
same('a sound that nothing takes over stays', [call('cover', { clips: heard }), s.audio[0].all[0].disabled], [{ done: 0 }, false]);
same('a sound that is in the movie', [call('cover', { clips: heard, sound: true }), s.audio[0].all[0].disabled], [{ done: 1 }, true]);

// The panel, with a BAE that says what the test wants.
async function panel() {
    const { BaeSync } = require('../panel/sync.js');
    const { Bae, stateFile } = require('../panel/bae.js').BaeLink;
    const said = [], asked = [];
    const live = { comps: [], here: true };
    const comp = (id, name, movie, old, state = 'ready') => ({ id, name, file: movie, old, state, width: 1920, height: 1080, rate: [25, 1], frames: 100 });
    const bae = {
        async ask(what, more) {
            asked.push([what, more]);
            if (!live.here) { return null; }
            return { hello: { app: 'BAE', folder: here }, send: { id: 7 }, take: { id: 8 }, comps: { comps: live.comps }, shown: {} }[what];
        },
    };
    const host = async (name, arg) => { const r = call(name, arg); if (typeof r === 'string') { throw new Error(r.slice(10)); } return r; };
    pr.app.openDocument(file('Main.prproj'));
    const s = pr.app.project.activeSequence;
    const sync = new BaeSync(bae, host, (now) => said.push(now));
    const last = () => said[said.length - 1];
    const clips = () => s.video.flatMap((t, i) => t.all.map((c) => [i, c.start.seconds, path.basename(c.projectItem.media)])).filter((c) => c[2] !== 'clip_a.mov');
    const movies = ['Title 1.mov', 'Title 2.mov', 'Title 3.mov'].map(file);

    live.here = false;
    await sync.look();
    same('BAE is not open', last(), { state: 'no-bae' });
    live.here = true;
    s.setPlayerPosition(String(9 * TICKS));
    live.comps = [comp(7, 'Title', null, [], 'waiting')];
    await sync.place();
    same('nothing until it is rendered', [clips(), last()], [[], { state: 'waiting' }]);
    live.comps = [comp(7, 'Title', null, [], { rendering: { done: 3, total: 100 } })];
    await sync.look();
    same('how far it is', last(), { state: 'rendering', name: 'Title', done: 3, total: 100 });
    // The playhead has moved on meanwhile: it goes where it was asked for.
    s.setPlayerPosition(String(20 * TICKS));
    live.comps = [comp(7, 'Title', movies[0], [])];
    await sync.look();
    same('on the timeline', clips(), [[0, 9, 'Title 1.mov']]);

    // A newer movie: not while Premiere plays.
    live.comps = [comp(7, 'Title', movies[1], [movies[0]])];
    s.setPlayerPosition(String(20.7 * TICKS));
    await sync.look();
    same('playing', clips(), [[0, 9, 'Title 1.mov']]);
    await sync.look();
    same('changed', [clips(), said.filter((x) => x.what === 'changed').length], [[[0, 9, 'Title 2.mov']], 1]);
    same('the old one can go', asked.filter((a) => a[0] === 'shown'), [['shown', { files: [] }]]);
    await sync.look();
    same('once', asked.filter((a) => a[0] === 'shown').length, 1);

    // Not by itself: when the button is clicked. The first movie is still in the project: another clip.
    sync.auto = false;
    s.video[1].overwriteClip(call('place', { file: movies[0], at: String(30 * TICKS) }) && pr.app.project.rootItem.all[0].all.find((i) => i.media === movies[0]), String(40 * TICKS));
    live.comps = [comp(7, 'Title', movies[2], movies.slice(0, 2))];
    await sync.look();
    same('left as it is', clips().map((c) => c[2]).sort(), ['Title 1.mov', 'Title 1.mov', 'Title 2.mov']);
    await sync.look(true);
    same('all of them', clips().map((c) => c[2]), ['Title 3.mov', 'Title 3.mov', 'Title 3.mov']);

    // Selected clips: a comp, and its movie above them.
    await sync.take();
    same('nothing selected', last(), { state: 'failed', why: 'nothing is selected' });
    s.video[0].all[1].chosen = true;
    live.comps.push(comp(8, 'Cut', null, [], 'waiting'));
    await sync.take();
    live.comps[1] = comp(8, 'Cut', file('Cut 1.mov'), []);
    await sync.look();
    same('above them', [clips().filter((c) => c[2] === 'Cut 1.mov'), s.video[0].all[1].disabled], [[[1, 5, 'Cut 1.mov']], true]);
    live.comps = [comp(9, 'Bad', null, [], { failed: 'disk full' })];
    bae.ask = ((ask) => (what, more) => (what === 'send' ? Promise.resolve({ id: 9 }) : ask(what, more)))(bae.ask);
    await sync.place();
    same('a render that failed', said.filter((x) => x.state === 'failed').pop(), { state: 'failed', why: 'disk full' });

    // How it finds BAE.
    same('state on Windows', stateFile('D:\\data\\AppData\\Roaming'), 'D:/data/AppData/Local/BAE/State/premiere-link.json');
    const sent = [];
    let answers = true;
    const one = new Bae((f) => (answers ? JSON.stringify({ port: 5, token: 't' }) : null), '/u', async (url, o) => {
        sent.push([url, JSON.parse(o.body)]);
        if (!answers) { throw new Error('refused'); }
        return { ok: true, json: async () => ({ app: 'BAE' }) };
    });
    same('asked', [await one.ask('hello', { a: 1 }), sent[0]], [{ app: 'BAE' }, ['http://127.0.0.1:5/link', { token: 't', do: 'hello', a: 1 }]]);
    answers = false;
    same('closed', [await one.ask('hello'), await one.ask('hello'), sent.length], [null, null, 2]);
}

// The runner with everything there: every step works.
panel().then(() => require('./rehearse.js')({ root: path.join(here, 'check') })).then((out) => {
    const steps = Object.values(out.steps);
    same('steps that failed', steps.filter((x) => x.error || x.skipped), []);
    same('steps', steps.length, out.count);
    const answers = JSON.stringify(steps);
    same('attempts that failed', (answers.match(/"error":"[^"]*"/g) || []), []);
    // BAE's projects do not open: the XML instead. That is not there either: only what hangs on
    // it is left out.
    return require('./rehearse.js')({ root: path.join(here, 'check2'), without: ['base.prproj', 'Main.prproj', 'Main.xml'] });
}).then((out) => {
    const of = (n) => out.steps[n];
    same('the XML instead', [!!of('open_base').result.project.error, of('open_base').result.xml.sequences, !!of('movie_check').error], [true, 1, false]);
    same('left out', [!!of('open_comp').error, of('panel_place').skipped, of('panel_swap').skipped, !!of('movie_otio').error],
        [true, 'open_comp failed', 'panel_place failed', false]);
    fs.rmSync(here, { recursive: true, force: true });
    console.log(`${checks} checks, ${failed} failed`);
    process.exit(failed ? 1 : 0);
}).catch((e) => { console.log(e.stack); process.exit(1); });

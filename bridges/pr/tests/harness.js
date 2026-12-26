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
pr.run(path.join(__dirname, '..', 'host.jsx'));
const raw = (name, arg) => pr.eval(`BAEPremiere.call(${JSON.stringify(name)}, ${JSON.stringify(arg || {})})`);
const call = (name, arg) => { const r = raw(name, arg); return r.startsWith('BAE_ERROR:') ? r : JSON.parse(r); };

// ExtendScript keeps all of ES3's words to itself, the unused ones too: a script with one of them as
// a name does not load. (node does not mind. Found out in a real Premiere.)
const KEPT = ('abstract boolean byte char class const debugger double enum export extends final float goto implements import int ' +
    'interface long native package private protected public short static super synchronized throws transient volatile let yield').split(' ');
for (const f of ['host.jsx', 'check/check.jsx', 'check/ae.jsx']) {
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

// The runner with everything there: every step works.
require('./rehearse.js')({ root: path.join(here, 'check') }).then((out) => {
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
});

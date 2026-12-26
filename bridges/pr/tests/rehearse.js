// The extension's runner.js with the mock instead of Premiere, in a folder like the one that goes to
// the Windows computer. As a program (node rehearse.js ROOT) it is Premiere for run.ps1:
// BAE_REHEARSE_CRASH / BAE_REHEARSE_HANG name a step in which it ends or stops answering, once.
'use strict';
const fs = require('fs');
const path = require('path');
const vm = require('vm');
const { premiere } = require('./mock-premiere.js');
const PR = path.join(__dirname, '..');

function folder(root, without = []) {
    fs.mkdirSync(path.join(root, 'files', 'live'), { recursive: true });
    for (const f of ['base.prproj', 'base.xml', 'base25.prproj', 'premiere.xml', 'Main-flat.xml', 'Main-unmarked.xml', 'Main-unlinked.xml', 'Main-bare.xml', 'Main-named.xml', 'Main.prproj', 'Main.xml', 'Main.otio', 'ae.prproj', 'live/a.mov', 'live/b.mov']) {
        if (!without.includes(f)) { fs.writeFileSync(path.join(root, 'files', f), f); }
    }
    for (const f of ['panel/host.jsx', 'check/check.jsx', 'check/ae.jsx']) { fs.copyFileSync(path.join(PR, f), path.join(root, path.basename(f))); }
}

function start(root, extension, stop) {
    const app = path.join(root, 'app');
    const presets = path.join(app, 'MediaIO', 'systempresets', 'x');
    fs.mkdirSync(presets, { recursive: true });
    for (const p of ['Apple ProRes 422 HQ.epr', 'Apple ProRes 4444.epr', 'WAV 48 kHz 16-bit.epr']) { fs.writeFileSync(path.join(presets, p), ''); }
    const pr = premiere({ root, app });
    const once = (kind, step) => {
        const mark = path.join(root, 'results', kind + '-done');
        if (process.env['BAE_REHEARSE_' + kind] !== step || fs.existsSync(mark)) { return false; }
        fs.writeFileSync(mark, '');
        return true;
    };
    const evalScript = (script, then) => {
        const step = (/BAECheck\.run\("(\w+)"\)/.exec(script) || [])[1];
        if (step && once('CRASH', step)) { process.exit(3); }
        if (step && once('HANG', step)) { return; }
        let answer;
        try { answer = String(pr.eval(script)); } catch (e) { answer = 'EvalScript error.'; if (stop) { stop(e); } }
        setTimeout(() => then(answer), 0);
    };
    const source = fs.readFileSync(path.join(extension, 'runner.js'), 'utf8');
    const element = { textContent: '' };
    vm.runInNewContext(source, {
        require, process, setTimeout, __dirname: extension, console,
        window: { __adobe_cep__: { evalScript } }, document: { getElementById: () => element },
    }, { filename: 'runner.js' });
    return pr;
}

module.exports = ({ root, without }) => new Promise((resolve, reject) => {
    folder(root, without);
    const extension = path.join(root, 'extension');
    fs.mkdirSync(extension);
    fs.copyFileSync(path.join(PR, 'check', 'extension', 'runner.js'), path.join(extension, 'runner.js'));
    fs.writeFileSync(path.join(extension, 'root.txt'), root);
    const pr = start(root, extension, reject);
    const results = path.join(root, 'results');
    const wait = () => {
        if (!fs.existsSync(path.join(results, 'finished.json'))) { setTimeout(wait, 20); return; }
        const steps = {};
        for (const f of fs.readdirSync(path.join(results, 'steps'))) { steps[path.basename(f, '.json')] = JSON.parse(fs.readFileSync(path.join(results, 'steps', f), 'utf8')); }
        resolve({ steps, count: JSON.parse(pr.eval('BAECheck.steps()')).length });
    };
    wait();
});

if (require.main === module) {
    const [root, extension] = process.argv.slice(2);
    if (process.env.BAE_REHEARSE_FOLDER) { folder(root); process.exit(0); }
    start(root, extension);
    // Like Premiere, it stays open.
    setInterval(() => {}, 1000);
}

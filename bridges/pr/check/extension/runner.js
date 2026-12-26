// Runs the steps of check.jsx in Premiere, one after the other, and writes down each answer
// as soon as it is there. run.ps1 watches it from outside: a step during which Premiere shows a
// window or stops answering never comes back here.
//
//   <root>/results/steps/<name>.json   what a step gave; a step that has one is not run again
//   <root>/results/now.json            the step that runs, when it began, how long it may take
//   <root>/results/finished.json       all steps are done
//   <root>/results/press.json          keys a step wants pressed (its answer has `press`): run.ps1
//   <root>/results/pressed.json        does that and says so here; then the step's second half runs
(function () {
    'use strict';
    var fs = require('fs'), path = require('path');
    var root = String(fs.readFileSync(path.join(__dirname, 'root.txt'), 'utf8')).replace(/^\uFEFF/, '').trim();
    var results = path.join(root, 'results'), dir = path.join(results, 'steps');
    var lock = path.join(results, 'runner-' + process.ppid + '.lock');

    function write(file, value) {
        fs.writeFileSync(file + '.part', JSON.stringify(value, null, 1));
        fs.renameSync(file + '.part', file);
    }
    function done(name) { return path.join(dir, name + '.json'); }
    function read(name) {
        try { return JSON.parse(fs.readFileSync(done(name), 'utf8')); } catch (e) { return null; }
    }
    function eval_(script, then) { window.__adobe_cep__.evalScript(script, then); }
    function show(text) { document.getElementById('now').textContent = text; }

    fs.mkdirSync(dir, { recursive: true });
    // run.ps1 -Only: not all of them.
    var only = null;
    try { only = JSON.parse(fs.readFileSync(path.join(results, 'only.json'), 'utf8').replace(/^\uFEFF/, '')); } catch (e) { /* all */ }
    // The unseen one and the panel can both be there: the first runs.
    try { fs.closeSync(fs.openSync(lock, 'wx')); } catch (e) { show('Already running.'); return; }

    /* A window that waits for somebody keeps every script from running ("EvalScript error."):
       that is not a script that does not load. run.ps1 closes it. */
    function load(then) {
        eval_('try{String(1+1)}catch(e){"no"}', function (raw) {
            if (String(raw) !== '2') {
                show('Premiere does not run scripts now: ' + raw);
                setTimeout(function () { load(then); }, 2000);
                return;
            }
            var files = ['host.jsx', 'check.jsx'].map(function (f) {
                return '$.evalFile(new File(' + JSON.stringify(path.join(root, f).replace(/\\/g, '/')) + '));';
            });
            eval_('try{$.global.BAECheckRoot=' + JSON.stringify(root.replace(/\\/g, '/')) + ';' + files.join('') +
                'BAECheck.steps()}catch(e){"FAILED "+(e.fileName||"")+" "+e.line+": "+e.message}', function (raw) {
                var steps;
                try { steps = JSON.parse(raw); } catch (e) {
                    // (A window may have come up in between.)
                    if (raw === 'EvalScript error.' && (load.again = (load.again || 0) + 1) < 5) { setTimeout(function () { load(then); }, 2000); return; }
                    write(path.join(results, 'broken.json'), { error: 'the scripts did not load', answer: String(raw).slice(0, 500) });
                    return;
                }
                then(steps);
            });
        });
    }

    /* What a step needs was perhaps done before Premiere was started anew: then once more. */
    var here = {};
    function ready(steps, name, then) {
        if (!name || here[name]) { then(); return; }
        var of = steps.filter(function (s) { return s.name === name; })[0];
        ready(steps, of && of.needs, function () {
            here[name] = true;
            // (Saving again would save something else.)
            if (name === 'save_check') { then(); return; }
            eval_('BAECheck.run(' + JSON.stringify(name) + ')', function () { then(); });
        });
    }

    /* Real keys, one list after the other until something is another way than before. Premiere
       takes them only while no script runs. */
    function pressed(name, answer, then) {
        var lists = answer.result && answer.result.press, asked = path.join(results, 'press.json'), said = path.join(results, 'pressed.json');
        if (!lists) { then(); return; }
        answer.tries = [];
        (function one(i) {
            var waited = 0;
            if (i === lists.length) { then(); return; }
            try { fs.unlinkSync(said); } catch (e) { /* none */ }
            write(asked, { step: name, commands: lists[i] });
            (function look() {
                var told = null;
                try { told = JSON.parse(fs.readFileSync(said, 'utf8').replace(/^\uFEFF/, '')); } catch (e) { /* not yet */ }
                if (!told && (waited += 250) < 120000) { setTimeout(look, 250); return; }
                setTimeout(function () {
                    eval_('BAECheck.after(' + JSON.stringify(name) + ')', function (raw) {
                        var after;
                        try { after = JSON.parse(raw); } catch (e) { after = { error: String(raw).slice(0, 500) }; }
                        answer.tries.push({ commands: lists[i], keys: told, after: after });
                        if (after.changed || (told && !told.ok)) { then(); return; }
                        one(i + 1);
                    });
                }, 1200);
            }());
        }(0));
    }

    function next(steps) {
        var step = steps.filter(function (s) { return (!only || only.indexOf(s.name) >= 0) && !fs.existsSync(done(s.name)); })[0];
        if (!step) {
            write(path.join(results, 'finished.json'), { at: new Date().toISOString() });
            show('Done.');
            return;
        }
        var before = step.needs && (read(step.needs) || (only && {}));
        if (step.needs && (!before || before.error || before.skipped)) {
            write(done(step.name), { step: step.name, skipped: step.needs + ' failed' });
            next(steps);
            return;
        }
        // One that Premiere got stuck in before is written down as such by run.ps1.
        write(path.join(results, 'now.json'), { step: step.name, began: Date.now(), minutes: step.minutes });
        show(step.name);
        ready(steps, step.needs, function () {
            eval_('BAECheck.run(' + JSON.stringify(step.name) + ')', function (raw) {
                var answer;
                try { answer = JSON.parse(raw); } catch (e) { answer = { step: step.name, error: 'answer: ' + String(raw).slice(0, 500) }; }
                here[step.name] = true;
                pressed(step.name, answer, function () {
                    if (!fs.existsSync(done(step.name))) { write(done(step.name), answer); }
                    setTimeout(function () { next(steps); }, 50);
                });
            });
        });
    }

    load(next);
}());

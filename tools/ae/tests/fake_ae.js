// Plays After Effects for leftover_project.sh (osascript -l JavaScript): runs the script that aectl sends (`DoScriptFile
// "<path>"` or `DoScript "<source>"`) against a project kept in a JSON file. As AE, it gives back no value.
ObjC.import("Foundation");

function read(path) {
    const text = $.NSString.stringWithContentsOfFileEncodingError(path, $.NSUTF8StringEncoding, null);
    return text.isNil() ? null : ObjC.unwrap(text);
}

function write(path, text) {
    $(text).writeToFileAtomicallyEncodingError(path, false, $.NSUTF8StringEncoding, null);
}

function run([store, sent]) {
    const project = JSON.parse(read(store));
    function changed(by) {
        Object.assign(project, by);
        project.revision++;
    }
    project.renderQueue = { rendering: false };
    project.add = n => changed({ numItems: project.numItems + n, dirty: true });
    project.save = file => Object.assign(project, { file, dirty: false });
    project.close = () => !!Object.assign(project, { file: null, numItems: 0, dirty: false, revision: 1 });
    function File(path) {
        this.path = path;
    }
    File.prototype = {
        open(mode) { this.text = ""; return mode === "w" || read(this.path) !== null; },
        read() { return read(this.path); },
        write(text) { this.text += text; },
        close() { if (this.text) write(this.path, this.text); },
        remove() { $.NSFileManager.defaultManager.removeItemAtPathError(this.path, null); },
    };
    // What a script finds in AE. `$` is taken here: its evalFile goes by another name.
    globalThis.app = { project, beginSuppressDialogs() {}, endSuppressDialogs() {} };
    globalThis.File = File;
    globalThis.CloseOptions = { DO_NOT_SAVE_CHANGES: 0 };
    globalThis.evalFile = file => (0, eval)(read(file.path));
    const file = sent.match(/DoScriptFile "([^"]*)"/);
    const source = file ? read(file[1]) : sent.match(/DoScript "([^]*)" -e end timeout/)[1];
    (0, eval)(source.replace("$.evalFile", "evalFile"));
    write(store, JSON.stringify(project));
    return 0;
}

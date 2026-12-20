// Renders frame 1 of each clip of tests/ae_hevc10.rs into <ROOT>/ae as a
// 16-bit PNG: 16 bpc project, no colour management. Set ROOT first, e.g.
// `var BAE_1138_ROOT = "/private/tmp/bae-1138"; $.evalFile(".../hevc10_render.jsx");`
// (AE needs real paths: /private/tmp, not /tmp).
var ROOT = typeof BAE_1138_ROOT === "string" ? BAE_1138_ROOT : "/private/tmp/bae-1138";
var NAMES = ["natural-hevc10-709", "natural-hevc10-pq", "natural-h264-709",
             "pattern-hevc10-709", "pattern-hevc10-pq", "pattern-h264-709"];
if (app.project) { app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES); }
app.newProject();
var p = app.project;
p.bitsPerChannel = 16;
p.linearBlending = false;
var cm = "unset";
try { p.workingSpace = ""; cm = "none"; } catch (e) { cm = "error " + e.message; }
var out = ["bpc " + p.bitsPerChannel + ", working space: " + cm];
var tmpl = "_HIDDEN X-Factor 16";
for (var i = 0; i < NAMES.length; i++) {
    var name = NAMES[i];
    var f = p.importFile(new ImportOptions(new File(ROOT + "/" + name + ".mp4")));
    var fps = f.frameRate;
    var comp = p.items.addComp(name, f.width, f.height, f.pixelAspect, f.duration, fps);
    comp.layers.add(f);
    var rq = p.renderQueue.items.add(comp);
    rq.timeSpanStart = 1 / fps;
    rq.timeSpanDuration = 1.5 / fps;
    var om = rq.outputModule(1);
    om.applyTemplate(tmpl);
    om.file = new File(ROOT + "/ae/" + name + "_[#####].png");
    out.push(name + ": " + f.width + "x" + f.height + " @" + fps + " dur " + f.duration);
}
p.renderQueue.render();
out.join("\n");

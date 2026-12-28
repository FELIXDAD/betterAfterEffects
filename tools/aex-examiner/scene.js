// The scenes the examiner is asked in, for After Effects and for BAE alike. `WAVE`: a sound
// file; `CHANGE(effect, n)`: sets the slider the examiner is told of; `DRAW(name, comp,
// times)`: saves frames (BAE draws them afterwards).
var W = 320, H = 180;
app.project.bitsPerChannel = 8;

function comp(name, fps, seconds) {
    return app.project.items.addComp(name, W, H, 1, seconds, fps);
}
function solid(c, name, color) {
    return c.layers.addSolid(color, name, W, H, 1);
}
function note(text, more) {
    var m = new MarkerValue(text), k;
    for (k in more || {}) m[k] = more[k];
    return m;
}
function examined(c, n) {
    var l = solid(c, "effect", [0.2, 0.4, 0.6]);
    var all = l.property("ADBE Effect Parade");
    // (After Effects hands on what the examiner's questions were answered with.)
    try { all.addProperty("BAE Examiner"); } catch (e) { say(e.message); }
    var fx = all.property(1);
    fx.property(1).setValue(n);
    return fx;
}

// (BAE has not all of the ways to show time.)
function SET(name, value) {
    try { app.project[name] = value; } catch (e) { say(e.message); }
}

var first = comp("first", 25, 4);
var still = solid(first, "still", [0.5, 0.5, 0.5]);
solid(first, "changed layer", [1, 0.5, 0]);
var kinds = ["point", "spot", "parallel", "ambient", "changed", "environment"];
var types = [LightType.POINT, LightType.SPOT, LightType.PARALLEL, LightType.AMBIENT, LightType.POINT, LightType.ENVIRONMENT];
for (var k = 0; k < kinds.length; k += 1) {
    var light = first.layers.addLight(kinds[k] + " light", [W / 2, H / 2]);
    try { light.lightType = types[k]; } catch (e) { say("no " + kinds[k] + " light: " + e.message); }
}
first.layers.addCamera("camera", [W / 2, H / 2]);
first.layers.addText("text").name = "text";
var draft = solid(first, "draft layer", [0, 1, 0]);
draft.quality = LayerQuality.DRAFT;
draft.samplingQuality = LayerSamplingQuality.BICUBIC;
var dissolved = solid(first, "dissolved layer", [0, 0, 1]);
dissolved.blendingMode = BlendingMode.DANCING_DISSOLVE;
var sound = app.project.importFile(new ImportOptions(new File(WAVE)));
first.layers.add(sound).name = "sound";
var marks = still.property("ADBE Marker");
marks.setValueAtTime(0.4, note("a layer's 标记", { duration: 0.6, chapter: "ch", url: "https://example.org", frameTarget: "_top", label: 5, protectedRegion: false }));
var cue = note("", { eventCuePoint: false, cuePointName: "cue" });
cue.setParameters({ one: "1", two: "zwei" });
marks.setValueAtTime(1, cue);
first.markerProperty.setValueAtTime(0, note("the comp's"));
first.markerProperty.setValueAtTime(2, note("protected", { duration: 1, protectedRegion: true, label: 9 }));
var fx = examined(first, 1);

// Drop-frame time that starts at an hour.
var drop = comp("drop", 29.97, 10);
drop.dropFrame = true;
drop.displayStartTime = 3600;
solid(drop, "changed layer", [1, 0.5, 0]);
var other = examined(drop, 2);

// Layers that move by expressions, and what plug-ins ask of other times.
var moving = comp("moving", 25, 4);
var led = solid(moving, "led layer", [1, 0, 0]);
led.position.expression = "[40 + 60 * time * time, 90 - 20 * time]";
led.rotation.setValueAtTime(0, 0);
led.rotation.setValueAtTime(2, 90);
var child = solid(moving, "child layer", [0, 1, 1]);
child.parent = led;
child.opacity.expression = "value - 10 * time";
var words = moving.layers.addText("AV");
words.name = "moving text";
words.scale.setValueAtTime(0, [50, 50]);
words.scale.setValueAtTime(2, [150, 150]);
var view = moving.layers.addCamera("moving camera", [W / 2, H / 2]);
view.zoom.expression = "300 + 100 * time";
view.position.expression = "[160 + 10 * time, 90, -400]";
var seen = examined(moving, 3);
var own = seen.propertyGroup(2);
own.threeDLayer = true;
var mask = own.property("ADBE Mask Parade").addProperty("ADBE Mask Atom").property("ADBE Mask Shape");
function box(x) {
    var s = new Shape();
    s.vertices = [[x, 20], [x + 80, 20], [x + 80, 120], [x, 120]];
    s.closed = true;
    return s;
}
mask.setValueAtTime(0, box(10));
mask.setValueAtTime(2, box(110));

DRAW("drop", drop, [0.5]);
first.openInViewer();
CHANGE(fx, 1);
app.project.timeDisplayType = TimeDisplayType.FRAMES;
SET("displayStartFrame", 1);
CHANGE(fx, 2);
SET("displayStartFrame", 0);
SET("framesUseFeetFrames", true);
SET("feetFramesFilmType", FeetFramesFilmType.MM35);
CHANGE(fx, 3);
SET("feetFramesFilmType", FeetFramesFilmType.MM16);
CHANGE(fx, 4);
SET("framesUseFeetFrames", false);
app.project.timeDisplayType = TimeDisplayType.TIMECODE;
CHANGE(other, 5);
drop.dropFrame = false;
CHANGE(other, 6);
app.project.bitsPerChannel = 16;
CHANGE(fx, 7);
app.project.workingSpace = "sRGB IEC61966-2.1";
CHANGE(fx, 8);
app.project.linearizeWorkingSpace = true;
app.project.bitsPerChannel = 32;
CHANGE(fx, 9);
CHANGE(fx, 10);
app.project.linearizeWorkingSpace = false;
app.project.workingSpace = "HDTV (Rec. 709)";
CHANGE(fx, 11);
app.project.workingSpace = "Adobe RGB (1998)";
CHANGE(fx, 12);
app.project.workingSpace = "";
app.project.linearizeWorkingSpace = false;
app.project.bitsPerChannel = 8;
// What changes the project comes last.
CHANGE(fx, 20);
CHANGE(fx, 21);
drop.dropFrame = true;
DRAW("first", first, [0, 1]);
DRAW("moving", moving, [1]);

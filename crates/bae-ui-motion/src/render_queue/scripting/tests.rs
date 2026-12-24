//! `RenderQueueItem` and `OutputModule` in scripts, against what AE 26.2.1
//! says to the same scripts.

use super::super::*;
use crate::script_services::test_app::{App, check};
use serde_json::json;

/// A comp of four seconds at 24 fps, the work area from 1 to 3 s, in the
/// queue.
fn queued() -> App {
    App::new(
        r#"var c = app.project.items.addComp("Main", 320, 180, 1, 4, 24);
           c.workAreaStart = 1; c.workAreaDuration = 2; app.project.renderQueue.items.add(c); 0"#,
    )
}

/// The names the scripts below use.
const NAMES: &str = r#"var c = app.project.item(1), RQ = app.project.renderQueue, q = RQ.item(1), om = q.outputModule(1);
    function span() { return [q.timeSpanStart, q.timeSpanDuration]; }"#;

fn run(app: &mut App, source: &str) -> serde_json::Value {
    app.run(&format!("{NAMES}\n{source}"))
}

#[test]
fn a_queue_item_has_its_ae_members() {
    let mut app = queued();
    let got = run(
        &mut app,
        r#"[[q.timeSpanStart, q.timeSpanDuration, q.skipFrames, q.comment, q.logType, q.queueItemNotify, q.render, q.status,
             q.startTime, q.elapsedSeconds, q.numOutputModules, q.outputModules.length],
            q.getSetting("Time Span"), q.getSetting("Resolution"), q.getSetting("Time Span Start")]"#,
    );
    check(
        &got,
        &json!([
            [1, 2, 0, "", 3212, false, true, 3015, null, 0, 1, 1],
            "1",
            r#"({"x":1,"y":1})"#,
            "1.0"
        ]),
    );
    // The time span: moved as a whole once it is custom, with the same end
    // before; its times stay what was written.
    let got = run(
        &mut app,
        r#"var r = [];
           q.timeSpanStart = 0.5; r.push(span()); q.timeSpanDuration = 1; r.push(span()); q.timeSpanStart = 3.5; r.push(span());
           q.timeSpanStart = -1; r.push(span()); q.timeSpanStart = 0.51; q.timeSpanDuration = 1.02; r.push(span());
           c.workAreaDuration = 1; r.push(span()); q.setSetting("Time Span", "Work Area Only"); r.push(span());
           c.workAreaDuration = 2.5; r.push(span()); q.setSetting("Time Span", 0); r.push(span());
           q.setSettings({"Time Span Start": "1.0"}); r.push(span()); q.setSettings({"Time Span Duration": 2}); r.push(span());
           q.setSettings({"Time Span End": "3.5"}); r.push(span());
           q.setSettings({"Time Span Start": 0, "Time Span Duration": 1.5}); r.push(span());
           r.push(no(function () { q.timeSpanDuration = 0.01; }), no(function () { q.timeSpanStart = "x"; }),
               no(function () { q.setSetting("Time Span", 2); }));
           r"#,
    );
    check(
        &got,
        &json!([
            [0.5, 2.5],
            [0.5, 1],
            [3.5, 1],
            [-1, 1],
            [0.51, 1.02],
            [0.51, 1.02],
            [1, 1],
            [1, 2.5],
            [0, 4],
            [1, 3],
            [1, 2],
            [1, 2.5],
            [0, 2.5],
            "Value 0.01 out of range 0.04 to 89478480.",
            "Unable to set “timeSpanStart”. x is not a number.",
            "Invalid Value: <2> for key: <Time Span>"
        ]),
    );
    let got = run(
        &mut app,
        r#"q.comment = 5; q.logType = LogType.ERRORS_AND_PER_FRAME_INFO; q.queueItemNotify = 1; q.skipFrames = 2; q.render = false;
           var r = [q.comment, q.logType, q.queueItemNotify, q.skipFrames, q.status]; q.render = true;
           r.push(q.status, no(function () { q.logType = 1; }), no(function () { q.skipFrames = 100; }),
               no(function () { q.skipFrames = 1.5; }), no(function () { q.status = 1; }), no(function () { q.outputModule(2); }));
           r"#,
    );
    check(
        &got,
        &json!([
            "5",
            3214,
            true,
            2,
            3014,
            3015,
            "Unable to set “logType”. The enum is of the incorrect type.",
            "Unable to set “skipFrames”. Value 100 out of range 0 to 99.",
            "Unable to set “skipFrames”. 1.5 is not an unsigned integer.",
            "Unable to set “status”. It is a readOnly attribute.",
            "Unable to call “outputModule” because of parameter 1. Value 2 out of range 1 to 1."
        ]),
    );
    let queue = app.app.resource::<SharedRenderQueue>().unwrap().lock();
    let item = &queue.items()[0];
    assert_eq!((item.start, item.end, item.skip), (0, 59, 2));
    assert_eq!((item.comment.as_str(), item.notify), ("5", true));
    assert_eq!(item.frame_count(), 20);
}

#[test]
fn render_settings_by_name() {
    let mut app = queued();
    let got = run(&mut app, "q.getSettings()");
    check(
        &got,
        &json!({"3:2 Pulldown": "Off", "Color Depth": "Current Settings", "Disk Cache": "Read Only",
            "Effects": "Current Settings", "Field Render": "Off", "Frame Blending": "On for Checked Layers",
            "Frame Rate": "Use comp's frame rate", "Guide Layers": "All Off", "Motion Blur": "On for Checked Layers",
            "Proxy Use": "Use No Proxies", "Quality": "Best", "Resolution": "Full", "Skip Existing Files": "false",
            "Solo Switches": "Current Settings", "Time Span": "Work Area Only", "Time Span Duration": "2.0",
            "Time Span End": "3.0", "Time Span Start": "1.0", "Use comp's frame rate": "24.0", "Use this frame rate": "30.0"}),
    );
    let got = run(
        &mut app,
        r#"var F = GetSettingsFormat, r = [];
           q.setSettings({Resolution: "Half", "Proxy Use": "Use All Proxies", "Skip Existing Files": true, "Frame Rate": 1, "Use this frame rate": 12});
           var n = q.getSettings(F.NUMBER);
           r.push(n.Resolution, n["Proxy Use"], n["Skip Existing Files"], n["Frame Rate"], n["Use this frame rate"]);
           q.setSettings({Resolution: "3,3", "Frame Rate": 0, "Proxy Use": 2}); r.push(q.getSettings().Resolution, q.getSettings()["Use this frame rate"]);
           q.setSetting("Resolution", {x: 1, y: 1}); r.push(q.getSettings().Resolution);
           q.setSettings({Quality: 2, "Motion Blur": "On for Checked Layers"});
           var s = q.getSettings(F.STRING_SETTABLE); r.push("3:2 Pulldown" in s, "Use comp's frame rate" in s, "Time Span" in s, s.Quality);
           r.push(q.getSettings(F.SPEC)["Proxy Use"]);
           r"#,
    );
    check(
        &got,
        &json!([{"x": 2, "y": 2}, 1, true, 1, 12, "Third", "12.0", "Full", false, false, true, "Best",
            {"type": "int", "enums": {"Use No Proxies": 0, "Use All Proxies": 1, "Current Settings": 2, "Use Comp Proxies Only": 3},
             "enums-reverse": {"0": "Use No Proxies", "1": "Use All Proxies", "2": "Current Settings", "3": "Use Comp Proxies Only"},
             "range": [0, 3]}]),
    );
    // What becomes of the layers' switches (AE 26.2.1's numbers).
    let got = run(
        &mut app,
        r#"var r = [], K = ["Quality", "Effects", "Solo Switches", "Guide Layers"];
           function all() { var w = q.getSettings(), n = q.getSettings(F.NUMBER), a = []; for (var i = 0; i < 4; i++) a.push(w[K[i]] + " " + n[K[i]]); r.push(a.join(", ")); }
           var F = GetSettingsFormat; all();
           q.setSettings({Quality: "Wireframe", Effects: "All On", "Solo Switches": "All Off", "Guide Layers": "Current Settings"}); all();
           q.setSettings({Quality: -1, Effects: 0, "Solo Switches": 2, "Guide Layers": 0}); all();
           q.applyTemplate("Current Settings"); all(); q.applyTemplate("Draft Settings"); all(); q.applyTemplate("Best Settings"); all();
           r"#,
    );
    let best = "Best 2, Current Settings 2, Current Settings 2, All Off 0";
    check(
        &got,
        &json!([
            best,
            "Wireframe 0, All On 1, All Off 0, Current Settings 2",
            "Current Settings -1, All Off 0, Current Settings 2, All Off 0",
            "Current Settings -1, Current Settings 2, Current Settings 2, Current Settings 2",
            "Draft 1, Current Settings 2, Current Settings 2, All Off 0",
            best,
        ]),
    );
    // What is wrong, and what BAE does not have; nothing of a call that is
    // refused is set.
    let got = run(
        &mut app,
        r#"function S(o) { return no(function () { q.setSettings(o); }); }
           [S({nosuch: 1}), S({Quality: "x"}), S({Quality: 9}), S({"Use comp's frame rate": 5}), S({Resolution: "Half", "Field Render": "Upper Field First"}),
            S({Resolution: "2,3"}), q.getSettings().Resolution, no(function () { q.getSetting("nosuch"); })]"#,
    );
    check(
        &got,
        &json!([
            "Invalid Key: <nosuch> (Ignored Value: <1>)",
            "Invalid Value: <x> for key: <Quality>",
            "Invalid Value: <9> for key: <Quality>",
            "Invalid Value for key: <Use comp's frame rate>.  Property is read-only",
            "Setting “Field Render” to 1 is not supported by BAE scripting yet",
            "Setting “Resolution” to {\"x\":2,\"y\":3} is not supported by BAE scripting yet",
            "Full",
            "Invalid Key: <nosuch>"
        ]),
    );
    // Templates, by the UI's name or the English one.
    let got = run(
        &mut app,
        r#"var t = q.templates, r = [t.length >= 3]; q.timeSpanStart = 0;
           q.applyTemplate("Draft Settings"); r.push(q.getSettings().Resolution, q.getSettings()["Time Span"], span());
           q.applyTemplate(t[0]); r.push(q.getSettings().Resolution, no(function () { q.applyTemplate("nosuch"); }));
           r"#,
    );
    check(
        &got,
        &json!([
            true,
            "Half",
            "Work Area Only",
            [1, 2],
            "Full",
            "nosuch is not a valid template name."
        ]),
    );
}

/// An item's settings and an output module's kept as templates, and used on
/// another; what is called when a status changes is the item's.
#[test]
fn settings_are_saved_as_templates() {
    let mut app = queued();
    let got = run(
        &mut app,
        r#"q.setSettings({"Resolution": "Half", "Skip Existing Files": true});
           q.saveAsTemplate("Mine"); om.saveAsTemplate("Its"); q.saveAsTemplate("Mine");
           function count(list, name) { var n = 0; for (var i = 0; i < list.length; i++) if (list[i] === name) n++; return n; }
           var two = RQ.items.add(c), before = two.getSetting("Resolution");
           two.applyTemplate("Mine"); two.outputModule(1).applyTemplate("Its");
           function heard() { return 1; }
           q.onStatusChanged = heard;
           [count(q.templates, "Mine"), count(om.templates, "Its"), before === two.getSetting("Resolution"), two.getSetting("Resolution"), two.outputModule(1).name,
            RQ.item(1).onStatusChanged === heard, two.onStatusChanged === undefined, RQ.stopRendering() === undefined || RQ.stopRendering() === null, RQ.pauseRendering(true) === undefined]"#,
    );
    check(
        &got,
        &json!([
            1,
            1,
            false,
            r#"({"x":2,"y":2})"#,
            "Its",
            true,
            true,
            true,
            true
        ]),
    );
}

#[test]
fn output_modules_have_their_ae_members() {
    let mut app = queued();
    // (BAE writes the alpha of every PNG straight.)
    let got = run(
        &mut app,
        r#"om.applyTemplate("Lossless"); var r = [om.name, om.getSettings().Format, om.getSettings().Channels, om.getSettings(GetSettingsFormat.NUMBER).Depth];
           om.applyTemplate("_HIDDEN X-Factor 8 Premul"); var s = om.getSettings();
           r.push(s.Format, s.Channels, s.Color, s.Depth, s["Output Audio"], s["Resize to"], s["Use Comp Frame Number"]);
           om.applyTemplate("_HIDDEN X-Factor 16"); s = om.getSettings(); r.push(s.Color, s.Depth);
           r.push(no(function () { om.applyTemplate("nosuch"); })); r"#,
    );
    check(
        &got,
        &json!(["Lossless", "QuickTime", "RGB", 24, "PNG Sequence", "RGB + Alpha", "Straight (Unmatted)",
            "Millions of Colors+", "Off", {"x": 320, "y": 180}, "true", "Straight (Unmatted)", "Trillions of Colors+",
            "nosuch is not a valid template name."]),
    );
    let got = run(
        &mut app,
        r#"function O(o) { return no(function () { om.setSettings(o); }); }
           var N = GetSettingsFormat.NUMBER, r = [O({Channels: "RGB"}), O({"Crop Left": -2}), O({"Video Output": false}), O({"Audio Sample Rate": 5})];
           om.applyTemplate("Lossless");
           om.setSettings({"Output Audio": "Off", "Audio Bit Depth": 1, "Audio Channels": "Mono", "Audio Sample Rate": "44,100 kHz",
               Crop: true, "Crop Top": 5, "Resize to": [100, 50], "Resize Quality": "Low", "Lock Aspect Ratio": "false"});
           var n = om.getSettings(N); r.push(n["Output Audio"], n["Audio Bit Depth"], n["Audio Channels"], n["Audio Sample Rate"],
               n.Crop, n["Crop Top"], n.Resize, n["Resize to"], n["Resize Quality"], n["Lock Aspect Ratio"]);
           om.setSettings({Resize: false}); r.push(om.getSettings()["Resize to"]);
           om.setSettings({"Starting #": 5}); r.push(om.getSettings()["Use Comp Frame Number"]);
           om.setSettings({"Use Comp Frame Number": false, "Starting #": 5}); r.push(om.getSettings()["Starting #"]);
           om.postRenderAction = PostRenderAction.IMPORT_AND_REPLACE_USAGE; r.push(om.getSettings()["Post-Render Action"], om.postRenderAction);
           om.includeSourceXMP = true; r.push(om.getSettings()["Include Source XMP Metadata"]); r"#,
    );
    check(
        &got,
        &json!([
            "Invalid Value for key: <Channels>.  Property is read-only",
            "Invalid Value: <-2> for key: <Crop Left>",
            "Setting “Video Output” to false is not supported by BAE scripting yet",
            "Invalid Value: <5> for key: <Audio Sample Rate>",
            1, 1, 1, 44100, true, 5, true, {"x": 100, "y": 50}, 0, false,
            {"x": 320, "y": 180}, "true", "5", "Import & Replace Usage", 3614, "true"
        ]),
    );
    // Files: the format's extension; name parts; an item without one waits
    // for it.
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().join("out").to_string_lossy().replace('\\', "/");
    let got = run(
        &mut app,
        &format!(
            r#"var base = "{base}", r = []; function name() {{ return decodeURI(om.file.name); }}
           om.file = new File(base + "/a_[####].png"); r.push(name()); om.file = new File(base + "/b"); r.push(name());
           om.setSettings({{"Output File Info": {{"Base Path": base, "Subfolder Path": "sub", "File Name": "c.mov"}}}});
           r.push(name(), decodeURI(om.file.parent.name));
           om.setSettings({{"Output File Info": {{"Base Path": base, "File Template": "[compName]_[width].[fileExtension]"}}}}); r.push(name());
           r.push(no(function () {{ om.setSettings({{"Output File Info": {{"File Name": "x"}}}}); }}), no(function () {{ om.file = "/tmp/x.mov"; }}));
           var m = q.outputModules.add(); r.push(q.numOutputModules, m.file, q.status, q.outputModules[2].getSettings().Format);
           m.remove(); r.push(q.numOutputModules, q.status, no(function () {{ om.remove(); }}));
           q.comment = "x"; var d = q.duplicate(); r.push(RQ.numItems, d.comment, d.status, d.outputModule(1).file, d.outputModule(1).name);
           r"#
        ),
    );
    check(
        &got,
        &json!([
            "a.mov",
            "b.mov",
            "c.mov",
            "sub",
            "Main_320.mov",
            "Invalid Value for key: <Output File Info>.  With either \"File Name\" or \"File Template\", must also pass \"Base Path\".",
            "Unable to set “file”. /tmp/x.mov is not a file or folder object.",
            2,
            null,
            3013,
            "H.264",
            1,
            3015,
            "Can not delete the last OutputModule of a RenderQueueItem.",
            2,
            "x",
            3013,
            null,
            "QuickTime (Animation)"
        ]),
    );
}

/// `skipFrames` (AE 26.2.1, rendered): one frame of every n + 1, as long as
/// they were, numbered on from the first.
#[test]
fn skipped_frames() {
    let half_second = |skip| {
        let frames = Frames::of(FrameRate::FPS_24, None, (12, 35)).skipping(skip);
        let comp = FrameRate::FPS_24;
        let numbers: Vec<(i64, i64)> = frames
            .times()
            .into_iter()
            .map(|(n, t)| (n.unwrap(), comp.time_to_frame(t)))
            .collect();
        (numbers, frames.rate.as_f64())
    };
    let (numbers, rate) = half_second(4);
    assert_eq!(numbers, [(12, 12), (13, 17), (14, 22), (15, 27), (16, 32)]);
    assert!((rate - 4.8).abs() < 1e-9);
    let (numbers, rate) = half_second(1);
    assert_eq!((numbers.len(), numbers[11], rate), (12, (23, 34), 12.0));
    assert_eq!(half_second(0).0.len(), 24);
}

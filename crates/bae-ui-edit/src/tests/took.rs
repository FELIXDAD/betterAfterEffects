//! What is copied in Effect Controls, the ways of keyframes, and presets of effects.

use bae_model::Interpolation;
use bae_motion::KeyRef;
use bae_motion::effect::effects_of;
use bae_ui_panels::key_ways::{self, Way};
use bae_ui_panels::presets;

use super::*;
use crate::took::Took;

const BLUR: &str = "ADBE Gaussian Blur 2";

/// Two clips after another, the second twice as fast; picture and sound.
fn two() -> (Bench, [[PrimPath; 2]; 2]) {
    let mut b = Bench::with_effects();
    b.film(0.0, 2.0);
    b.film(2.0, 6.0);
    b.plain();
    let of = |b: &Bench, track: usize| -> [PrimPath; 2] {
        let t = b.timeline();
        let clips = t.tracks.iter().filter(|t| !t.clips().is_empty()).nth(track);
        let clips = clips.unwrap().clips().iter().map(|c| c.path.clone());
        clips.collect::<Vec<_>>().try_into().unwrap()
    };
    let (first, second) = (of(&b, 0), of(&b, 1));
    let sound = b.timeline().clip(&first[0]).unwrap().0;
    let sound = b.timeline().tracks[sound].info.kind == TrackKind::Audio;
    let all = if sound {
        [second, first]
    } else {
        [first, second]
    };
    let params = json!({"clips": [all[0][1]], "speed": 200.0, "linked": false});
    b.run("clip.set_speed", params);
    b.session.lock().sync(&b.stage);
    (b, all)
}

fn select(b: &Bench, clips: &[PrimPath]) {
    b.session.lock().selected = clips.iter().cloned().collect();
}

fn key(b: &mut Bench, path: &PrimPath, attr: &str, at: f64, value: f64) {
    let value = bae_model::Value::Float(value);
    let params =
        json!({"path": path, "attr": attr, "time": s(at), "value": value, "auto_key": true});
    b.run("attr.set_at", params);
}

fn keys(b: &Bench, path: &PrimPath, attr: &str) -> Vec<(f64, f64)> {
    let view = b.stage.prim(path).unwrap();
    let all = view.attr(attr).map(|s| &s.keyframes);
    let all = all.into_iter().flatten();
    all.map(|(t, k)| (t.as_seconds(), k.value.as_f64().unwrap()))
        .collect()
}

#[test]
fn keyframes_go_to_another_clip() {
    let (mut b, [[one, two], _]) = two();
    // (The first shows its source from the fourth second on.)
    key(&mut b, &one, "opacity", 4.5, 20.0);
    key(&mut b, &one, "opacity", 5.5, 80.0);
    let t = b.timeline();
    let of = |at: f64| KeyRef::new(one.clone(), "opacity", s(at));
    let took = Took::keys(&b.stage, &t, &[of(5.5), of(4.5)]);
    assert!(took.is_some());
    b.session.lock().took = took;
    select(&b, &[two.clone()]);
    b.session.lock().go_to(s(3.0));
    b.action("edit.paste", json!({}));
    // From the playhead on, and as far apart as they were on the timeline: of a source that goes
    // twice as fast that is twice as far.
    let own = b.timeline().clip(&two).unwrap().1.place;
    let from = own.clip_time(s(3.0)).as_seconds();
    assert_eq!(
        keys(&b, &two, "opacity"),
        [(from, 20.0), (from + 2.0, 80.0)]
    );
    // What is copied of the timeline afterwards is what is meant then.
    select(&b, &[one]);
    b.action("edit.copy", json!({}));
    assert!(b.session.lock().took.is_none());
}

#[test]
fn effects_go_to_clips_of_their_kind() {
    let (mut b, [[one, two], [low, _]]) = two();
    let blur = json!({"layers": [one], "match_name": BLUR, "values": {
        "param:0001": bae_model::Value::Float(40.0)}});
    b.run("effect.apply", blur);
    let sound = json!({"layers": [low], "match_name": "ADBE Aud Reverb"});
    b.run("effect.apply", sound);
    let t = b.timeline();
    let all: Vec<PrimPath> = [&one, &low]
        .into_iter()
        .flat_map(|c| effects_of(&b.stage, c))
        .collect();
    b.session.lock().took = Took::effects(&b.stage, &t, &all);
    select(&b, &[two.clone()]);
    b.action("edit.paste", json!({}));
    let [new] = &effects_of(&b.stage, &two)[..] else {
        panic!("{:?}", effects_of(&b.stage, &two));
    };
    let view = b.stage.prim(new).unwrap();
    assert_eq!(view.value("match_name").unwrap().as_str(), Some(BLUR));
    assert_eq!(view.value("param:0001").unwrap().as_f64(), Some(40.0));
}

#[test]
fn a_keyframe_goes_the_way_it_is_told() {
    let (mut b, [[one, _], _]) = two();
    for (at, value) in [(4.2, 0.0), (5.0, 50.0), (5.8, 100.0)] {
        key(&mut b, &one, "opacity", at, value);
    }
    let own = [KeyRef::new(one.clone(), "opacity", s(5.0))];
    for way in [
        Way::Hold,
        Way::Bezier,
        Way::Continuous,
        Way::Auto,
        Way::Linear,
    ] {
        let edits = key_ways::edits(&b.stage, &own, Some(way), None);
        b.run("key.edit", json!({ "edits": edits }));
        let now = key_ways::all_of(&b.stage, &own, key_ways::in_time);
        assert_eq!(now, Some(way));
    }
    // Ease In is the side before it alone.
    b.run("key.ease", json!({"keys": own, "mode": "ease_in"}));
    let view = b.stage.prim(&one).unwrap();
    let key = &view.attr("opacity").unwrap().keyframes[&s(5.0)];
    assert_eq!(
        (key.interp_in, key.interp_out),
        (Interpolation::Bezier, Interpolation::Linear)
    );
}

#[test]
fn a_preset_is_saved_and_put_on_other_clips() {
    let (mut b, [[one, two], sounds]) = two();
    let folder = std::env::temp_dir().join(format!("bpr-presets-{}", std::process::id()));
    b.resources
        .insert(bae_platform::AppDirs::under_root(folder.clone()));
    let blur = json!({"layers": [one], "match_name": BLUR});
    b.run("effect.apply", blur);
    let effect = effects_of(&b.stage, &one).remove(0);
    // Half a second before its end.
    key(&mut b, &effect, "param:0001", 5.5, 30.0);
    select(&b, &[one]);
    b.session.lock().effects = vec![effect];
    let params = json!({"name": "Soft: out", "anchor": "out"});
    b.action("edit.save_preset", params);
    let file = presets::folder(&b.resources).unwrap();
    let file = file.join("Soft  out.baepreset");
    let preset = presets::read(&file).unwrap_or_else(|| panic!("{}", file.display()));
    std::fs::remove_dir_all(&folder).unwrap();
    // On a longer one it is as far before the end; a sound takes nothing of it.
    let clips = [two.clone(), sounds[1].clone()];
    let mut requests = PanelRequests::default();
    let mut cx = PanelContext::new(
        &b.id,
        "Effects",
        &b.stage,
        &b.author,
        &b.resources,
        &mut requests,
    );
    let session = b.session.clone();
    crate::effects::put_preset(&session.lock(), &preset.into(), &clips, &mut cx);
    b.apply(requests);
    let new = effects_of(&b.stage, &two).remove(0);
    let end = b.timeline().clip(&two).unwrap().1.place;
    let end = end.clip_time(end.end()).as_seconds();
    assert_eq!(keys(&b, &new, "param:0001"), [(end - 0.5, 30.0)]);
    assert!(effects_of(&b.stage, &sounds[1]).is_empty());
}

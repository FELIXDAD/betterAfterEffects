//! Sound layers in the outline: Audio with its waveform, and no Transform (#2552).

use super::*;
use crate::actions::ids;
use crate::props::Node;

/// A second of 8 kHz stereo: the left channel is as loud as `left`, the right
/// one silent.
fn wav(file: &std::path::Path, left: i16) {
    let frames = 8000_u32;
    let mut wav = b"RIFF".to_vec();
    wav.extend((36 + frames * 4).to_le_bytes());
    wav.extend(b"WAVEfmt \x10\0\0\0\x01\0\x02\0");
    wav.extend(8000_u32.to_le_bytes());
    wav.extend(32000_u32.to_le_bytes());
    wav.extend(b"\x04\0\x10\0data");
    wav.extend((frames * 4).to_le_bytes());
    for i in 0..frames {
        wav.extend((if i % 2 == 0 { left } else { -left }).to_le_bytes());
        wav.extend(0_i16.to_le_bytes());
    }
    std::fs::write(file, wav).unwrap();
}

/// The comp of [`H`] with a sound layer in it, selected.
fn with_sound(dir: &std::path::Path) -> (H, PrimPath) {
    let mut h = H::new();
    let file = dir.join("tone.wav");
    wav(&file, 8192);
    let probed = crate::import::probe(std::slice::from_ref(&file), &Default::default());
    h.run("item.import", json!({"files": probed.files}));
    let asset = h
        .stage
        .children(&path(&json!(query::ASSETS_FOLDER)))
        .into_iter()
        .find(|p| query::display_name_of(&h.stage, p) == "tone.wav")
        .unwrap();
    let comp = h.comp.clone();
    let layer = path(
        &h.run(
            "layer.create",
            json!({"comp": comp, "kind": "footage", "source": asset}),
        )["path"],
    );
    h.session().lock().selected_layers = vec![layer.clone()];
    (h, layer)
}

fn outline(nodes: &[Node], depth: usize, out: &mut Vec<String>) {
    for node in nodes {
        let (label, children) = match node {
            Node::Group {
                label, children, ..
            } => (label, children.as_slice()),
            Node::Prop { label, .. } => (label, &[][..]),
        };
        out.push(format!("{}{label}", "  ".repeat(depth)));
        outline(children, depth + 1, out);
    }
}

fn press_l(h: &H, tl: &mut TimelinePanel) {
    let params = json!({"what": "audio:levels", "add": false});
    h.action(tl, Invocation::with_params(ids::REVEAL, params));
}

#[test]
fn sound_alone_has_audio_and_no_transform() {
    let dir = tempfile::tempdir().unwrap();
    let (mut h, layer) = with_sound(dir.path());
    let listed = |h: &H| {
        let mut out = Vec::new();
        outline(&crate::props::layer_tree(&h.stage, &layer), 0, &mut out);
        out
    };
    assert_eq!(listed(&h), ["Audio", "  Audio Levels", "  Waveform"]);
    // What a project has on the Transform of such a layer is not listed, and
    // stays in it.
    h.run(
        "attr.set_animated",
        json!({"path": layer, "attr": "transform:position", "animated": true, "time": 0}),
    );
    assert_eq!(listed(&h), ["Audio", "  Audio Levels", "  Waveform"]);
    let position = query::attr_spec(&h.stage, &layer, "transform:position").unwrap();
    assert_eq!(position.keyframes.len(), 1);
    // A layer with a picture has it as before.
    let solid = h.layer.clone();
    let mut out = Vec::new();
    outline(&crate::props::layer_tree(&h.stage, &solid), 0, &mut out);
    assert_eq!(out[0], "Transform");
}

#[test]
fn l_twice_draws_the_waveform() {
    let dir = tempfile::tempdir().unwrap();
    let (mut h, layer) = with_sound(dir.path());
    let color = crate::timeline::waveform::tint(&h.stage, &layer);
    let mut tl = TimelinePanel::default();
    // The meshes in the waveform's color, as far as they are not clipped.
    let drawn = |h: &mut H, tl: &mut TimelinePanel| -> Option<(Rect, Rect)> {
        h.painted_meshes = Some(Vec::new());
        h.frame(tl, vec![], Modifiers::NONE);
        let found = h.painted_meshes.take().unwrap().into_iter();
        found
            .filter(|(_, mesh)| mesh.vertices.iter().any(|v| v.color == color))
            .map(|(clip, mesh)| (clip.intersect(mesh.calc_bounds()), mesh.calc_bounds()))
            .find(|(seen, _)| seen.is_positive())
    };
    press_l(&h, &mut tl);
    assert!(drawn(&mut h, &mut tl).is_none(), "L: Audio Levels");
    press_l(&h, &mut tl);
    // Another thread reads the file.
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let (seen, whole) = loop {
        if let Some(found) = drawn(&mut h, &mut tl) {
            break found;
        }
        assert!(std::time::Instant::now() < until, "LL: no waveform");
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    assert_eq!(seen, whole, "all of it is seen");
    // Two channels in four rows of 17: a quarter as loud as can be reaches half
    // of the first one's height, and the silent one is a line.
    assert!((whole.height() - (16.0 + 34.0)).abs() < 0.6, "{whole:?}");
}

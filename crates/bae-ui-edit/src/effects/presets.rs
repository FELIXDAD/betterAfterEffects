//! Presets of effects: those of the user's folder in the Effects panel, on clips with their
//! keyframes where they are to be, and what a clip has saved as one.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use bae_edit::query::TrackKind;
use bae_effects::premiere::is_sound;
use bae_model::{PrimPath, Stage};
use bae_motion::effect::{Anchor, Placed, effects_of};
use bae_ui::PanelContext;
use bae_ui::files::{OpenRequest, SharedFilePicker};
use bae_ui::icons::Icon;
use bae_ui::tr;
use bae_ui_panels::catalog::{Entry, Folder, Tree};
use bae_ui_panels::effects::What;
use bae_ui_panels::presets::{self, AE_EXTENSION, EXTENSION, Parts, PresetIndex, PresetSource};
use serde_json::{Value, json};

use crate::session::EditSession;

pub(crate) const SAVE: &str = "edit.save_preset";

/// A preset's folders below the user's, its name and its file.
pub(super) type Known = (String, String, PathBuf);

/// Those there are now.
pub(super) fn known(cx: &PanelContext<'_>) -> Vec<Known> {
    let Some(index) = cx.resources.get::<Arc<PresetIndex>>() else {
        return Vec::new();
    };
    index.refresh(false);
    let all = index.entries();
    let all = all.iter();
    all.map(|p| (p.folder.clone(), p.name.clone(), p.path.clone()))
        .collect()
}

/// `all`, which are in the order of their folders, in the tree.
pub(super) fn fill(tree: &mut Tree, root: &str, title: &str, all: &[Known]) {
    // What is right here, then folder by folder.
    let (inside, own): (Vec<&Known>, Vec<&Known>) = all.iter().partition(|p| !p.0.is_empty());
    let mut at = 0;
    while let Some(first) = inside.get(at) {
        let name = first.0.split('/').next().unwrap_or_default();
        let below = inside[at..].iter().map_while(|p| {
            let rest = p.0.strip_prefix(name)?;
            let rest = match rest {
                "" => rest,
                _ => rest.strip_prefix('/')?,
            };
            Some((rest.to_owned(), p.1.clone(), p.2.clone()))
        });
        let below: Vec<Known> = below.collect();
        at += below.len().max(1);
        let id = format!("{root}/{name}");
        let folder = Folder {
            id: id.clone(),
            title: name.to_owned(),
            ..Folder::default()
        };
        tree.folder(folder, |tree| fill(tree, &id, name, &below));
    }
    for (_, name, path) in own {
        let what = What::Preset(PresetSource::File(path.clone()));
        let find = format!("{name}\n{title}").to_lowercase();
        tree.entry(Entry {
            icon: Some(Icon::Fx),
            ..Entry::new(what, name.clone(), find)
        });
    }
}

/// Puts a preset on `clips`: what it has for pictures on those, for sounds on the others.
pub(crate) fn put(
    session: &EditSession,
    parts: &Parts,
    clips: &[PrimPath],
    cx: &mut PanelContext<'_>,
) {
    let Some(t) = session.timeline() else { return };
    if clips.is_empty() {
        return cx.notice("No clip is selected.");
    }
    let frame = t.sequence.frame_rate.frame_duration();
    let group = bae_model::UndoGroup::new();
    let mut some = false;
    for (track, clip) in clips.iter().filter_map(|c| t.clip(c)) {
        let sound = match t.tracks[track].info.kind {
            TrackKind::Audio => true,
            TrackKind::Video => false,
            _ => continue,
        };
        let now = clip.place.clip_time(session.playhead());
        let (mut effects, mut properties) = parts.on_clip(clip.place.source_range(frame), now);
        effects.retain(|e| is_sound(&e.match_name) == sound);
        properties.retain(|p| p.attr.starts_with("audio:") == sound);
        if effects.is_empty() && properties.is_empty() {
            continue;
        }
        some = true;
        let params = json!({
            "layers": [clip.path], "effects": effects, "properties": properties,
            (bae_model::UNDO_GROUP): group,
        });
        cx.invoke_with("effect.apply_preset", params);
    }
    let left_out = parts.notes.first().cloned();
    if let Some(note) = left_out {
        cx.notice(note);
    } else if !some {
        cx.notice("There is nothing in this preset for the selected clips.");
    }
}

/// The effects of one clip that are selected, in their order.
fn chosen(session: &EditSession, stage: &Stage) -> Option<(PrimPath, Vec<PrimPath>)> {
    let all = crate::took::only_effects(stage, &session.effects);
    let clip = bae_motion::effect::layer_of_effect(all.first()?)?;
    let mut own = effects_of(stage, &clip);
    own.retain(|e| all.contains(e));
    Some((clip, own))
}

/// What the preset would be called.
pub(crate) fn name_now(session: &EditSession, stage: &Stage) -> Option<String> {
    let (_, effects) = chosen(session, stage)?;
    Some(bae_ui_panels::effects::shown_name(stage, effects.first()?))
}

/// A file of that name, or with a number behind it, that is not there yet.
fn free(folder: &Path, name: &str) -> PathBuf {
    let bad = |c: char| c.is_control() || "/\\:*?\"<>|".contains(c);
    let name: String = name.trim().replace(bad, " ");
    let name = match name.trim().trim_matches('.') {
        "" => "Preset",
        name => name,
    };
    let file = |n: usize| match n {
        1 => folder.join(format!("{name}.{EXTENSION}")),
        n => folder.join(format!("{name} {n}.{EXTENSION}")),
    };
    let free = (1..1000).map(file).find(|f| !f.exists());
    free.unwrap_or_else(|| file(1000))
}

/// Saves what is selected in Effect Controls: `{"name": …, "anchor": "scale" | "in" | "out"}`.
pub(crate) fn save(session: &EditSession, params: &Value, cx: &mut PanelContext<'_>) {
    let own = chosen(session, cx.stage);
    let place = own.as_ref().and_then(|(clip, _)| {
        let t = session.timeline()?;
        let frame = t.sequence.frame_rate.frame_duration();
        let place = t.clip(clip)?.1.place;
        Some((
            place.source_range(frame),
            place.clip_time(session.playhead()),
        ))
    });
    let (Some((_, effects)), Some((span, now))) = (own, place) else {
        return cx.notice("No effect is selected.");
    };
    let Some(folder) = presets::folder(cx.resources) else {
        return;
    };
    let anchor: Anchor = serde_json::from_value(params["anchor"].clone()).unwrap_or_default();
    let mut preset = presets::of_effects(cx.stage, &effects, now, Some(anchor.zero(span)));
    preset.placed = Some(Placed {
        anchor,
        length: span.1 - span.0,
    });
    let file = free(&folder, params["name"].as_str().unwrap_or_default());
    match presets::save(cx.resources, &file, &preset) {
        Ok(()) => cx.notice(tr("It is in the Effects panel, under Presets.")),
        Err(why) => cx.notice(format!("{}: {why}", file.display())),
    }
}

/// Copies preset files into the user's folder.
pub(crate) fn import(cx: &mut PanelContext<'_>) {
    let Some(folder) = presets::folder(cx.resources) else {
        return;
    };
    let endings = [EXTENSION, AE_EXTENSION].map(str::to_owned).to_vec();
    let request = OpenRequest {
        title: tr("Import Presets...").to_owned(),
        filters: vec![(tr("Presets").to_owned(), endings)],
        multiple: true,
        ..OpenRequest::default()
    };
    let chosen = SharedFilePicker::open(cx.resources, &request);
    if chosen.is_empty() {
        return;
    }
    let mut wrong = Vec::new();
    for file in &chosen {
        let copied = std::fs::create_dir_all(&folder).and_then(|()| {
            let name = file.file_name().unwrap_or_default();
            let to = folder.join(name);
            if presets::read(file).is_none() {
                return Err(std::io::Error::other(tr(
                    "The file is not an animation preset.",
                )));
            }
            // (One that is there already stays as it is.)
            if to.exists() {
                return Err(std::io::ErrorKind::AlreadyExists.into());
            }
            std::fs::copy(file, to)
        });
        if let Err(why) = copied {
            wrong.push(format!("{}: {why}", file.display()));
        }
    }
    if let Some(index) = cx.resources.get::<Arc<PresetIndex>>() {
        index.refresh(true);
    }
    if !wrong.is_empty() {
        cx.notice(wrong.join("\n"));
    }
}

#[cfg(test)]
mod tests {
    use bae_model::Time;

    use super::*;

    #[test]
    fn folders_hold_what_is_in_them() {
        let one = |folder: &str, name: &str| {
            let file = format!("/p/{folder}/{name}.{EXTENSION}");
            (folder.to_owned(), name.to_owned(), PathBuf::from(file))
        };
        let all = [
            one("", "Top"),
            one("Titles", "Soft"),
            one("Titles/In", "Slow"),
            one("Titles/In", "Quick"),
            one("Titles 2", "Other"),
        ];
        let mut tree = Tree::default();
        fill(&mut tree, "presets", "Presets", &all);
        let mut other = Tree::default();
        let folder = |id: &str, title: &str| Folder {
            id: id.to_owned(),
            title: title.to_owned(),
            ..Folder::default()
        };
        let entry = |tree: &mut Tree, of: &Known, below: &str| {
            let what = What::Preset(PresetSource::File(of.2.clone()));
            tree.entry(Entry {
                icon: Some(Icon::Fx),
                ..Entry::new(
                    what,
                    of.1.clone(),
                    format!("{}\n{below}", of.1).to_lowercase(),
                )
            });
        };
        other.folder(folder("presets/Titles", "Titles"), |t| {
            t.folder(folder("presets/Titles/In", "In"), |t| {
                entry(t, &all[2], "In");
                entry(t, &all[3], "In");
            });
            entry(t, &all[1], "Titles");
        });
        other.folder(folder("presets/Titles 2", "Titles 2"), |t| {
            entry(t, &all[4], "Titles 2");
        });
        entry(&mut other, &all[0], "Presets");
        assert_eq!(format!("{tree:?}"), format!("{other:?}"));
    }

    /// Where a keyframe comes to lie on a clip that is twice as long.
    #[test]
    fn keyframes_keep_to_an_end() {
        let s = |n: i64| Time::from_seconds(n as f64);
        let (from, to) = ((s(10), s(14)), (s(100), s(108)));
        for (anchor, at) in [(Anchor::In, 101), (Anchor::Out, 105), (Anchor::Scale, 102)] {
            let length = from.1 - from.0;
            let placed = Placed { anchor, length };
            let saved = s(11) - anchor.zero(from);
            assert_eq!(placed.at(saved, to), s(at), "{anchor:?}");
        }
    }
}

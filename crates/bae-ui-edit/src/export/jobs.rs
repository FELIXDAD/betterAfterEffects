//! What is made on another thread besides a whole film: one picture, small copies of films to
//! work with (proxies), where a film goes from one shot to the next, and where what is inside a
//! mask goes.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use bae_edit::query::{self, TrackKind};
use bae_import::ImportDefaults;
use bae_media::MediaLibrary;
use bae_media::follow::{self, Moves, Similar};
use bae_model::{
    AssetFile, BezierPath, FrameRate, PrimPath, PrimType, Stage, Time, TimeRange, UNDO_GROUP, Value,
};
use bae_render::AssetFiles;
use bae_render::export::ExportFormat;
use bae_ui::action::ids::NOTICE;
use bae_ui::files::{OpenRequest, SaveRequest, SharedFilePicker};
use bae_ui::{Actions, Invocation, PanelContext, tr};
use serde_json::{Value as Json, json};

use super::{
    Captions, End, Exports, Extras, Film, Fit, Of, Wish, Words, file_name, free_of, is_there,
    usual_folder,
};
use crate::monitor::masks;
use crate::session::{Deck, SharedEdit};

pub(crate) const FRAME: &str = "edit.export_frame";
pub(crate) const PROXIES: &str = "edit.proxies";
pub(crate) const SHOTS: &str = "edit.scene_edit";
pub(crate) const RENDER: &str = "edit.render_replace";
pub(crate) const EXTRACT: &str = "edit.extract_audio";
pub(crate) const TRACK: &str = "edit.track_mask";
pub(crate) const PROXY_WINDOW: &str = "pr.create_proxies";
pub(crate) const RENDER_WINDOW: &str = "pr.render_replace";
pub(crate) const SHOTS_WINDOW: &str = "pr.scene_edit";

/// Does one of these if `id` is. (Nothing is held while a window of the system waits.)
pub(crate) fn run(shared: &SharedEdit, cx: &mut PanelContext<'_>, id: &str, params: &Json) {
    let Some(exports) = cx.resources.get::<Exports>().cloned() else {
        return;
    };
    match id {
        FRAME => frame(&exports, shared, cx),
        SHOTS => shots(&exports, shared, cx, params),
        RENDER => render(&exports, shared, cx, params),
        EXTRACT => extract(&exports, shared, cx),
        TRACK => track(&exports, shared, cx, params),
        _ => match params["what"].as_str().unwrap_or("create") {
            "create" => proxies(&exports, shared, cx, params),
            "attach" => attach(shared, cx),
            "detach" => {
                let items = films(shared, cx);
                cx.invoke_with("item.set_proxy", json!({ "items": items }));
            }
            _ => toggle(shared, cx),
        },
    }
}

/// The picture at the playhead as a file, with its captions.
fn frame(exports: &Exports, shared: &SharedEdit, cx: &mut PanelContext<'_>) {
    let of = {
        let mut session = shared.lock();
        session.sync(cx.stage);
        let now = session.playhead();
        let sequence = session.deck == Deck::Program;
        session.timeline().map(|t| {
            let s = &t.sequence;
            let long = s.frame_rate.frame_duration();
            Of {
                path: s.path.clone(),
                name: s.name.clone(),
                size: s.size,
                rate: s.frame_rate,
                range: TimeRange::new(now, now + long),
                says: sequence,
            }
        })
    };
    let Some(of) = of else {
        return cx.notice("There is no picture to export.");
    };
    let format = |name: &str, ext: &str| (name.to_owned(), vec![ext.to_owned()]);
    let request = SaveRequest {
        title: tr("Export Frame").to_owned(),
        filters: vec![
            format("PNG", "png"),
            format("JPEG", "jpg"),
            format("TIFF", "tif"),
        ],
        directory: Some(usual_folder(cx.resources)),
        file_name: format!("{}.png", file_name(&of.name)),
    };
    let Some(mut file) = SharedFilePicker::save(cx.resources, &request) else {
        return;
    };
    let ext = file.extension().map(|e| e.to_string_lossy().to_lowercase());
    let format = match ext.as_deref() {
        Some("jpg" | "jpeg") => ExportFormat::Jpeg,
        Some("tif" | "tiff") => ExportFormat::Tiff,
        Some("png") => ExportFormat::Png,
        _ => {
            let name = file.file_name().unwrap_or_default().to_string_lossy();
            file = file.with_file_name(format!("{name}.png"));
            ExportFormat::Png
        }
    };
    let wish = Wish {
        format,
        size: of.size,
        rate: of.rate,
        bit_rate: None,
        sound: None,
        captions: Captions::Burn,
        fit: Fit::default(),
        extras: Extras::default(),
    };
    exports.start(cx, of, wish, file);
}

/// The films that are selected: of the project, or what clips show.
fn films(shared: &SharedEdit, cx: &PanelContext<'_>) -> Vec<PrimPath> {
    let in_project = cx.panel.kind() == "edit_project";
    let session = shared.lock();
    let own = crate::media::meant(&session, cx.stage, in_project).into_iter();
    own.filter(|i| {
        let of = query::source(cx.stage, i);
        of.is_some_and(|s| s.picture && s.duration.is_some())
    })
    .collect()
}

/// `folder/Proxy/name_Proxy.ext`, as Premiere puts them.
fn proxy_file(original: &Path, folder: Option<&Path>, ext: &str) -> PathBuf {
    let beside = original.parent().unwrap_or(Path::new("."));
    let folder = folder.map_or_else(|| beside.join("Proxy"), Path::to_owned);
    let stem = original.file_stem().unwrap_or_default().to_string_lossy();
    folder.join(format!("{stem}_Proxy.{ext}"))
}

/// A file as `item.import` and `item.set_proxy` take it.
pub(super) fn read(
    file: &Path,
    defaults: &ImportDefaults,
    library: &Arc<MediaLibrary>,
) -> Option<Json> {
    let files = [file.to_owned()];
    let read = bae_ui_panels::import::read(&files, None, defaults, library);
    let mut read = read.into_iter().filter(|i| i.id == "item.import");
    let mut inv = read.next()?;
    Some(inv.params["files"].get_mut(0)?.take())
}

/// A small copy of each selected film, one after the other, which is shown in its place.
fn proxies(exports: &Exports, shared: &SharedEdit, cx: &mut PanelContext<'_>, params: &Json) {
    let items = films(shared, cx);
    if items.is_empty() {
        return cx.notice("No film is selected.");
    }
    let folder = match params["where"] == "browse" {
        true => {
            let request = OpenRequest {
                title: tr("Choose Location...").to_owned(),
                folders: true,
                ..OpenRequest::default()
            };
            let chosen = SharedFilePicker::open(cx.resources, &request);
            match chosen.into_iter().next() {
                Some(folder) => Some(folder),
                None => return,
            }
        }
        false => None,
    };
    let wanted = match params["format"] == "h264" {
        true => ExportFormat::H264,
        false => ExportFormat::ProRes422,
    };
    // (What this computer cannot write is written in the other way.)
    let format = match is_there(wanted) {
        true => wanted,
        false => ExportFormat::H264,
    };
    let half = params["preset"] != "prores_proxy";
    let (Some(actions), habits) = (cx.resources.get::<Actions>().cloned(), shared.lock().habits)
    else {
        return;
    };
    let mut films = Vec::new();
    for item in items {
        let Some(own) = bae_edit::Timeline::read(cx.stage, &item).map(|t| t.sequence) else {
            continue;
        };
        let long = query::source(cx.stage, &item).and_then(|s| s.duration);
        // (Both sides even: these films keep a colour for every four pixels.)
        let part = if half { 2 } else { 1 };
        let size = own.size.map(|n| (n / part).max(2).next_multiple_of(2));
        let of = Of {
            path: item.clone(),
            name: own.name.clone(),
            size: own.size,
            rate: own.frame_rate,
            range: TimeRange::new(Time::ZERO, long.unwrap_or_default()),
            says: false,
        };
        let pixels = f64::from(size[0]) * f64::from(size[1]) * own.frame_rate.as_f64();
        let sound = query::source(cx.stage, &item).is_some_and(|s| s.sound);
        let wish = Wish {
            format,
            size,
            rate: own.frame_rate,
            bit_rate: (format == ExportFormat::H264).then_some((pixels * 0.2) as u64),
            sound: sound.then_some((48_000, 16, 2)),
            captions: Captions::None,
            fit: Fit::default(),
            extras: Extras::default(),
        };
        films.push((item, of, wish));
    }
    let maker = exports.maker(cx);
    let Some(gpu) = maker.gpu else {
        return cx.notice("There is no graphics card to export with.");
    };
    let defaults = crate::project::defaults(cx, habits);
    let library = bae_ui_panels::media_library::for_reading(cx.resources);
    let frames = films.iter().map(|(_, of, wish)| wish.times(of).len()).sum();
    let work = move |stop: &Arc<AtomicBool>, done: &AtomicUsize| {
        let mut stage = match (maker.read)() {
            Ok(stage) => stage,
            Err(why) => return End::Failed(why.to_string()),
        };
        let assets = AssetFiles::open(maker.project.as_deref());
        let mut notes = Vec::new();
        for (item, of, wish) in films {
            let own = stage.prim(&item).and_then(|v| AssetFile::from_prim(&v));
            let there = own.and_then(|f| assets.resolve_file(&f).ok().flatten());
            let Some(original) = there else {
                let said = tr("“{file}” could not be read: there are color bars in its place.");
                notes.push(said.replace("{file}", &of.name));
                continue;
            };
            let file = proxy_file(&original, folder.as_deref(), wish.format.extension());
            let made = file.parent().map(std::fs::create_dir_all);
            if let Some(Err(why)) = made {
                return End::Failed(format!("{}: {why}", file.display()));
            }
            let film = Film {
                gpu: gpu.clone(),
                kit: maker.kit.clone(),
                project: maker.project.clone(),
                of,
                wish,
                file: file.clone(),
            };
            match film.run(&mut stage, stop, done) {
                End::Made(missing) => notes.extend(missing),
                other => return other,
            }
            if let Some(read) = read(&file, &defaults, &library) {
                let params = json!({"items": [item], "file": read});
                actions.send(Invocation::with_params("item.set_proxy", params));
            }
        }
        End::Made(notes)
    };
    let words = Words {
        going: "Creating proxies",
        over: "The proxies are made",
    };
    exports.work(cx, words, PathBuf::new(), frames, work);
}

/// A file that is there already as the proxy of the selected film.
fn attach(shared: &SharedEdit, cx: &mut PanelContext<'_>) {
    let items = films(shared, cx);
    let Some(first) = items.first() else {
        return cx.notice("No film is selected.");
    };
    let request = OpenRequest {
        title: format!(
            "{} ({})",
            tr("Attach Proxies"),
            crate::name_of(cx.stage, first)
        ),
        ..OpenRequest::default()
    };
    let chosen = SharedFilePicker::open(cx.resources, &request);
    let (Some(file), habits) = (chosen.into_iter().next(), shared.lock().habits) else {
        return;
    };
    let defaults = crate::project::defaults(cx, habits);
    let library = bae_ui_panels::media_library::for_reading(cx.resources);
    match read(&file, &defaults, &library) {
        Some(read) => cx.invoke_with("item.set_proxy", json!({"items": [first], "file": read})),
        None => cx.notice("This file cannot be read."),
    }
}

/// Every proxy of the project is used, or none.
fn toggle(_: &SharedEdit, cx: &mut PanelContext<'_>) {
    let all = with_proxies(cx.stage);
    if all.is_empty() {
        return cx.notice("There are no proxies in the project.");
    }
    let on = !are_used(cx.stage);
    let params = json!({ "items": all, "enabled": on });
    cx.invoke_with("item.set_proxy_enabled", params);
    cx.notice(if on {
        "Proxies are shown now."
    } else {
        "The full resolution is shown now."
    });
}

fn with_proxies(stage: &Stage) -> Vec<PrimPath> {
    let all = stage.prims_of(&PrimType::ASSET);
    let all = all.iter();
    all.filter(|i| bae_model::asset::proxy_of(stage, i).is_some())
        .cloned()
        .collect()
}

/// Whether any proxy is shown in the place of its film.
fn are_used(stage: &Stage) -> bool {
    let all = stage.prims_of(&PrimType::ASSET);
    let all = all.iter();
    { all }.any(|i| bae_model::asset::proxy_in_use(stage, i).is_some())
}

/// The sound of each selected film as a file of its own, which comes into the project.
fn extract(exports: &Exports, shared: &SharedEdit, cx: &mut PanelContext<'_>) {
    let in_project = cx.panel.kind() == "edit_project";
    let items = crate::media::meant(&shared.lock(), cx.stage, in_project);
    let folder = usual_folder(cx.resources);
    for item in items {
        let source = query::source(cx.stage, &item).filter(|s| s.sound);
        let long = source.and_then(|s| s.duration);
        let own = bae_edit::Timeline::read(cx.stage, &item).map(|t| t.sequence);
        let Some((own, long)) = own.zip(long) else {
            continue;
        };
        let wish = Wish {
            format: ExportFormat::Wav,
            size: own.size,
            rate: own.frame_rate,
            bit_rate: None,
            sound: Some((48_000, 16, 2)),
            captions: Captions::None,
            fit: Fit::default(),
            extras: Extras::default(),
        };
        let name = Path::new(&own.name).file_stem().unwrap_or_default();
        let name = format!("{} Extracted", file_name(&name.to_string_lossy()));
        let file = free_of(&folder, &name, "wav", |file| exports.queue.has(file));
        let called = file.file_name().unwrap_or_default().to_string_lossy();
        let called = called.into_owned();
        let of = Of {
            path: item,
            name: own.name,
            size: own.size,
            rate: own.frame_rate,
            range: TimeRange::new(Time::ZERO, long),
            says: false,
        };
        let film = exports.film(cx, (of, wish, true), file.clone());
        let Some((frames, work)) = film else { return };
        exports.queue.put(called, file, frames, work);
    }
    match exports.queue.start() {
        Ok(true) => {}
        Ok(false) => cx.notice("No film with a sound is selected."),
        Err(why) => cx.notice(why.to_string()),
    }
}

/// A clip that is rendered, and the time of what it shows with which its film begins.
struct Rendered {
    clip: PrimPath,
    from: Time,
    film: (Of, Wish, PathBuf),
}

/// What films in the place of clips are written as: with what is transparent, or without.
fn lasting(clear: bool, size: [u32; 2], rate: FrameRate) -> (ExportFormat, Option<u64>) {
    let pro = cfg!(target_os = "macos");
    match clear {
        true if pro => (ExportFormat::ProRes4444, None),
        false if pro => (ExportFormat::ProRes422, None),
        false if is_there(ExportFormat::H264) => {
            let pixels = f64::from(size[0]) * f64::from(size[1]) * rate.as_f64();
            (ExportFormat::H264, Some((pixels * 0.4) as u64))
        }
        // (Without a loss, on every computer.)
        _ => (ExportFormat::QuickTimeAnimation, None),
    }
}

/// Makes a film of what each of the selected clips shows, which it shows from then on. Effects
/// and where the picture is stay with the clip.
fn render(exports: &Exports, shared: &SharedEdit, cx: &mut PanelContext<'_>, params: &Json) {
    let folder = match params["where"] == "browse" {
        true => {
            let request = OpenRequest {
                title: tr("Choose Location...").to_owned(),
                folders: true,
                ..OpenRequest::default()
            };
            let chosen = SharedFilePicker::open(cx.resources, &request);
            let Some(folder) = chosen.into_iter().next() else {
                return;
            };
            folder
        }
        false => usual_folder(cx.resources),
    };
    let handles = match params["handles"] == json!(true) {
        true => params["handle_frames"].as_f64().unwrap_or(0.0).max(0.0) as i64,
        false => 0,
    };
    let session = shared.lock();
    let (t, chosen, habits) = (
        session.timeline().cloned(),
        session.chosen(),
        session.habits,
    );
    drop(session);
    let Some(t) = t else { return };
    let mut all: Vec<Rendered> = Vec::new();
    for path in chosen {
        let Some((track, clip)) = t.clip(&path) else {
            continue;
        };
        let still = clip.remapped || clip.hold.is_some();
        let picture = t.tracks[track].info.kind == TrackKind::Video;
        let Some(source) = clip.source.as_ref().filter(|_| picture && !still) else {
            continue;
        };
        let Some(own) = bae_edit::Timeline::read(cx.stage, source).map(|t| t.sequence) else {
            continue;
        };
        let known = query::source(cx.stage, source);
        // (A picture that stands still has nothing to be rendered.)
        let Some(long) = known.as_ref().and_then(|s| s.duration) else {
            continue;
        };
        let rate = own.frame_rate;
        let frame = rate.frame_duration();
        let ends = [clip.place.start(), clip.place.end()].map(|t| clip.source_at(t));
        let more = Time(frame.0 * handles);
        let first = rate.time_to_frame((ends[0].min(ends[1]) - more).max(Time::ZERO));
        let from = rate.frame_to_time(first);
        let to = (ends[0].max(ends[1]) + more).min(long);
        if to <= from {
            continue;
        }
        let of_file = cx.stage.prim(&query::whole(cx.stage, source));
        let of_file = of_file.and_then(|v| AssetFile::from_prim(&v)).is_some();
        // (H.264 and its like take even sides only.)
        let size = own.size.map(|n| n.next_multiple_of(2));
        let (format, bit_rate) = lasting(!of_file, size, rate);
        let size = if format == ExportFormat::H264 {
            size
        } else {
            own.size
        };
        let wish = Wish {
            format,
            size,
            rate,
            bit_rate,
            sound: None,
            captions: Captions::None,
            fit: Fit::default(),
            extras: Extras::default(),
        };
        let name = Path::new(&own.name).file_stem().unwrap_or_default();
        let name = format!("{}_Rendered", file_name(&name.to_string_lossy()));
        let file = free_of(&folder, &name, format.extension(), |file| {
            all.iter().any(|r| r.film.2 == file)
        });
        let of = Of {
            path: source.clone(),
            name: own.name.clone(),
            size: own.size,
            rate,
            range: TimeRange::new(from, to),
            says: false,
        };
        all.push(Rendered {
            clip: path,
            from,
            film: (of, wish, file),
        });
    }
    if all.is_empty() {
        return cx.notice("Nothing that is selected can be rendered.");
    }
    let Some(actions) = cx.resources.get::<Actions>().cloned() else {
        return;
    };
    let maker = exports.maker(cx);
    let Some(gpu) = maker.gpu else {
        return cx.notice("There is no graphics card to export with.");
    };
    let defaults = crate::project::defaults(cx, habits);
    let library = bae_ui_panels::media_library::for_reading(cx.resources);
    let frames = all.iter().map(|r| r.film.1.times(&r.film.0).len()).sum();
    let work = move |stop: &Arc<AtomicBool>, done: &AtomicUsize| {
        let mut stage = match (maker.read)() {
            Ok(stage) => stage,
            Err(why) => return End::Failed(why.to_string()),
        };
        let mut notes = Vec::new();
        let group = bae_model::UndoGroup::new();
        for Rendered { clip, from, film } in all {
            let (of, wish, file) = film;
            let film = Film {
                gpu: gpu.clone(),
                kit: maker.kit.clone(),
                project: maker.project.clone(),
                of,
                wish,
                file: file.clone(),
            };
            match film.run(&mut stage, stop, done) {
                End::Made(missing) => notes.extend(missing),
                other => return other,
            }
            if let Some(read) = read(&file, &defaults, &library) {
                let params = json!({
                    "clip": clip, "file": read, "from": from, (UNDO_GROUP): group,
                });
                actions.send(Invocation::with_params("clip.render_replace", params));
            }
        }
        End::Made(notes)
    };
    let words = Words {
        going: "Rendering",
        over: "Rendered and replaced",
    };
    exports.work(cx, words, PathBuf::new(), frames, work);
}

/// Finds where the film of each selected clip goes to another shot, and does what the window
/// says there.
fn shots(exports: &Exports, shared: &SharedEdit, cx: &mut PanelContext<'_>, params: &Json) {
    let flag = |key: &str| params[key] == json!(true);
    let clips = {
        let session = shared.lock();
        let t = session.timeline().cloned();
        let own = session.chosen().into_iter().filter_map(|c| {
            let t = t.as_ref()?;
            let (track, clip) = t.clip(&c)?;
            let is = t.tracks[track].info.kind == TrackKind::Video && !clip.remapped;
            let source = clip.source.as_ref().filter(|_| is)?;
            let view = cx.stage.prim(&query::whole(cx.stage, source))?;
            let file = AssetFile::from_prim(&view)?;
            let ends = [clip.place.start(), clip.place.end()].map(|t| clip.place.clip_time(t));
            let name = crate::name_of(cx.stage, source);
            Some((c, file, (ends[0].min(ends[1]), ends[0].max(ends[1])), name))
        });
        own.collect::<Vec<_>>()
    };
    if clips.is_empty() {
        return cx.notice("No film is selected.");
    }
    let Some(actions) = cx.resources.get::<Actions>().cloned() else {
        return;
    };
    let (cut, markers, bin) = (flag("cut"), flag("markers"), flag("bin"));
    let project = cx.resources.get::<bae_ui::files::ProjectFile>();
    let project = project.and_then(|p| p.get());
    let usual = FrameRate::FPS_25;
    let frames = clips
        .iter()
        .map(|(_, _, (a, b), _)| usual.time_to_frame(*b - *a));
    let frames = frames.sum::<i64>().max(1) as usize;
    let work = move |stop: &Arc<AtomicBool>, done: &AtomicUsize| {
        let assets = AssetFiles::open(project.as_deref());
        let mut count = 0;
        let group = bae_model::UndoGroup::new();
        for (clip, file, ends, name) in clips {
            let before = done.load(Ordering::Relaxed);
            let long = usual.time_to_frame(ends.1 - ends.0) as usize;
            let part = |part: f64| {
                done.store(before + (part * long as f64) as usize, Ordering::Relaxed);
                !stop.load(Ordering::Acquire)
            };
            let path = assets.resolve_file(&file).ok().flatten();
            let path = path.unwrap_or_else(|| PathBuf::from(&file.original));
            let times = match found(&path, ends, part) {
                Ok(Some(times)) => times,
                Ok(None) => return End::Stopped,
                Err(why) => return End::Failed(format!("{name}: {why}")),
            };
            count += times.len();
            if times.is_empty() {
                continue;
            }
            let bin = bin.then(|| format!("{name} {}", tr("Shots")));
            let params = json!({
                "clip": clip, "times": times, "cut": cut, "markers": markers, "bin": bin,
                (UNDO_GROUP): group,
            });
            actions.send(Invocation::with_params("clip.apply_scene_edits", params));
        }
        let said = tr("{} cuts were found.").replace("{}", &count.to_string());
        actions.send(Invocation::with_params(NOTICE, json!({ "text": said })));
        // (The window has nothing more to say.)
        End::Stopped
    };
    let words = Words {
        going: "Looking for cuts",
        over: "Looking for cuts",
    };
    exports.work(cx, words, PathBuf::new(), frames, work);
}

/// Where a new shot begins between two times of a film. `goes_on`: how much of it was looked at;
/// it says whether that is to go on.
fn found(
    file: &Path,
    (from, to): (Time, Time),
    goes_on: impl Fn(f64) -> bool,
) -> Result<Option<Vec<Time>>, String> {
    let options = bae_media::OpenOptions::default();
    let source = bae_import::formats().open(file, &options);
    let mut source = source.map_err(|e| e.to_string())?;
    let video = source.info().video.clone();
    let rate = video.as_ref().and_then(|v| v.frame_rate);
    let rate = rate.ok_or_else(|| tr("No film is selected.").to_owned())?;
    let count = video
        .and_then(|v| v.frame_count)
        .map_or(i64::MAX, |n| n as i64);
    let first = source.frame_at(from).max(0);
    let last = source.frame_at(to - Time(1)).min(count - 1).max(first);
    let long = (last - first + 1) as f64;
    let goes_on = |n: usize| goes_on(n as f64 / long);
    let cuts = bae_media::shots::cuts(&mut *source, (first, last), goes_on);
    let cuts = cuts.map_err(|e| e.to_string())?;
    Ok(cuts.map(|all| all.into_iter().map(|i| rate.frame_to_time(i)).collect()))
}

/// How masks may move, as the menu of Effect Controls calls it.
pub(crate) const MOVES: [(&str, Moves); 3] = [
    ("position", Moves::Position),
    ("rotation", Moves::PositionRotation),
    ("scale", Moves::PositionScaleRotation),
];

/// A mask that stays on what is inside it, from the playhead to the end of its clip or to where
/// it begins (`back`), or for one frame (`one`): a keyframe of its path for each.
fn track(exports: &Exports, shared: &SharedEdit, cx: &mut PanelContext<'_>, params: &Json) {
    let mut session = shared.lock();
    if let Some(method) = params["method"].as_str() {
        let own = MOVES.iter().find(|(name, _)| *name == method);
        session.mask_moves = own.map_or_else(Moves::default, |(_, moves)| *moves);
        return;
    }
    // (That is what the end of it asks for.)
    if let Some(to) = params["went"].as_i64() {
        return session.go_to(Time(to));
    }
    session.sync(cx.stage);
    let (back, one) = (params["back"] == json!(true), params["one"] == json!(true));
    let own = params["mask"].as_str().and_then(|p| PrimPath::new(p).ok());
    let Some(mask) = own.or_else(|| masks::chosen(cx.stage, &session)) else {
        return cx.notice("No mask is selected.");
    };
    let (now, moves) = (session.playhead(), session.mask_moves);
    let t = session.timeline().cloned();
    drop(session);
    let found = t.and_then(|t| {
        let mut clips = t.clips().map(|(_, c)| c);
        let clip = clips.find(|c| c.path.is_ancestor_of(&mask))?.clone();
        let source = clip.source.as_ref().filter(|_| clip.hold.is_none())?;
        let view = cx.stage.prim(&query::whole(cx.stage, source))?;
        let file = AssetFile::from_prim(&view)?;
        let size = query::size(cx.stage, source)?.0;
        Some((t.sequence.frame_rate, clip, file, size))
    });
    let Some((rate, clip, file, size)) = found else {
        return cx.notice("Only a mask on a film can be tracked.");
    };
    let place = clip.place;
    if now < place.start() || now >= place.end() {
        return cx.notice("The playhead is not on the clip.");
    }
    let here = rate.time_to_frame(now);
    let mut frames: Vec<i64> = match back {
        true => (rate.time_to_frame(place.start())..=here).rev().collect(),
        false => (here..=rate.time_to_frame(place.end() - Time(1))).collect(),
    };
    frames.truncate(if one { 2 } else { usize::MAX });
    let times = frames.iter().map(|i| rate.frame_to_time(*i));
    let times: Vec<Time> = times.filter(|t| *t >= place.start()).collect();
    let path = bae_anim::Evaluator::new()
        .evaluate_attribute(cx.stage, &mask, "path", place.clip_time(now))
        .ok();
    let Some(Value::Bezier(path)) = path.filter(|_| times.len() > 1) else {
        return;
    };
    let Some(actions) = cx.resources.get::<Actions>().cloned() else {
        return;
    };
    let project = cx.resources.get::<bae_ui::files::ProjectFile>();
    let project = project.and_then(|p| p.get());
    let (path, count) = ((*path).clone(), times.len());
    let work = move |stop: &Arc<AtomicBool>, done: &AtomicUsize| {
        let assets = AssetFiles::open(project.as_deref());
        let file = {
            let there = assets.resolve_file(&file).ok().flatten();
            there.unwrap_or_else(|| PathBuf::from(&file.original))
        };
        let goes_on = |n: usize| {
            done.store(n, Ordering::Relaxed);
            !stop.load(Ordering::Acquire)
        };
        let shown: Vec<(Time, Time)> = times.iter().map(|t| (*t, clip.source_at(*t))).collect();
        let moved = match followed(&file, &shown, (&path, size), moves, goes_on) {
            Ok(moved) => moved,
            Err(why) => return End::Failed(why),
        };
        let last = moved.last().map_or(times[0], |(t, _)| *t);
        let edits = moved.iter().map(|(t, by)| {
            let path = Value::Bezier(carried(&path, by).into());
            json!({"path": mask, "attr": "path", "time": place.clip_time(*t), "value": path})
        });
        let edits: Vec<Json> = edits.collect();
        if edits.len() > 1 {
            let params = json!({"auto_key": true, "edits": edits});
            actions.send(Invocation::with_params("attr.set_many", params));
            actions.send(Invocation::with_params(TRACK, json!({ "went": last })));
        }
        if last != times[count - 1] && !stop.load(Ordering::Acquire) {
            let said = json!({"text": tr("The mask could not be tracked any further.")});
            actions.send(Invocation::with_params(NOTICE, said));
        }
        // (The window has nothing more to say.)
        End::Stopped
    };
    let words = Words {
        going: "Tracking the mask",
        over: "Tracking the mask",
    };
    exports.work(cx, words, PathBuf::new(), count, work);
}

/// How a mask of a film goes along with what is inside it, for each of these times of the
/// sequence (with the film's own); in the mask's own coordinates, those of a picture of `size`.
fn followed(
    file: &Path,
    shown: &[(Time, Time)],
    (path, size): (&BezierPath, [u32; 2]),
    moves: Moves,
    goes_on: impl FnMut(usize) -> bool,
) -> Result<Vec<(Time, Similar)>, String> {
    let options = bae_media::OpenOptions::default();
    let source = bae_import::formats().open(file, &options);
    let mut source = source.map_err(|e| e.to_string())?;
    let video = source.info().video.as_ref();
    let video = video.ok_or_else(|| tr("Only a mask on a film can be tracked.").to_owned())?;
    let last = video.frame_count.map_or(i64::MAX, |n| n as i64) - 1;
    // (Its pixels may be more or fewer than the project knows of.)
    let large = f64::from(video.width) / f64::from(size[0].max(1));
    // Where a film is slow one of its pictures is there for more than one of the sequence.
    let mut each: Vec<(i64, Vec<Time>)> = Vec::new();
    for (t, own) in shown {
        let i = source.frame_at(*own).clamp(0, last.max(0));
        match each.last_mut() {
            Some((same, all)) if *same == i => all.push(*t),
            _ => each.push((i, vec![*t])),
        }
    }
    let outline: Vec<_> = outline(path).iter().map(|p| p.map(|n| n * large)).collect();
    let frames = each.iter().map(|(i, _)| *i);
    let moved = follow::follow(&mut *source, frames, &outline, moves, goes_on);
    let moved = moved.map_err(|e| e.to_string())?;
    let moved = moved.into_iter().map(|m| Similar {
        by: m.by.map(|n| n / large),
        ..m
    });
    let all = each.iter().zip(std::iter::once(Similar::NONE).chain(moved));
    Ok(all
        .flat_map(|((_, times), m)| times.iter().map(move |t| (*t, m)))
        .collect())
}

/// Points along a path, close enough to tell what is inside.
fn outline(path: &BezierPath) -> Vec<[f64; 2]> {
    let n = path.vertices.len();
    let mut all = Vec::with_capacity(n * 8);
    for i in 0..n {
        let (a, d) = (path.vertices[i], path.vertices[(i + 1) % n]);
        let (out, to) = (path.out_tangents[i], path.in_tangents[(i + 1) % n]);
        for step in 0..8 {
            let s = f64::from(step) / 8.0;
            let r = 1.0 - s;
            all.push([0, 1].map(|k| {
                let (b, c) = (a[k] + out[k], d[k] + to[k]);
                r * r * r * a[k] + 3.0 * r * r * s * b + 3.0 * r * s * s * c + s * s * s * d[k]
            }));
        }
    }
    all
}

/// The path when what is inside it moved so.
fn carried(path: &BezierPath, by: &Similar) -> BezierPath {
    let turned = |all: &[[f64; 2]]| all.iter().map(|p| by.turn(*p)).collect();
    BezierPath {
        vertices: path.vertices.iter().map(|p| by.point(*p)).collect(),
        in_tangents: turned(&path.in_tangents),
        out_tangents: turned(&path.out_tangents),
        ..path.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mask_goes_along() {
        let path = masks::usual(true, [1200.0, 600.0]);
        let round = outline(&path);
        // (Round: every point is as far from the middle.)
        let far = |p: &[f64; 2]| (p[0] - 600.0).hypot(p[1] - 300.0);
        assert_eq!(round.len(), 32);
        assert!(round.iter().all(|p| (far(p) - 100.0).abs() < 0.1));
        // A quarter turn about the corner, twice as large, and moved.
        let by = Similar {
            a: 0.0,
            b: 2.0,
            by: [5.0, 0.0],
        };
        let new = carried(&path, &by);
        for (old, new) in path.vertices.iter().zip(&new.vertices) {
            assert_eq!(*new, [5.0 - 2.0 * old[1], 2.0 * old[0]]);
        }
        for (old, new) in path.out_tangents.iter().zip(&new.out_tangents) {
            assert_eq!(*new, [-2.0 * old[1], 2.0 * old[0]]);
        }
        assert!(new.closed);
    }

    #[test]
    fn where_proxies_go() {
        let film = Path::new("/films/take 1.mov");
        let beside = proxy_file(film, None, "mp4");
        assert_eq!(beside, Path::new("/films/Proxy/take 1_Proxy.mp4"));
        let there = proxy_file(film, Some(Path::new("/small")), "mov");
        assert_eq!(there, Path::new("/small/take 1_Proxy.mov"));
    }
}

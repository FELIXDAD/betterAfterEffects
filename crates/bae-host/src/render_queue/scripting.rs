//! The render queue as After Effects' scripts see it (`RenderQueueItem`,
//! `OutputModule`): what they read, and what they set, by the numbers and
//! names of AE's `getSettings`/`setSettings` (all measured in AE 26.2.1; the
//! script side checks names and values, `project_services.js`).

use super::*;
use serde_json::{Map, Value, json};

pub type Result<T> = std::result::Result<T, String>;

/// The queue's items in order.
pub fn items(queue: &mut RenderQueue, stage: &Stage, library: Option<&Library>) -> Value {
    queue.follow(stage);
    queue
        .items
        .iter()
        .map(|item| {
            let comp = bae_motion::query::comp_info(stage, &item.comp);
            json!({
                "id": item.id,
                "comp": item.comp,
                "render": item.render && !needs_output(item),
                "status": status(item),
                "started": item.started.map(|t| {
                    t.duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_millis() as f64)
                }),
                "elapsed": elapsed(item),
                "comment": item.comment,
                "log": LogMode::ALL.iter().position(|(m, _)| *m == item.log),
                "notify": item.notify,
                "skip": item.skip,
                "settings": render_settings(item, comp.as_ref()),
                "outputs": item.outputs.iter().map(|o| json!({
                    "file": (!o.output.trim().is_empty()).then_some(&o.output),
                    "name": templates::output_name(o, library)
                        .unwrap_or_else(|| tr(format_label(o.format))),
                    "settings": output_settings(item, o, comp.as_ref()),
                })).collect::<Vec<_>>(),
            })
        })
        .collect()
}

pub fn needs_output(item: &QueueItem) -> bool {
    item.outputs.iter().any(|o| o.output.trim().is_empty())
}

/// AE's `RQItemStatus`.
pub fn status(item: &QueueItem) -> u32 {
    match &item.status {
        ItemStatus::Queued if needs_output(item) => 3013,
        ItemStatus::Queued if !item.render => 3014,
        ItemStatus::Queued => 3015,
        ItemStatus::Rendering { .. } => 3016,
        ItemStatus::Stopped { .. } => 3017,
        ItemStatus::Failed(_) => 3018,
        ItemStatus::Done { .. } => 3019,
    }
}

pub fn elapsed(item: &QueueItem) -> f64 {
    match item.status {
        ItemStatus::Done { seconds, .. } => seconds,
        ItemStatus::Rendering { .. } => item
            .started
            .and_then(|t| t.elapsed().ok())
            .map_or(0.0, |t| t.as_secs_f64()),
        _ => 0.0,
    }
}

/// The time span's start and end.
pub fn span_times(item: &QueueItem) -> (Time, Time) {
    match item.time_span() {
        Span::Custom(start, end) => (start, end),
        _ => (
            item.rate.frame_to_time(item.start),
            item.rate.frame_to_time(item.end + 1),
        ),
    }
}

pub const RESOLUTIONS: [(QueueResolution, i64); 5] = [
    (QueueResolution::Current, 0),
    (QueueResolution::Full, 1),
    (QueueResolution::Half, 2),
    (QueueResolution::Third, 3),
    (QueueResolution::Quarter, 4),
];
pub const PROXIES: [(ProxyUse, i64); 4] = [
    (ProxyUse::None, 0),
    (ProxyUse::All, 1),
    (ProxyUse::Current, 2),
    (ProxyUse::CompsOnly, 3),
];
pub const SWITCHES: [(SwitchUse, i64); 3] = [
    (SwitchUse::Off, 0),
    (SwitchUse::Checked, 1),
    (SwitchUse::Current, 2),
];

pub const QUALITY_NUMBERS: [(Option<LayerQuality>, i64); 4] = [
    (None, -1),
    (Some(LayerQuality::Wireframe), 0),
    (Some(LayerQuality::Draft), 1),
    (Some(LayerQuality::Best), 2),
];
/// Solo Switches and Guide Layers.
pub const LAYERS: [(bool, i64); 2] = [(false, 0), (true, 2)];

pub fn number_of<T: PartialEq>(table: &[(T, i64)], v: &T) -> i64 {
    table.iter().find(|(x, _)| x == v).map_or(0, |(_, n)| *n)
}

/// `RenderQueueItem.getSettings(GetSettingsFormat.NUMBER)`: Render Settings.
pub fn render_settings(item: &QueueItem, comp: Option<&CompInfo>) -> Value {
    let (start, end) = span_times(item);
    let step = number_of(&RESOLUTIONS, &item.resolution);
    json!({
        "3:2 Pulldown": 0,
        "Color Depth": -1,
        "Disk Cache": 0,
        "Effects": number_of(&SWITCHES, &item.layers.effects),
        "Field Render": 0,
        "Frame Blending": number_of(&SWITCHES, &item.frame_blending),
        "Frame Rate": i32::from(item.frame_rate.is_some()),
        "Guide Layers": number_of(&LAYERS, &item.layers.guides),
        "Motion Blur": number_of(&SWITCHES, &item.motion_blur),
        "Proxy Use": number_of(&PROXIES, &item.proxy_use),
        "Quality": number_of(&QUALITY_NUMBERS, &item.layers.quality),
        "Resolution": {"x": step, "y": step},
        "Skip Existing Files": item.skip_existing,
        "Solo Switches": number_of(&LAYERS, &item.layers.solo),
        "Time Span": match item.time_span() {
            Span::Composition => 0,
            Span::WorkArea => 1,
            Span::Custom(..) => 2,
        },
        "Time Span Duration": (end - start).as_seconds(),
        "Time Span End": end.as_seconds(),
        "Time Span Start": start.as_seconds(),
        "Use comp's frame rate": comp.map_or(item.rate, |c| c.frame_rate).as_f64(),
        "Use this frame rate": item.frame_rate.unwrap_or(item.other_rate).as_f64(),
    })
}

/// AE's numbers of the formats BAE writes.
pub fn format_number(format: ExportFormat) -> i64 {
    match format {
        ExportFormat::H264 | ExportFormat::Hevc => 2,
        ExportFormat::Jpeg => 4,
        ExportFormat::Exr => 6,
        ExportFormat::Png => 7,
        ExportFormat::Tiff => 12,
        ExportFormat::Wav => 14,
        _ => 9,
    }
}

/// `OutputModule.getSettings(GetSettingsFormat.NUMBER)`.
pub fn output_settings(item: &QueueItem, o: &QueueOutput, comp: Option<&CompInfo>) -> Value {
    let sound = o.format == ExportFormat::Wav;
    let depth = i64::from(o.bits)
        * match o.channels {
            Channels::RgbAlpha => 4,
            _ => 3,
        };
    let size = match (o.geometry.resize, o.geometry.size, comp) {
        (true, Some(size), _) => size,
        (_, _, Some(comp)) if !sound => [comp.width, comp.height],
        _ => [0, 0],
    };
    let path = Path::new(&o.output);
    let named = |p: Option<&std::ffi::OsStr>| p.unwrap_or_default().to_string_lossy().into_owned();
    let [top, left, bottom, right] = o.geometry.edges;
    json!({
        "Audio Bit Depth": o.audio.bits / 8,
        "Audio Channels": o.audio.channels,
        "Audio Sample Rate": o.audio.rate,
        "Channels": match o.channels {
            Channels::Rgb => 0,
            Channels::RgbAlpha => 1,
            Channels::Alpha => 2,
        },
        "Color": i32::from(!o.is_straight()),
        "Crop": o.geometry.crop,
        "Crop Bottom": bottom,
        "Crop Left": left,
        "Crop Right": right,
        "Crop Top": top,
        "Depth": depth,
        "Format": format_number(o.format),
        "Include Project Link": false,
        "Include Source XMP Metadata": false,
        "Lock Aspect Ratio": o.geometry.lock_aspect,
        "Output Audio": match o.audio.output {
            _ if o.format.is_image() => 1,
            OutputAudio::Off => 1,
            OutputAudio::On => 2,
            OutputAudio::Auto => 3,
        },
        "Output File Info": {
            "Full Flat Path": o.output,
            "Base Path": path.parent().map(|p| p.to_string_lossy()).unwrap_or_default(),
            "Subfolder Path": "",
            "File Name": named(path.file_name()),
            "File Template": if o.output.is_empty() {
                String::new()
            } else {
                format!("{}.[fileExtension]", named(path.file_stem()))
            },
        },
        "Post-Render Action": post_number(&item.post_render),
        "Resize": o.geometry.resize,
        "Resize Quality": i32::from(o.geometry.high_quality),
        "Resize to": {"x": size[0], "y": size[1]},
        "Starting #": o.start_number.unwrap_or(item.start),
        "Use Comp Frame Number": o.start_number.is_none() && !sound,
        "Use Region of Interest": o.geometry.roi,
        "Video Output": !sound,
    })
}

pub fn post_number(action: &PostRender) -> i64 {
    match action {
        PostRender::None => 0,
        PostRender::Import => 1,
        PostRender::ImportReplace(_) => 2,
        PostRender::SetProxy(_) => 3,
    }
}

pub fn post_action(number: i64, comp: &PrimPath) -> PostRender {
    match number {
        1 => PostRender::Import,
        2 => PostRender::ImportReplace(comp.clone()),
        3 => PostRender::SetProxy(comp.clone()),
        _ => PostRender::None,
    }
}

pub fn not_yet(what: &str, value: &Value) -> String {
    format!("Setting “{what}” to {value} is not supported by BAE scripting yet")
}

/// The templates `applyTemplate` takes, as the panel's menus have them.
pub fn template_names(library: Option<&Library>) -> Value {
    json!({
        "render": templates::render_names(library),
        "output": templates::output_names(library),
    })
}

/// What a script sets of item `id` (`module` `None`) or one of its output
/// modules.
pub fn set(
    queue: &mut RenderQueue,
    stage: &Stage,
    library: Option<&Library>,
    project: Option<&Path>,
    (id, module): (u64, Option<usize>),
    values: &Map<String, Value>,
) -> Result<()> {
    queue.follow(stage);
    let item = queue.item_mut(id).ok_or("invalid queue item")?;
    let comp = bae_motion::query::comp_info(stage, &item.comp).ok_or("the comp is gone")?;
    // Nothing of it when one is refused.
    let mut edited = item.clone();
    // Whether the comp numbers the frames is settled before the number is.
    let (first, rest): (Vec<_>, Vec<_>) = values
        .iter()
        .partition(|(name, _)| *name == "Use Comp Frame Number");
    for (name, value) in first.into_iter().chain(rest) {
        match module {
            None => set_item(&mut edited, &comp, library, name, value)?,
            Some(index) => {
                set_output(&mut edited, index, &comp, library, project, name, value)?;
            }
        }
    }
    *item = edited;
    Ok(())
}

pub fn set_item(
    item: &mut QueueItem,
    comp: &CompInfo,
    library: Option<&Library>,
    name: &str,
    value: &Value,
) -> Result<()> {
    let seconds = || {
        value
            .as_f64()
            .map(Time::from_seconds)
            .ok_or_else(|| format!("{name}: expected seconds"))
    };
    let number = || value.as_f64().map_or(-1, |n| n as i64);
    let custom = |item: &mut QueueItem, start: Time, length: Time| {
        let frame = comp.frame_rate.frame_duration();
        if length.0 < frame.0 {
            return Err(format!(
                "After Effects error: Value {} out of range {:.2} to 89478480.",
                length.as_seconds(),
                frame.as_seconds()
            ));
        }
        item.set_time_span(Span::Custom(start, start + length), comp);
        Ok(())
    };
    let (start, end) = span_times(item);
    match name {
        "render" => item.render = value == true,
        "comment" => item.comment = value.as_str().unwrap_or_default().to_owned(),
        "log" => {
            let mode = LogMode::ALL.get(number() as usize).ok_or("invalid log")?;
            item.log = mode.0;
        }
        "notify" => item.notify = value == true,
        "skip" => item.skip = u32::try_from(number()).map_err(|e| e.to_string())?,
        // `timeSpanStart` moves a custom span; of the work area or the whole
        // comp it makes one with the same end. Time Span Start of the
        // settings always keeps the end.
        "timeSpanStart" => {
            let to = seconds()?;
            let moves = matches!(item.time_span(), Span::Custom(..)) || to >= end;
            custom(item, to, if moves { end - start } else { end - to })?;
        }
        "Time Span Start" => {
            let to = seconds()?;
            custom(item, to, if to >= end { end - start } else { end - to })?;
        }
        "timeSpanDuration" | "Time Span Duration" => custom(item, start, seconds()?)?,
        "Time Span End" => custom(item, start, seconds()? - start)?,
        "Time Span" => {
            let span = if number() == 0 {
                Span::Composition
            } else {
                Span::WorkArea
            };
            item.set_time_span(span, comp);
        }
        "Resolution" => {
            let step = |axis: &str| value[axis].as_f64().map(|n| n as i64);
            let resolution = RESOLUTIONS
                .iter()
                .find(|(_, n)| step("x") == Some(*n) && step("y") == Some(*n))
                .ok_or_else(|| not_yet(name, value))?;
            item.resolution = resolution.0;
        }
        "Proxy Use" => {
            let proxies = PROXIES.iter().find(|(_, n)| *n == number());
            item.proxy_use = proxies.ok_or_else(|| not_yet(name, value))?.0;
        }
        "Motion Blur" | "Frame Blending" | "Effects" => {
            let set = SWITCHES.iter().find(|(_, n)| *n == number());
            let set = set.ok_or_else(|| not_yet(name, value))?.0;
            match name {
                "Motion Blur" => item.motion_blur = set,
                "Effects" => item.layers.effects = set,
                _ => item.frame_blending = set,
            }
        }
        "Quality" => {
            let set = QUALITY_NUMBERS.iter().find(|(_, n)| *n == number());
            item.layers.quality = set.ok_or_else(|| not_yet(name, value))?.0;
        }
        "Solo Switches" | "Guide Layers" => {
            let set = LAYERS.iter().find(|(_, n)| *n == number());
            let set = set.ok_or_else(|| not_yet(name, value))?.0;
            match name {
                "Guide Layers" => item.layers.guides = set,
                _ => item.layers.solo = set,
            }
        }
        "Skip Existing Files" => item.skip_existing = value == true,
        "Frame Rate" => item.frame_rate = (number() == 1).then_some(item.other_rate),
        "Use this frame rate" => {
            let fps = value.as_f64().filter(|f| (1.0..=999.0).contains(f));
            let fps = FrameRate::from_fps(fps.ok_or_else(|| not_yet(name, value))?);
            item.other_rate = fps;
            item.frame_rate = item.frame_rate.map(|_| fps);
        }
        "template" => {
            let template = value.as_str().unwrap_or_default();
            if !templates::apply_render(item, comp, library, template) {
                return Err(no_template(template));
            }
        }
        // One setting each: BAE renders as they stand.
        _ => {
            let now = render_settings(item, Some(comp));
            if now[name].as_f64() != value.as_f64() || now[name].as_f64().is_none() {
                return Err(not_yet(name, value));
            }
        }
    }
    Ok(())
}

pub fn no_template(name: &str) -> String {
    format!("After Effects error: {name} is not a valid template name.")
}

pub fn set_output(
    item: &mut QueueItem,
    index: usize,
    comp: &CompInfo,
    library: Option<&Library>,
    project: Option<&Path>,
    name: &str,
    value: &Value,
) -> Result<()> {
    let number = || value.as_f64().map_or(-1, |n| n as i64);
    if name == "Post-Render Action" {
        item.post_render = post_action(number(), &item.comp);
        return Ok(());
    }
    let (start, end) = (item.start, item.end);
    let count = item.outputs.len();
    let output = item
        .outputs
        .get_mut(index)
        .ok_or("invalid output module index")?;
    let on = value == true;
    match name {
        "remove" if count < 2 => {
            return Err(
                "After Effects error: Can not delete the last OutputModule of a RenderQueueItem."
                    .into(),
            );
        }
        "remove" => {
            item.outputs.remove(index);
        }
        "path" => write_to(output, value.as_str().unwrap_or_default()),
        "template" => {
            let template = value.as_str().unwrap_or_default();
            if !templates::apply_output(output, library, template) {
                return Err(no_template(template));
            }
        }
        "Audio Bit Depth" => output.audio.bits = number() as u16 * 8,
        "Audio Channels" => output.audio.channels = number() as u16,
        "Audio Sample Rate" => {
            let rates = audio_rates(output.format, output.pcm_audio);
            let rate = rates.iter().find(|r| i64::from(**r) == number());
            output.audio.rate = *rate.ok_or_else(|| not_yet(name, value))?;
        }
        "Output Audio" => {
            output.audio.output = match number() {
                1 => OutputAudio::Off,
                2 => OutputAudio::On,
                _ => OutputAudio::Auto,
            };
        }
        "Crop" => output.geometry.crop = on,
        "Use Region of Interest" => output.geometry.roi = on,
        "Crop Top" => output.geometry.edges[0] = number() as i32,
        "Crop Left" => output.geometry.edges[1] = number() as i32,
        "Crop Bottom" => output.geometry.edges[2] = number() as i32,
        "Crop Right" => output.geometry.edges[3] = number() as i32,
        "Lock Aspect Ratio" => output.geometry.lock_aspect = on,
        "Resize Quality" => output.geometry.high_quality = number() == 1,
        // Off, it is the comp's size again (AE).
        "Resize" => {
            output.geometry.resize = on;
            if !on {
                (output.geometry.size, output.geometry.preset) = (None, None);
            }
        }
        "Resize to" => {
            let side = |axis: &str| {
                value[axis]
                    .as_f64()
                    .filter(|n| (1.0..=30_000.0).contains(n))
            };
            let (Some(x), Some(y)) = (side("x"), side("y")) else {
                return Err(not_yet(name, value));
            };
            output.geometry.resize = true;
            (output.geometry.size, output.geometry.preset) = (Some([x as u32, y as u32]), None);
        }
        "Use Comp Frame Number" => {
            output.start_number = (!on).then(|| output.start_number.unwrap_or(0));
        }
        // Without effect while the comp's numbers are used (AE).
        "Starting #" => output.start_number = output.start_number.map(|_| number()),
        "Output File Info" => {
            let part = |key: &str| value[key].as_str().filter(|s| !s.is_empty());
            let base =
                part("Base Path").map(|b| Path::new(b).join(part("Subfolder Path").unwrap_or("")));
            match (
                part("Full Flat Path"),
                base,
                part("File Name"),
                part("File Template"),
            ) {
                (Some(path), ..) => write_to(output, path),
                (_, Some(base), _, Some(template)) => {
                    let context = filenames::Context {
                        comp,
                        start,
                        end,
                        project,
                    };
                    let pattern = template.replace("[fileExtension]", "[extension]");
                    output.naming = filenames::Naming::in_comp_folder(&base);
                    if !context.apply(output, &pattern) {
                        return Err(not_yet(name, value));
                    }
                }
                (_, Some(base), Some(file), _) => {
                    write_to(output, &base.join(file).to_string_lossy())
                }
                _ => {
                    return Err("After Effects error: Invalid Value for key: <Output File Info>.  With either \"File Name\" or \"File Template\", must also pass \"Base Path\".".into());
                }
            }
        }
        "Video Output" if on == (output.format != ExportFormat::Wav) => {}
        _ => return Err(not_yet(name, value)),
    }
    Ok(())
}

/// `OutputModule.file`: the file written, with the format's extension, and
/// without frame numbers for a movie (AE).
pub fn write_to(output: &mut QueueOutput, path: &str) {
    let path = Path::new(path);
    let known = path
        .extension()
        .is_none_or(|e| ExportFormat::parse(&e.to_string_lossy().to_ascii_lowercase()).is_some());
    let path = if let (true, Some(stem)) = (known, path.file_stem()) {
        let mut stem = stem.to_string_lossy().into_owned();
        if !output.format.is_image() {
            stem = without_frame_run(&stem);
        }
        path.with_file_name(format!("{stem}.{}", output.format.extension()))
    } else {
        path.to_owned()
    };
    output.output = path.to_string_lossy().into_owned();
    output.naming.pattern = None;
    output.replace_agreed = None;
}

/// `RenderQueueItem.duplicate()`: the copy's id. It has no output file yet,
/// but its other settings.
/// The item's render settings, or the settings of output module `module`, as
/// the template `name`.
pub fn save_template(
    queue: &RenderQueue,
    store: &templates::Store,
    id: u64,
    module: Option<usize>,
    name: &str,
) -> Result<Value> {
    let item = queue.items().iter().find(|i| i.id == id);
    let item = item.ok_or("invalid queue item")?;
    let template = match module {
        None => templates::Template::Render(templates::Render::capture(item)),
        Some(index) => {
            let module = item.outputs.get(index).ok_or("invalid output module")?;
            templates::Template::Output(templates::Output::capture(module))
        }
    };
    store.save(name, &template)?;
    Ok(Value::Null)
}

pub fn duplicate(queue: &mut RenderQueue, id: u64) -> Result<u64> {
    let copy = queue.next_id;
    queue.duplicate(id, true);
    let item = queue.item_mut(copy).ok_or("invalid queue item")?;
    for output in &mut item.outputs {
        output.output.clear();
        output.naming.pattern = None;
        output.replace_agreed = None;
    }
    Ok(copy)
}

/// `RenderQueueItem.outputModules.add()`: one of the default output module,
/// without a file; how many there are then.
pub fn add_output(queue: &mut RenderQueue, id: u64) -> Result<usize> {
    let item = queue.item_mut(id).ok_or("invalid queue item")?;
    let naming = filenames::Naming::default();
    item.outputs
        .push(QueueOutput::new(DEFAULT_FORMAT, String::new(), naming));
    Ok(item.outputs.len())
}

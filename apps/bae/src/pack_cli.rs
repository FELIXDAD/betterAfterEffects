//! `bae pack <PROJECT>`: package a project and every asset file it uses into
//! one self-contained `.baez` (workstream 21's `bae_package::pack`). The project
//! and its files are not changed; the package keeps the project's manifest
//! fields, including the saved view (open comps), so it opens where the project
//! was left.
//!
//! ```text
//! bae pack Film.bae                  → Film.baez next to it
//! bae pack Film.bae -o out.baez --overwrite --used-only --json
//! bae pack Film.bae --trim --handles 30   → only the used part of each movie
//! ```
//!
//! [`MediaClipTrimmer`] cuts movies and [`SystemFontFinder`] finds font files
//! for every packing path of the app (this command, File > Dependencies >
//! Collect Files and Package Project, the `package.*` commands of agents): workstream 08's
//! platform trimmers and the text engine's font list, installed when the
//! module builds.
//!
//! Errors name the file and say what is wrong, in the UI language
//! (`file_error`), like `bae export-json` and `bae render`.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use bae_app::{AppBuilder, AppModule};
use bae_media::{MediaKind, ProResProfile, TrimMode, TrimRequest, VideoCodec};
use bae_package::{
    ClipTrimRequest, ClipTrimmer, PackOptions, PackSource, PackageError, TrimOptions, TrimmedClip,
    WriteOptions,
};
use bae_platform::cli::{self, CliSubcommand};
use clap::{Arg, ArgAction};

use crate::document::Document;
use crate::i18n::tr;

/// Implements the reserved `pack` subcommand.
#[derive(Debug, Default)]
pub struct PackCliModule;

impl AppModule for PackCliModule {
    fn name(&self) -> &str {
        "bae-pack-cli"
    }

    fn build(&self, app: &mut AppBuilder) {
        bae_package::install_clip_trimmer(std::sync::Arc::new(MediaClipTrimmer));
        bae_package::install_font_finder(std::sync::Arc::new(SystemFontFinder));
        let registry = app.registry::<CliSubcommand>();
        let pack = CliSubcommand::new("pack", "Pack a project and its assets into a .baez file")
            .with_args(|cmd| {
                cmd.arg(
                    Arg::new("project")
                        .value_name("PROJECT")
                        .required(true)
                        .value_parser(clap::value_parser!(PathBuf))
                        .help("The project (.bae, .baez or .aep)"),
                )
                .arg(
                    Arg::new("out")
                        .long("out")
                        .short('o')
                        .value_name("FILE")
                        .value_parser(clap::value_parser!(PathBuf))
                        .help("The .baez to write (default: next to the project, same name)"),
                )
                .arg(
                    Arg::new("overwrite")
                        .long("overwrite")
                        .action(ArgAction::SetTrue)
                        .help("Replace an existing file"),
                )
                .arg(
                    Arg::new("used-only")
                        .long("used-only")
                        .action(ArgAction::SetTrue)
                        .help("Leave out assets that no composition uses"),
                )
                .arg(
                    Arg::new("fail-on-missing")
                        .long("fail-on-missing")
                        .action(ArgAction::SetTrue)
                        .help("Fail instead of packing when asset files are missing"),
                )
                .arg(
                    Arg::new("trim")
                        .long("trim")
                        .action(ArgAction::SetTrue)
                        .help("Pack only the part of each movie and image sequence the project uses"),
                )
                .arg(
                    Arg::new("handles")
                        .long("handles")
                        .value_name("FRAMES")
                        .value_parser(clap::value_parser!(u32))
                        .default_value("30")
                        .help("With --trim: extra frames kept before and after the used part"),
                )
                .arg(
                    Arg::new("reencode")
                        .long("reencode")
                        .action(ArgAction::SetTrue)
                        .help("With --trim: re-encode exactly the used frames instead of copying whole keyframe groups"),
                )
                .arg(
                    Arg::new("embed-fonts")
                        .long("embed-fonts")
                        .action(ArgAction::SetTrue)
                        .help("Also pack the font files the text uses, when their license allows it"),
                )
                .arg(
                    Arg::new("json")
                        .long("json")
                        .action(ArgAction::SetTrue)
                        .help("Print the package report as JSON"),
                )
            })
            .uses_plugins_for(crate::windowless::is_of_ae)
            .with_run(|ctx| {
                let m = ctx.matches;
                let project = m.get_one::<PathBuf>("project").expect("required");
                let out = m
                    .get_one::<PathBuf>("out")
                    .map(|o| baez_path(o.clone()))
                    .unwrap_or_else(|| default_output(project));
                let options = PackOptions {
                    include_unused: !m.get_flag("used-only"),
                    fail_on_missing: m.get_flag("fail-on-missing"),
                    fonts: if m.get_flag("embed-fonts") {
                        bae_package::FontPolicy::Embed
                    } else {
                        bae_package::FontPolicy::Record
                    },
                    trim: m.get_flag("trim").then(|| TrimOptions {
                        handle_frames: m.get_one::<u32>("handles").copied().unwrap_or(30),
                        mode: if m.get_flag("reencode") {
                            bae_package::TrimMode::Reencode
                        } else {
                            bae_package::TrimMode::PreferPassthrough
                        },
                        ..TrimOptions::default()
                    }),
                    ..PackOptions::default()
                };
                let write = WriteOptions {
                    overwrite: m.get_flag("overwrite"),
                };
                let report = pack(project, &out, &options, write)?;
                if m.get_flag("json") {
                    println!("{}", serde_json::to_string_pretty(&report)?);
                } else {
                    let s = &report.stats;
                    println!(
                        "{} {}: {} {}, {:.1} MiB",
                        tr("packed"),
                        out.display(),
                        s.files,
                        tr("asset file(s)"),
                        s.output_bytes.unwrap_or(0) as f64 / (1024.0 * 1024.0)
                    );
                    if s.trimmed > 0 {
                        println!(
                            "{}: {}, {:.1} → {:.1} MiB",
                            tr("trimmed"),
                            s.trimmed,
                            s.untrimmed_bytes as f64 / (1024.0 * 1024.0),
                            s.asset_bytes as f64 / (1024.0 * 1024.0)
                        );
                    }
                    for w in &report.warnings {
                        eprintln!("{}: {}", tr("warning"), w.message);
                    }
                }
                Ok(ExitCode::SUCCESS)
            });
        if let Err(error) = cli::implement(&registry, app.current_owner(), pack) {
            tracing::warn!("pack not registered: {error}");
        }
    }
}

/// Open `project` and write the package to `out`.
pub fn pack(
    project: &Path,
    out: &Path,
    options: &PackOptions,
    write: WriteOptions,
) -> anyhow::Result<bae_package::PackageReport> {
    let opened = if crate::files::opens_as_ae(project) {
        crate::windowless::open_named(project)?.project
    } else {
        // A shared folder with everyone's edits since its last save (sync spec 4.9).
        Document::load_with_logs(project)
            .map_err(|error| anyhow::anyhow!(crate::file_error::describe_open(project, &error)))?
            .project
    };
    bae_package::pack(&PackSource::project(&opened), out, options, write)
        .map_err(|error| anyhow::anyhow!(describe_pack_error(out, error)))
}

/// Cuts movies for packaging with `bae_media`'s trimmers (AVFoundation on
/// macOS, Media Foundation on Windows): whole keyframe groups copied, or the
/// exact frames re-encoded (ProRes on macOS, in a QuickTime file).
#[derive(Debug, Default, Clone, Copy)]
pub struct MediaClipTrimmer;

impl ClipTrimmer for MediaClipTrimmer {
    fn trim(&self, r: &ClipTrimRequest<'_>) -> Result<Option<TrimmedClip>, String> {
        let formats = bae_media::MediaFormats::builtin();
        let Ok(mut source) = formats.open(r.source, &bae_media::OpenOptions::default()) else {
            return Ok(None);
        };
        let info = source.info().clone();
        if info.kind != MediaKind::Movie || info.video.is_none() {
            return Ok(None);
        }
        let trimmers = bae_media::builtin_trimmers();
        let Some(trimmer) = trimmers.iter().find(|t| t.supports(&info)) else {
            return Ok(None);
        };
        let codec = r.options.codec.as_deref().map(parse_codec).transpose()?;
        let mut request = TrimRequest {
            source: r.source.to_owned(),
            output: r.output.to_owned(),
            range: bae_media::TimeRange::new(r.start, r.end),
            handles: bae_model::Time::ZERO,
            mode: match r.options.mode {
                bae_package::TrimMode::PreferPassthrough => TrimMode::PreferPassthrough,
                bae_package::TrimMode::Passthrough => TrimMode::Passthrough,
                bae_package::TrimMode::Reencode => TrimMode::Reencode,
            },
            reencode_codec: codec,
        };
        // ProRes and Animation only go into QuickTime files.
        let sync = source.sync_frames();
        drop(source);
        let plan =
            bae_media::plan_trim(&info, sync.as_deref(), &request).map_err(|e| e.to_string())?;
        let quicktime_codec = match codec {
            Some(c) => matches!(c, VideoCodec::ProRes(_) | VideoCodec::Animation),
            None => cfg!(target_vendor = "apple"),
        };
        if !plan.passthrough && quicktime_codec {
            request.output.set_extension("mov");
        }
        let result = trimmer.trim(&request).map_err(|e| e.to_string())?;
        Ok(Some(TrimmedClip {
            output: request.output,
            start: result.source_range.start,
            end: result.source_range.end,
            passthrough: result.passthrough,
        }))
    }
}

/// Finds installed fonts' files through the text engine's font list (the
/// one text layers render with).
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemFontFinder;

impl bae_package::FontFinder for SystemFontFinder {
    fn find(&self, name: &str) -> Option<bae_package::FontFile> {
        let fonts = bae_text::system_fonts();
        let mut fonts = fonts.lock();
        let (path, index) = fonts
            .get_or_insert_with(bae_text::FontSystem::new)
            .font_file(name)?;
        Some(bae_package::FontFile { path, index })
    }

    fn face_in(&self, font: Vec<u8>, name: &str) -> Option<String> {
        let faces = bae_text::FontSystem::without_system_fonts().register_font_data(font);
        let named = |f: &&bae_text::FontFace| f.postscript_name.eq_ignore_ascii_case(name);
        let by_hand = |f: &&bae_text::FontFace| {
            (f.instance.as_ref()).is_some_and(|i| i.set_by_hand(name).is_some())
        };
        // A family's name stands for its regular face.
        let family = |f: &&bae_text::FontFace| {
            f.family.eq_ignore_ascii_case(name) && f.weight == 400.0 && !f.italic
        };
        let mut found = faces.iter().find(named);
        found = found.or_else(|| faces.iter().find(by_hand));
        let face = found.or_else(|| faces.iter().find(family))?;
        Some(match &face.instance {
            Some(instance) => instance.font.clone(),
            None => face.postscript_name.clone(),
        })
    }
}

/// `TrimOptions::codec` names: `h264`, `hevc`, `prores_proxy`, `prores_lt`,
/// `prores_422`, `prores_422_hq`, `prores_4444`, `prores_4444_xq`, `animation`.
fn parse_codec(name: &str) -> Result<VideoCodec, String> {
    Ok(match name.to_ascii_lowercase().as_str() {
        "h264" | "h.264" | "avc" => VideoCodec::H264,
        "hevc" | "h265" | "h.265" => VideoCodec::Hevc,
        "prores_proxy" => VideoCodec::ProRes(ProResProfile::Proxy),
        "prores_lt" => VideoCodec::ProRes(ProResProfile::Lt),
        "prores" | "prores_422" => VideoCodec::ProRes(ProResProfile::Standard),
        "prores_422_hq" | "prores_hq" => VideoCodec::ProRes(ProResProfile::Hq),
        "prores_4444" => VideoCodec::ProRes(ProResProfile::P4444),
        "prores_4444_xq" => VideoCodec::ProRes(ProResProfile::P4444Xq),
        "animation" => VideoCodec::Animation,
        other => return Err(format!("unknown codec {other}")),
    })
}

/// `Film.bae` → `Film.baez` next to it (`Film-packed.baez` when the input is
/// already that file).
fn default_output(project: &Path) -> PathBuf {
    let project = match project.parent() {
        Some(dir) if project.file_name().is_some_and(|n| n == "project.json") => dir,
        _ => project,
    };
    let dir = project.parent().unwrap_or(Path::new(""));
    let stem = project
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "project".to_owned());
    let out = dir.join(format!("{stem}.baez"));
    if out == project {
        dir.join(format!("{stem}-packed.baez"))
    } else {
        out
    }
}

/// The package always gets the `.baez` extension.
fn baez_path(path: PathBuf) -> PathBuf {
    if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("baez"))
    {
        path.with_extension("baez")
    } else {
        let mut name = path.into_os_string();
        name.push(".baez");
        PathBuf::from(name)
    }
}

/// What went wrong writing the package, naming the file.
fn describe_pack_error(out: &Path, error: PackageError) -> String {
    let file = out.display().to_string();
    let sentence = match &error {
        PackageError::OutputExists(_) => {
            tr("“{file}” already exists; use --overwrite to replace it.").replace("{file}", &file)
        }
        PackageError::OutputIsSource(_) => {
            tr("“{file}” would overwrite the project or one of its assets.")
                .replace("{file}", &file)
        }
        PackageError::MissingAssets(list) => {
            tr("{n} asset file(s) are missing; nothing was written.")
                .replace("{n}", &list.len().to_string())
        }
        _ => return crate::file_error::describe_save(out, &anyhow::Error::new(error)),
    };
    tracing::debug!("cannot pack {}: {error}", out.display());
    sentence
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A package's font file is known by its own name, by those of its
    /// instances and by its family's.
    #[test]
    fn a_font_file_is_known_by_all_of_its_names() {
        use bae_package::FontFinder as _;
        let mut fonts = bae_text::FontSystem::new();
        // (A variable font each system has.)
        let families = ["Skia", "New York", "Bahnschrift"];
        let Some(bold) = families.iter().find_map(|family| {
            let faces = fonts.faces(family).into_iter();
            let mut other = faces
                .filter(|f| (f.instance.as_ref()).is_some_and(|i| i.font != f.postscript_name));
            other.next()
        }) else {
            return;
        };
        let own = bold.instance.as_ref().unwrap().font.clone();
        let (path, _) = fonts.font_file(&bold.postscript_name).unwrap();
        let data = std::fs::read(path).unwrap();
        let face = |name: &str| SystemFontFinder.face_in(data.clone(), name);
        assert_eq!(face(&bold.postscript_name), Some(own.clone()));
        assert_eq!(face(&own), Some(own));
        assert_eq!(face("No Such Font"), None);
    }

    #[test]
    fn output_names() {
        assert_eq!(
            default_output(Path::new("/p/Film.bae")),
            PathBuf::from("/p/Film.baez")
        );
        assert_eq!(
            default_output(Path::new("/p/Film.baez")),
            PathBuf::from("/p/Film-packed.baez")
        );
        assert_eq!(
            default_output(Path::new("/p/Film.bae/project.json")),
            PathBuf::from("/p/Film.baez")
        );
        assert_eq!(baez_path("a".into()), PathBuf::from("a.baez"));
        assert_eq!(baez_path("a.BAEZ".into()), PathBuf::from("a.baez"));
        assert_eq!(baez_path("a.zip".into()), PathBuf::from("a.zip.baez"));
    }

    /// Two seconds of a six-second movie, from its middle, packed as the
    /// Package Project dialog does by default: what the package plays is what
    /// the project played, sample for sample, or close to it where the sound was
    /// encoded again.
    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn a_package_with_trimmed_movies_sounds_as_the_project_did() {
        use bae_media::audio::time_to_sample;
        use bae_model::{PrimPath, Time};
        use serde_json::json;

        const HZ: u32 = 48_000;
        let dir = tempfile::tempdir().unwrap();
        let movie = dir.path().join("clip.mp4");
        let rate = bae_model::FrameRate::FPS_25;
        let mut settings = bae_media::EncodeSettings::new(&movie, VideoCodec::H264, 160, 96, rate);
        settings.keyframe_interval = Some(25);
        settings.audio = Some(bae_media::export::AudioEncodeSettings::aac_stereo());
        let mut writer = bae_media::MediaEncoders::builtin()
            .create(&settings)
            .unwrap();
        let end = time_to_sample(rate.frame_to_time(150), HZ);
        let tone = |i: i64| {
            let t = i as f64 / f64::from(HZ);
            ((200.0 + 60.0 * t) * t * std::f64::consts::TAU).sin() as f32 * 0.5
        };
        writer
            .push_audio(&bae_media::AudioBuffer {
                sample_rate: HZ,
                channels: 2,
                samples: (0..end).flat_map(|i| [tone(i); 2]).collect(),
            })
            .unwrap();
        writer.end_audio().unwrap();
        for n in 0..150_u8 {
            writer
                .push_frame(&bae_media::CpuFrame {
                    width: 160,
                    height: 96,
                    format: bae_media::PixelFormat::Bgra8,
                    data: [n, n, n, 255].repeat(160 * 96),
                    pixel_aspect: settings.pixel_aspect,
                    alpha: bae_media::AlphaMode::Opaque,
                    color: bae_media::ColorInfo::default(),
                })
                .unwrap();
        }
        writer.finish().unwrap();

        let mut project = bae_model::Project::new();
        let mut reg = bae_model::CommandRegistry::with_builtins();
        bae_motion::register_commands(&mut reg);
        let user = bae_model::AuthorId::new("user:test").unwrap();
        let mut run = |id: &str, params| {
            let done = reg.execute(&mut project.stage, &user, id, params);
            done.unwrap().output
        };
        let probed =
            bae_ui_motion::import::probe(std::slice::from_ref(&movie), &Default::default());
        let made = run("item.import", json!({"files": probed.files}));
        let comp = run(
            "comp.create",
            json!({"name": "Film", "width": 160, "height": 96, "fps": 25,
                   "duration": Time::from_seconds(2.0)}),
        );
        let comp = comp["path"].as_str().unwrap().to_owned();
        let layer = run(
            "layer.create",
            json!({"comp": comp, "kind": "footage", "source": made["items"][0]}),
        );
        for (attr, seconds) in [("start_time", -2.5), ("out_point", 2.0)] {
            let value = json!({"type": "time", "value": Time::from_seconds(seconds)});
            run(
                "attr.set",
                json!({"path": layer["path"], "attr": attr, "value": value}),
            );
        }
        let bae = dir.path().join("Film.bae");
        project.save_as(&bae).unwrap();

        let comp = PrimPath::new(&comp).unwrap();
        let heard = |file: &Path| {
            let opened = Document::load_with_logs(file).unwrap();
            let files = bae_render::AssetFiles::open(Some(file));
            let mut mix =
                bae_media::mix::AudioMix::with_files(&opened.project.stage, &comp, &|asset| {
                    files.file(asset).ok().flatten()
                });
            let mut out = vec![[0.0; 2]; 2 * HZ as usize];
            mix.render(0, HZ, &mut out).unwrap();
            out
        };
        let before = heard(&bae);
        let loudest = before.iter().map(|s| s[0].abs()).fold(0.0, f32::max);
        assert!(loudest > 0.4, "the project is heard: {loudest}");
        bae_package::install_clip_trimmer(std::sync::Arc::new(MediaClipTrimmer));
        for (mode, most) in [
            (bae_package::TrimMode::PreferPassthrough, 1e-5),
            (bae_package::TrimMode::Reencode, 0.05),
        ] {
            let baez = dir.path().join(format!("{mode:?}.baez"));
            let options = PackOptions {
                trim: Some(TrimOptions {
                    handle_frames: 5,
                    mode,
                    codec: Some("h264".into()),
                    ..TrimOptions::default()
                }),
                ..PackOptions::default()
            };
            let report = pack(&bae, &baez, &options, WriteOptions::default()).unwrap();
            assert_eq!(report.stats.trimmed, 1, "{mode:?}: {:?}", report.warnings);
            let after = heard(&baez);
            let off = before.iter().zip(&after).map(|(a, b)| (a[0] - b[0]).abs());
            let off = off.fold(0.0, f32::max);
            assert!(off <= most, "{mode:?}: off by {off}");
        }
    }
}

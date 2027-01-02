//! Import through a separately installed Blender. Only file picking needs
//! the GUI thread; installation discovery and conversion run off-thread.
use crate::common;
use bae_app::{AppBuilder, Resources};
use bae_platform::{AppDirs, blender, process::without_console};
use bae_ui::files::{OpenRequest, SharedFilePicker};
use bae_ui::{ActionHandler, Actions, Invocation, PanelContext, tr};
use serde_json::json;
use std::io::Read;
use std::path::{Path, PathBuf};

const PICK: &str = "suite.locate_blender";
const CHOICE: &str = "blender-path.txt";
const EXPORT: &str = include_str!("blend_export.py");

pub(super) fn register(app: &mut AppBuilder) {
    bae_ui::i18n::register(&[
        (
            "Locate a compatible Blender application",
            "请选择兼容的 Blender 程序",
        ),
        (
            "Select the Blender application or blender.exe.",
            "请选择 Blender 应用或 blender.exe。",
        ),
        (
            "This Blender is older than the file.",
            "所选 Blender 版本低于工程的保存版本。",
        ),
        ("No GLB was produced.", "没有生成 GLB 文件。"),
        (
            "Could not read the scene settings.",
            "无法读取三维场景参数。",
        ),
        ("Import 3D Scene", "导入三维场景"),
        (
            "Cycles used approximate shading for {nodes}.",
            "Cycles 对下列节点使用了近似着色方式。{nodes}",
        ),
        (
            "Cycles scene conversion failed. Using the model's preview materials.",
            "Cycles 场景转换失败，已采用模型的预览材质。",
        ),
        (
            "Unsupported lights or cameras were skipped: {names}",
            "未导入不支持的灯光或摄像机：{names}",
        ),
        (
            "Long animation sampled every {n} frames.",
            "长动画每隔 {n} 帧采样一次。",
        ),
        (
            "Light power uses the original numbers as percentages. Brightness may differ.",
            "灯光功率按原数值转为百分比，亮度可能不同。",
        ),
    ]);
    if let Err(e) = app.register_arc::<dyn ActionHandler>(PICK, std::sync::Arc::new(Picker)) {
        tracing::warn!("Blender picker: {e}");
    }
}

struct Picker;
impl ActionHandler for Picker {
    fn actions(&self) -> Vec<String> {
        vec![PICK.to_owned()]
    }
    fn handle(&self, inv: &Invocation, cx: &mut PanelContext<'_>) -> bool {
        if inv.id != PICK {
            return false;
        }
        let Some(source) = inv.params["source"].as_str().map(PathBuf::from) else {
            return true;
        };
        if !is_blend(&source) {
            return true;
        }
        let extensions = if cfg!(windows) {
            vec![("Blender".to_owned(), vec!["exe".into()])]
        } else {
            Vec::new()
        };
        let request = OpenRequest {
            title: tr("Locate a compatible Blender application").to_owned(),
            filters: extensions,
            multiple: false,
            folders: cfg!(target_os = "macos"),
        };
        if let Some(selected) = SharedFilePicker::open(cx.resources, &request).first() {
            if let Some(exe) = blender::executable(selected) {
                start(cx.resources, source, Some(exe));
            } else {
                cx.notice(tr("Select the Blender application or blender.exe."));
            }
        }
        true
    }
}

fn is_blend(path: &Path) -> bool {
    path.extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("blend"))
}

/// The version digits follow the endian marker in both the classic 12-byte
/// header and the extended file header. Never load the scene to probe it.
fn saved_version(source: &Path) -> Option<blender::Version> {
    let mut file = std::io::BufReader::new(std::fs::File::open(source).ok()?);
    let mut head = [0; 20];
    let bytes = std::io::BufRead::fill_buf(&mut file).ok()?;
    if bytes.starts_with(&[0x1f, 0x8b]) {
        flate2::read::GzDecoder::new(file)
            .read_exact(&mut head)
            .ok()?;
    } else if bytes.starts_with(&[0x28, 0xb5, 0x2f, 0xfd]) {
        ruzstd::decoding::StreamingDecoder::new(file)
            .ok()?
            .read_exact(&mut head)
            .ok()?;
    } else {
        file.read_exact(&mut head).ok()?;
    }
    let rest = head.strip_prefix(b"BLENDER")?;
    let mark = rest.iter().position(|b| matches!(b, b'v' | b'V'))?;
    let count = if mark == 1 { 3 } else { 4 };
    let digits = rest.get(mark + 1..mark + 1 + count)?;
    let v: u16 = std::str::from_utf8(digits).ok()?.parse().ok()?;
    Some((v / 100, v % 100, 0))
}

fn convert(
    source: &Path,
    dir: &Path,
    blender: &Path,
    notes: &mut Vec<String>,
) -> Result<PathBuf, String> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let folder = dir.join("models").join(stamp.to_string());
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let source = std::path::absolute(source).map_err(|e| e.to_string())?;
    let out = folder
        .join(
            source
                .file_name()
                .ok_or_else(|| tr("Could not import model.").to_owned())?,
        )
        .with_extension("glb");
    let result = without_console(&mut std::process::Command::new(blender))
        .args(["--background", "--factory-startup", "--disable-autoexec"])
        .arg(&source)
        .args(["--python-exit-code", "1", "--python-expr", EXPORT, "--"])
        .arg(&source)
        .arg(&out)
        .output()
        .map_err(|e| format!("{} {e}", tr("Blender could not export the scene.")))?;
    if result.status.success() && out.metadata().is_ok_and(|f| f.len() > 0) {
        // A separate converter is optional. Its failure must not discard
        // the GLB that already lets the user edit and orbit this model.
        if let Some(component) = bae_render::cycles::program()
            && let Some(base) = component.parent()
            && base.join("export_scene.py").is_file()
        {
            let result = without_console(&mut std::process::Command::new(blender))
                .args(["--background", "--factory-startup", "--disable-autoexec"])
                .arg(&source)
                .args(["--python-exit-code", "1", "--python"])
                .arg(base.join("export_scene.py"))
                .args(["--", "--out"])
                .arg(&folder)
                .output();
            if let Ok(output) = result
                && output.status.success()
            {
                let stdout = String::from_utf8_lossy(&output.stdout);
                let nodes = stdout
                    .lines()
                    .filter_map(|line| line.strip_prefix("RIM_APPROX "))
                    .collect::<Vec<_>>();
                if !nodes.is_empty() {
                    notes.push(
                        tr("Cycles used approximate shading for {nodes}.")
                            .replace("{nodes}", &nodes.join(", ")),
                    );
                }
            } else {
                let _ = std::fs::remove_file(folder.join("scene.rim"));
                tracing::warn!("Cycles conversion failed, using imported GLB meshes");
                notes.push(
                    tr("Cycles scene conversion failed. Using the model's preview materials.")
                        .to_owned(),
                );
            }
        }
        return Ok(out);
    }
    let stdout = String::from_utf8_lossy(&result.stdout);
    let stderr = String::from_utf8_lossy(&result.stderr);
    tracing::warn!("Blender ({}) failed: {stdout}\n{stderr}", result.status);
    let lines = stderr
        .lines()
        .rev()
        .chain(stdout.lines().rev())
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "Blender quit");
    let why = lines
        .clone()
        .find(|s| s.to_ascii_lowercase().contains("error"))
        .or_else(|| lines.into_iter().next())
        .unwrap_or_else(|| tr("No GLB was produced."));
    Err(format!(
        "{} {}",
        tr("Blender could not export the scene."),
        why.chars().take(360).collect::<String>()
    ))
}

pub fn open(resources: &Resources, path: PathBuf) {
    start(resources, path, None);
}

fn start(resources: &Resources, path: PathBuf, selected: Option<PathBuf>) {
    let Some(actions) = resources.get::<Actions>().cloned() else {
        return;
    };
    let Some(dir) = resources.get::<AppDirs>().map(|d| d.data.clone()) else {
        return;
    };
    let comp = common::session(resources).lock().active_comp.clone();
    std::thread::spawn(move || {
        let say = |text: &str| {
            actions.send(Invocation::with_params(
                bae_ui::action::ids::NOTICE,
                json!({"text":text}),
            ))
        };
        let mut notes = Vec::new();
        let file = if is_blend(&path) {
            say(tr("Converting in Blender…"));
            let config = dir.join(CHOICE);
            let required = saved_version(&path).unwrap_or_default();
            let exe = if let Some(chosen) = selected {
                if !blender::compatible(&chosen, required) {
                    say(tr("This Blender is older than the file."));
                    return;
                }
                if let Err(e) = std::fs::create_dir_all(&dir)
                    .and_then(|_| std::fs::write(&config, chosen.to_string_lossy().as_bytes()))
                {
                    tracing::warn!("Cannot save Blender preference: {e}");
                }
                chosen
            } else {
                let known = std::fs::read_to_string(config).ok();
                let Some(exe) = blender::find(known.as_deref().map(Path::new), required) else {
                    actions.send(Invocation::with_params(PICK, json!({"source":path})));
                    return;
                };
                exe
            };
            tracing::info!("Converting with {} (minimum {required:?})", exe.display());
            match convert(&path, &dir, &exe, &mut notes) {
                Ok(file) => file,
                Err(e) => {
                    tracing::warn!("Blender: {e}");
                    say(&e);
                    return;
                }
            }
        } else {
            path.clone()
        };
        let scene = if is_blend(&path) {
            let settings = file.with_extension("glb.json");
            let Ok(data) = std::fs::read(&settings).and_then(|b| {
                serde_json::from_slice::<serde_json::Value>(&b).map_err(std::io::Error::other)
            }) else {
                say(tr("Could not read the scene settings."));
                return;
            };
            let _ = std::fs::remove_file(settings);
            if let Some(rig) = data["rig"].as_array() {
                let mut skipped = Vec::new();
                let mut lights = false;
                for o in rig {
                    match o["kind"].as_str() {
                        Some("POINT" | "SPOT" | "SUN") => lights = true,
                        Some("PERSP") => (),
                        _ => skipped.push(o["name"].as_str().unwrap_or("?")),
                    }
                }
                if !skipped.is_empty() {
                    notes.push(
                        tr("Unsupported lights or cameras were skipped: {names}")
                            .replace("{names}", &skipped.join(", ")),
                    );
                }
                if lights {
                    notes.push(tr("Light power uses the original numbers as percentages. Brightness may differ.").to_owned());
                }
            }
            if let Some(step) = data["step"].as_u64().filter(|s| *s > 1) {
                notes.push(
                    tr("Long animation sampled every {n} frames.")
                        .replace("{n}", &step.to_string()),
                );
            }
            Some(data)
        } else {
            None
        };
        use bae_render::model::{ModelFile, State, UNIT_PIXELS, get_file};
        let model = match get_file(&ModelFile::from(file.as_path()), true) {
            State::Ready(model) => model,
            State::Failed(reason) => {
                tracing::warn!("Scene geometry: {reason}");
                say(&format!("{} {reason}", tr("Could not import model.")));
                return;
            }
            State::Loading => {
                say(tr("Could not import model."));
                return;
            }
        };
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
        let clips: Vec<_> = model
            .motion
            .iter()
            .flat_map(|m| &m.clips)
            .map(|c| (&c.name, c.seconds))
            .collect();
        let mut source = bae_motion::ImportFile {
            path: file.to_string_lossy().into_owned(),
            name,
            markers: Vec::new(),
            folder: None,
            attrs: [
                ("kind".into(), bae_model::Value::Enum("model".into())),
                ("width".into(), bae_model::Value::Int(1000)),
                ("height".into(), bae_model::Value::Int(1000)),
                (
                    bae_model::asset::MODEL_CLIPS.into(),
                    bae_model::Value::String(json!(clips).to_string()),
                ),
            ]
            .into(),
        };
        let package = file.parent().is_some_and(|p| {
            p.join("scene.rim")
                .metadata()
                .is_ok_and(|m| m.is_file() && m.len() > 0)
        });
        let comp = if package {
            // A complete evaluated scene has its own lights and camera. Keep
            // the active composition intact and open this one separately.
            source
                .attrs
                .insert("cycles:package".into(), bae_model::Value::Bool(true));
            None
        } else {
            comp
        };
        let params = json!({"comp":comp,"file":source,"scene":scene,"centre":model.centre,"size":model.size,"unit_pixels":UNIT_PIXELS});
        actions.send(Invocation::with_params("item.import_scene", params));
        if !notes.is_empty() {
            tracing::info!("Scene import: {}", notes.join(" "));
            say(&notes.join(" "));
        }
    });
}

//! Temporary, not for the repository: exports one 4K sequence again and again
//! on one thread with one renderer, as the render queue does, and prints the
//! memory after each. `busy_growth <dir> <frames> <runs> <ext> <format>`;
//! `POOL=1` drains an autorelease pool after each export.
use std::path::PathBuf;

use bae_model::{FrameRate, Project, Time};
use bae_render::export::{ExportFormat, ExportJob, ExportSettings, export_frames};
use bae_render::{RenderRequest, Renderer, RendererConfig};

#[link(name = "objc")]
unsafe extern "C" {
    fn objc_autoreleasePoolPush() -> *mut std::ffi::c_void;
    fn objc_autoreleasePoolPop(pool: *mut std::ffi::c_void);
}

fn footprint() -> String {
    let id = std::process::id().to_string();
    let out = std::process::Command::new("/usr/bin/footprint")
        .args(["-p", &id])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let total = text
        .lines()
        .find_map(|l| l.split("Footprint: ").nth(1))
        .unwrap_or("?");
    let surfaces = text
        .lines()
        .find(|l| l.trim_end().ends_with(" IOSurface"))
        .unwrap_or("");
    let rss = std::process::Command::new("/bin/ps")
        .args(["-o", "rss=", "-p", &id])
        .output()
        .unwrap();
    let rss: f64 = String::from_utf8_lossy(&rss.stdout)
        .trim()
        .parse()
        .unwrap_or(0.);
    format!(
        "footprint {}, rss {:.0} MB, IOSurface {}",
        total.split("  ").next().unwrap(),
        rss / 1024.,
        surfaces
            .split_whitespace()
            .take(2)
            .collect::<Vec<_>>()
            .join(" ")
    )
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    std::thread::spawn(move || {
        let dir = PathBuf::from(&args[1]);
        let frames: i64 = args[2].parse().unwrap();
        let runs: usize = args[3].parse().unwrap();
        let ext = &args[4];
        let format = match args[5].as_str() {
            "h264" => ExportFormat::H264,
            "prores" => ExportFormat::ProRes422,
            "png" => ExportFormat::Png,
            _ => panic!("format"),
        };
        let pool = std::env::var_os("POOL").is_some();
        let rate = FrameRate::FPS_30;
        let gpu = bae_gpu::GpuContext::new_headless(Default::default()).unwrap();
        let project = Project::open(&dir.join(format!("{ext}.bae"))).unwrap();
        let comp = bae_model::PrimPath::new("/comps/main").unwrap();
        let times: Vec<(Option<i64>, Time)> = (0..frames)
            .map(|f| (Some(f), rate.frame_to_time(f)))
            .collect();
        let mut renderer = Renderer::with_config(
            gpu,
            RendererConfig {
                frame_cache_bytes: 0,
                batch: true,
                ..RendererConfig::default()
            },
        );
        let mut evaluator = bae_render::AnimEvaluator::new(None);
        println!("start: {}", footprint());
        for run in 0..runs {
            // SAFETY: popped below on this thread, in order.
            let token = pool.then(|| unsafe { objc_autoreleasePoolPush() });
            let name = match format {
                ExportFormat::ProRes422 => "growth.mov".to_owned(),
                ExportFormat::Png => "growth_####.png".to_owned(),
                _ => "growth.mp4".to_owned(),
            };
            let mut settings = ExportSettings::new(format, dir.join(name));
            settings.segment_bytes = std::env::var("SEG").ok().map(|s| s.parse().unwrap());
            export_frames(
                &mut renderer,
                &mut evaluator,
                &ExportJob {
                    stage: &project.stage,
                    comp: &comp,
                    times: &times,
                    rate,
                    request: &RenderRequest::default(),
                    settings: &settings,
                    encoders: None,
                    preview: None,
                },
                None,
                &mut |_| {},
            )
            .unwrap();
            if let Some(token) = token {
                // SAFETY: pushed above.
                unsafe { objc_autoreleasePoolPop(token) };
            }
            std::thread::sleep(std::time::Duration::from_millis(700));
            println!("after {}: {}", run + 1, footprint());
        }
        drop(renderer);
        std::thread::sleep(std::time::Duration::from_secs(1));
        println!("renderer gone: {}", footprint());
    })
    .join()
    .unwrap();
    std::thread::sleep(std::time::Duration::from_secs(1));
    println!("thread gone: {}", footprint());
}

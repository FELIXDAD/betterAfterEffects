//! Render transparent camera samples from the same material table used by
//! the viewport. Inputs are local paths: model, palette, camera CSV, output,
//! optional JSON map (file names to palette names), optional Y rotation.
use anyhow::{Context, Result, ensure};
use bae_gpu::{GpuContext, GpuContextDescriptor};
use bae_model::{FrameRate, PrimPath, Time};
use bae_render::{
    LayerContent, ModelRef, OutputAlpha, RenderComp, RenderLayer, RenderRequest, Renderer,
    camera::{Camera, OrthoView, Projection},
    light::{Falloff, Light, LightKind},
    model::{self, ModelFile},
    png_out::write_rgba8,
    toon::Palette,
};
use glam::{DMat4, DVec3};
use serde_json::Value as Json;
use std::{fs, path::PathBuf, sync::Arc};

fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1).map(PathBuf::from);
    let path = args.next().context("model")?;
    let mut palette: Json = serde_json::from_slice(&fs::read(args.next().context("palette")?)?)?;
    let csv = fs::read_to_string(args.next().context("camera samples")?)?;
    let output = args.next().context("output directory")?;
    if let Some(map) = args.next() {
        let mapping: Json = serde_json::from_slice(&fs::read(map)?)?;
        let original = palette.clone();
        for (name, slot) in mapping.as_object().context("expected a material mapping")? {
            let key = slot.as_str().context("expected palette entry")?;
            palette[name] = original
                .get(key)
                .with_context(|| format!("unknown palette entry {key}"))?
                .clone();
        }
    }
    let yaw = args
        .next()
        .map(|x| x.to_string_lossy().parse::<f64>())
        .transpose()?
        .unwrap_or_default();
    let turn = DMat4::from_rotation_y(yaw.to_radians());
    let file = ModelFile::from(path.as_path());
    let loaded = match model::get_file(&file, true) {
        model::State::Ready(m) => m,
        model::State::Failed(msg) => anyhow::bail!("model: {msg}"),
        model::State::Loading => anyhow::bail!("model still loading"),
    };
    let [lo, hi] = loaded.bounds().map(|v| DVec3::from_array(v.map(f64::from)));
    let size = turn.transform_vector3(hi - lo).abs();
    ensure!(
        size.x > 0. && size.y > 0. && loaded.size > 0.,
        "empty bounds"
    );
    let mm = 4572. / (size.x * f64::from(loaded.size));
    let offset = DVec3::new(0., -size.y * mm * f64::from(loaded.size) / 2., 0.);
    let origin = DVec3::from_array(loaded.centre.map(|x| f64::from(x) * model::UNIT_PIXELS));
    let matrix = DMat4::from_translation(offset)
        * turn
        * DMat4::from_scale(DVec3::splat(mm / model::UNIT_PIXELS))
        * DMat4::from_translation(-origin);
    let mut comp = RenderComp::new(PrimPath::new("/comps/views")?, 1920, 1080);
    comp.frame_rate = FrameRate::new(60, 1);
    let mut layer = RenderLayer::new(
        PrimPath::new("/comps/views/layers/model")?,
        LayerContent::Model(ModelRef {
            file: Some(file),
            asset: PrimPath::new("/assets/model")?,
            playing: None,
        }),
    );
    layer.matrix_3d = Some(matrix);
    comp.layers.push(layer);
    let aim = |point, eye, zoom| {
        Camera::from_transform(
            DMat4::IDENTITY,
            eye,
            Some(point),
            DVec3::ZERO,
            DVec3::ZERO,
            zoom,
        )
    };
    comp.lights.push(Light {
        world: aim(DVec3::ZERO, DVec3::new(-200., -800., -500.), 1.).world,
        kind: LightKind::Parallel,
        point_of_interest: DVec3::ZERO,
        color: [1.; 3],
        intensity: 100.,
        cone_angle: 90.,
        cone_feather: 0.,
        falloff: Falloff::None,
        radius: 0.,
        falloff_distance: 0.,
        casts_shadows: false,
        shadow_darkness: 100.,
        shadow_diffusion: 0.,
        scope_below: None,
        environment: None,
    });
    let text = palette.to_string();
    let gpu = GpuContext::new_headless(GpuContextDescriptor::default())?;
    let mut render = Renderer::new(gpu);
    fs::create_dir_all(&output)?;
    for frame in [270, 330, 480, 534] {
        let row = csv
            .lines()
            .skip(1)
            .find(|line| line.split(',').next() == Some(&frame.to_string()))
            .context("missing sample")?;
        let cells: Vec<_> = row.split(',').collect();
        ensure!(cells.len() >= 11, "incomplete camera data");
        let v = |index: usize| cells[index].trim().parse::<f64>();
        let target = DVec3::new(0., -v(5)?, 0.);
        comp.camera = Some(if !cells[10].trim().is_empty() {
            let mut view = Camera::orthographic(OrthoView::Front, target, 1.);
            view.projection = Projection::Orthographic {
                scale: 1920. / v(10)?,
            };
            view
        } else {
            aim(
                target,
                DVec3::new(v(6)?, -v(7)?, -v(8)?),
                v(9)? * 1920. / 36.,
            )
        });
        comp.time = Time::from_seconds(f64::from(frame) / 60.);
        comp.layers[0].toon = Some(Arc::new(
            Palette::parse(&text, f64::from(frame)).context("invalid palette")?,
        ));
        let result = render.render_frame(&comp, &RenderRequest::full())?;
        ensure!(
            !result.incomplete && result.warnings.is_empty(),
            "incomplete: {:?}",
            result.warnings
        );
        let image = render.read_rgba8(&result, OutputAlpha::Straight)?;
        let mut bounds = [1920, 1080, 0, 0];
        let mut count = 0;
        for (i, pixel) in image.data.chunks_exact(4).enumerate() {
            if pixel[3] == 0 {
                continue;
            }
            let (x, y) = (i % 1920, i / 1920);
            bounds = [
                bounds[0].min(x),
                bounds[1].min(y),
                bounds[2].max(x),
                bounds[3].max(y),
            ];
            count += 1;
        }
        ensure!(count > 1000 && count < 1920 * 1080, "missing silhouette");
        let out = output.join(format!("cel_{frame}.png"));
        ensure!(!out.exists(), "output already exists");
        write_rgba8(&out, &image)?;
        println!("Frame {frame}, coverage {count}, bounds {bounds:?}");
    }
    Ok(())
}

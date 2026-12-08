use super::*;

#[test]
fn point_defaults_follow_source_size_on_apply_and_reset() {
    assert_reference_points(&[
        ("ADBE Mirror", 1, [31., 6.5]),
        ("CC Power Pin", 3, [31., 0.]),
        ("ADBE Magnify", 1, [15.5, 6.5]),
        ("ADBE Corner Pin", 4, [31., 13.]),
        ("ADBE Geometry2", 2, [15.5, 6.5]),
        ("ADBE Geometry", 1, [15.5, 6.5]),
        ("ADBE Geometry", 2, [15.5, 6.5]),
    ]);
}

use bae_render::Resolution::{Full, Half, Quarter, Third};
use glam::{DMat2, DVec2, dvec2};

struct Ink {
    mass: f64,
    centre: DVec2,
    edges: [u32; 2],
    image: bae_gpu::transfer::ImageData,
    step: u32,
}

// Alternate preview sizes on the same renderer after each edit. The black
// shadow is invisible in premultiplied red, so only the white glyphs contribute.
fn glyph_ink(fx: &mut Fx, comp: &PrimPath) -> [Ink; 5] {
    let rc = fx
        .eval
        .evaluate(&fx.stage, comp, Time::from_seconds(1.5))
        .unwrap();
    let renderer = fx.renderer.as_mut().unwrap();
    [Full, Third, Half, Quarter, Third].map(|resolution| {
        let frame = renderer
            .render_frame(
                &rc,
                &RenderRequest {
                    resolution,
                    purpose: bae_render::RenderPurpose::Preview,
                    ..RenderRequest::full()
                },
            )
            .unwrap();
        let img = renderer
            .read_rgba8(&frame, OutputAlpha::Premultiplied)
            .unwrap();
        let mut mass = 0.;
        let mut moment = DVec2::ZERO;
        let mut edges = [img.width, 0];
        for y in 0..img.height {
            for x in 0..img.width {
                let red = img.pixel(x, y)[0];
                let weight = f64::from(red) / 255.;
                mass += weight;
                moment += (dvec2(f64::from(x), f64::from(y)) + 0.5) * weight;
                if red >= 128 {
                    edges = [edges[0].min(x), edges[1].max(x)];
                }
            }
        }
        assert!(mass > 25., "{resolution:?}: no glyphs");
        Ink {
            mass,
            centre: moment * f64::from(resolution.factor()) / mass,
            edges,
            image: img,
            step: resolution.factor(),
        }
    })
}

#[test]
fn parented_text_keeps_its_extent_and_transform_pivot_across_preview_sizes() {
    let mut fx = Fx::new();
    let Some(renderer) = fx.renderer.as_mut() else {
        return;
    };
    if renderer.gpu().adapter_info().device_type == bae_gpu::wgpu::DeviceType::Cpu {
        return; // Vello requires a hardware adapter on Windows.
    }
    renderer
        .providers_mut()
        .register(bae_text::render::TextProvider::shared());
    let out = fx.run("comp.create", json!({"width":401, "height":247, "fps":30}));
    let comp = p(out["path"].as_str().unwrap());
    let out = fx.run("layer.create", json!({"comp":comp, "kind":"null"}));
    let parent = p(out["path"].as_str().unwrap());
    let out = fx.run(
        "text.create",
        json!({"comp":comp, "text":"HM", "font":"Arial-BoldMT",
        "font_size":51., "position":[-18.5, 9.25], "fill_color":[1.,1.,1.,1.]}),
    );
    let text = p(out["path"].as_str().unwrap());
    fx.run(
        "layer.set_parent",
        json!({"layers":[text], "parent":parent, "keep_transform":false}),
    );
    for (attr, value) in [
        ("transform:anchor_point", [-27.25, -21.5, 0.]),
        ("transform:position", [49.5, 113.25, 0.]),
    ] {
        fx.run(
            "attr.set",
            json!({"path":parent, "attr":attr, "value":{"type":"vec3", "value":value}}),
        );
    }
    let shadow = fx.apply(&text, "ADBE Drop Shadow");
    fx.param(&shadow, 2, json!({"type":"float", "value":255.}));
    fx.param(&shadow, 4, json!({"type":"float", "value":21.}));
    let transform = fx.apply(&text, "ADBE Geometry2");
    let anchor = dvec2(130.5, 131.25);
    let position = dvec2(150.5, 139.25);
    for parent_scale in [200., 100.] {
        fx.run(
            "attr.set",
            json!({"path":parent,"attr":"transform:scale",
            "value":{"type":"vec3","value":[parent_scale,parent_scale,100.]}}),
        );
        fx.param(&transform, 3, json!({"type":"float","value":100.}));
        fx.param(&transform, 7, json!({"type":"float","value":0.}));
        fx.run(
            "effect.set_enabled",
            json!({"effects":[shadow,transform], "enabled":false}),
        );
        let clean = glyph_ink(&mut fx, &comp);
        for (show_shadow, show_transform) in [(true, false), (false, true), (true, true)] {
            for (effect, enabled) in [(&shadow, show_shadow), (&transform, show_transform)] {
                fx.run(
                    "effect.set_enabled",
                    json!({"effects":[effect],"enabled":enabled}),
                );
            }
            for (ink, reference) in glyph_ink(&mut fx, &comp).iter().zip(&clean) {
                // AE 26's hard black shadow is the native glyph alpha shifted
                // 14, 7, 4 or 3 texels on both axes. The white foreground on
                // black keeps exactly its original edge coverage.
                let offset = 14 / ink.step;
                for y in 0..ink.image.height {
                    for x in 0..ink.image.width {
                        let foreground = reference.image.pixel(x, y)[3];
                        let shadow = if show_shadow && x >= offset && y >= offset {
                            reference.image.pixel(x - offset, y - offset)[3]
                        } else {
                            0
                        };
                        let expected = foreground
                            + ((u32::from(255 - foreground) * u32::from(shadow) + 127) / 255) as u8;
                        let pixel = ink.image.pixel(x, y);
                        assert!(
                            pixel[0].abs_diff(foreground) <= 2 && pixel[3].abs_diff(expected) <= 2,
                            "step {} at ({x},{y}): {pixel:?}, expected [{foreground}, {expected}]",
                            ink.step
                        );
                    }
                }
                assert!(
                    ink.edges
                        .into_iter()
                        .zip(reference.edges)
                        .all(|(a, b)| a.abs_diff(b) <= 1),
                    "glyph extent {:?}, clean {:?}",
                    ink.edges,
                    reference.edges
                );
                assert!(ink.centre.distance(reference.centre) < 1.);
                assert!((ink.mass / reference.mass - 1.).abs() < 0.025);
            }
        }
        fx.param(&transform, 3, json!({"type":"float","value":112.}));
        fx.param(&transform, 7, json!({"type":"float","value":6.}));
        for authored in [true, false] {
            let comp_centre = dvec2(401., 247.) / 2.;
            let (a, b) = if authored {
                fx.param(
                    &transform,
                    1,
                    json!({"type":"vec2","value":anchor.to_array()}),
                );
                fx.param(
                    &transform,
                    2,
                    json!({"type":"vec2","value":position.to_array()}),
                );
                (anchor, position)
            } else {
                // AEP omits unchanged effect controls.
                for attr in ["param:0001", "param:0002"] {
                    fx.run("attr.clear", json!({"path":transform,"attr":attr}));
                }
                (comp_centre, comp_centre)
            };
            for (ink, reference) in glyph_ink(&mut fx, &comp).iter().zip(&clean) {
                let expected =
                    b + DMat2::from_angle(6f64.to_radians()) * (reference.centre - a) * 1.12;
                assert!(
                    ink.centre.distance(expected) < 1.,
                    "centre {}, expected {expected}",
                    ink.centre
                );
                assert!((ink.mass / (reference.mass * 1.12f64.powi(2)) - 1.).abs() < 0.025);
            }
        }
    }
}

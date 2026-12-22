//! The Paint effect: brush strokes are painted on the layer, newest on top,
//! and an Eraser stroke removes what is under it.

use bae_model::{BezierPath, PrimPath, Value};
use bae_render::paint::{Erase, PAINT_EFFECT, STROKES_PARAM, Stroke, Tool, pack};
use bae_render::{
    LayerContent, OutputAlpha, RenderComp, RenderEffect, RenderLayer, RenderRequest, Renderer,
};
use glam::DVec2;

fn path(s: &str) -> PrimPath {
    PrimPath::new(s).unwrap()
}

fn stroke(tool: Tool, from: DVec2, to: DVec2, color: [f32; 4]) -> Stroke {
    Stroke {
        tool,
        path: BezierPath {
            vertices: vec![from.to_array(), to.to_array()],
            in_tangents: vec![[0.0; 2]; 2],
            out_tangents: vec![[0.0; 2]; 2],
            ..Default::default()
        },
        color,
        diameter: 8.0,
        ..Default::default()
    }
}

/// RGBA8 of a 32 × 32 white solid with `strokes` painted on it.
fn paint(strokes: &[Stroke]) -> Option<Vec<u8>> {
    paint_on([1.0; 4], strokes)
}

/// The same on a solid of `color`.
fn paint_on(color: [f32; 4], strokes: &[Stroke]) -> Option<Vec<u8>> {
    let mut renderer = Renderer::new(bae_gpu::testing::shared_context()?);
    bae_effects::register(
        &mut bae_model::EffectRegistry::new(),
        renderer.effects_mut(),
    );
    let mut comp = RenderComp::new(path("/comps/main"), 32, 32);
    let mut layer = RenderLayer::new(
        path("/comps/main/layers/solid"),
        LayerContent::Solid {
            color,
            width: 32,
            height: 32,
        },
    );
    layer.effects = vec![RenderEffect {
        path: path("/comps/main/layers/solid/effects/Paint"),
        enabled: true,
        effect: PAINT_EFFECT.into(),
        params: vec![(1, Value::Bool(false)), (STROKES_PARAM, pack(strokes))],
    }];
    comp.layers.push(layer);
    let frame = renderer
        .render_frame(&comp, &RenderRequest::default())
        .ok()?;
    Some(
        renderer
            .read_rgba8(&frame, OutputAlpha::Premultiplied)
            .ok()?
            .data,
    )
}

fn at(px: &[u8], x: usize, y: usize) -> [u8; 4] {
    let i = (y * 32 + x) * 4;
    [px[i], px[i + 1], px[i + 2], px[i + 3]]
}

#[test]
fn brush_strokes_paint_and_the_eraser_removes() {
    let red = stroke(
        Tool::Brush,
        DVec2::new(4.0, 16.0),
        DVec2::new(28.0, 16.0),
        [1.0, 0.0, 0.0, 1.0],
    );
    let Some(px) = paint(std::slice::from_ref(&red)) else {
        return;
    };
    assert_eq!(at(&px, 16, 16), [255, 0, 0, 255], "on the stroke");
    assert_eq!(at(&px, 16, 4), [255, 255, 255, 255], "away from it");
    // A blue stroke across it is on top; an eraser stroke clears the layer.
    let blue = stroke(
        Tool::Brush,
        DVec2::new(16.0, 4.0),
        DVec2::new(16.0, 28.0),
        [0.0, 0.0, 1.0, 1.0],
    );
    let eraser = stroke(
        Tool::Eraser,
        DVec2::new(4.0, 26.0),
        DVec2::new(28.0, 26.0),
        [1.0; 4],
    );
    let px = paint(&[red, blue, eraser]).unwrap();
    assert_eq!(at(&px, 16, 16), [0, 0, 255, 255], "newest on top");
    assert_eq!(at(&px, 8, 26)[3], 0, "erased");
}

/// The Clone Stamp paints what is at its offset; the Eraser's Paint Only
/// brings the layer back, Last Stroke Only the image before the last stroke.
#[test]
fn clone_stamp_and_the_eraser_modes() {
    let red = [1.0, 0.0, 0.0, 1.0];
    let blue = [0.0, 0.0, 1.0, 1.0];
    let line = |tool, y: f64, color| stroke(tool, DVec2::new(4.0, y), DVec2::new(28.0, y), color);
    let down = |erase| Stroke {
        erase,
        ..stroke(
            Tool::Eraser,
            DVec2::new(16.0, 4.0),
            DVec2::new(16.0, 28.0),
            [0.0; 4],
        )
    };
    // Red at y = 8, cloned 16 px down.
    let mut clone = line(Tool::Clone, 24.0, [0.0; 4]);
    clone.clone_offset = DVec2::new(0.0, -16.0);
    let Some(px) = paint(&[line(Tool::Brush, 8.0, red), clone]) else {
        assert!(bae_gpu::testing::shared_context().is_none(), "rendered");
        return;
    };
    assert_eq!(at(&px, 16, 24), [255, 0, 0, 255], "cloned red");
    assert_eq!(at(&px, 16, 16), [255, 255, 255, 255], "white between");
    // Paint Only: the white layer comes back under the red stroke.
    let px = paint(&[line(Tool::Brush, 16.0, red), down(Erase::PaintOnly)]).unwrap();
    assert_eq!(at(&px, 16, 16), [255, 255, 255, 255]);
    // Last Stroke Only: blue over red, erased back to red.
    let px = paint(&[
        line(Tool::Brush, 16.0, red),
        line(Tool::Brush, 16.0, blue),
        down(Erase::LastStroke),
    ])
    .unwrap();
    assert_eq!(at(&px, 16, 16), [255, 0, 0, 255]);
    assert_eq!(at(&px, 8, 16), [0, 0, 255, 255], "blue elsewhere");
}

/// What After Effects 26.2.1 gives for the same strokes on the same blue
/// solid (8 bits per channel, premultiplied), read in the middle of the
/// stroke.
#[test]
fn strokes_mix_as_in_ae() {
    let blue = [0.2, 0.4, 0.8, 1.0];
    let orange = [0.8, 0.4, 0.2, 1.0];
    let white = [1.0; 4];
    let black = [0.0, 0.0, 0.0, 1.0];
    let mode = |name: &str| {
        let modes = bae_model::schema::BLEND_MODES;
        modes.iter().position(|m| *m == name).unwrap()
    };
    let line = |color| {
        let (a, b) = (DVec2::new(-20.0, 16.0), DVec2::new(52.0, 16.0));
        stroke(Tool::Brush, a, b, color)
    };
    let half = |s: Stroke| Stroke { opacity: 0.5, ..s };
    let of = |channels, name: &str, color| Stroke {
        channels,
        mode: mode(name),
        diameter: 20.0,
        ..line(color)
    };
    let cases = [
        ("rgb", of(1, "normal", orange), [204, 102, 51, 255]),
        ("alpha, white", of(2, "normal", white), [51, 102, 204, 255]),
        ("alpha, black", of(2, "normal", black), [0, 0, 0, 0]),
        ("alpha, orange", of(2, "normal", orange), [25, 51, 102, 127]),
        (
            "alpha, black, half",
            half(of(2, "normal", black)),
            [25, 51, 102, 127],
        ),
        ("multiply", of(0, "multiply", orange), [41, 41, 41, 255]),
        (
            "rgb, multiply",
            of(1, "multiply", orange),
            [41, 41, 41, 255],
        ),
        ("erase mode, white", of(0, "silhouette_luma", white), [0; 4]),
        (
            "erase mode, orange",
            of(0, "silhouette_luma", orange),
            [26, 51, 102, 128],
        ),
        // Paint builds up where dabs overlap, to the opacity.
        (
            "flow",
            Stroke {
                flow: 0.5,
                diameter: 40.0,
                ..line(white)
            },
            [242, 245, 251, 255],
        ),
        (
            "flow and opacity",
            half(Stroke {
                flow: 0.5,
                diameter: 40.0,
                ..line(white)
            }),
            [146, 173, 228, 255],
        ),
    ];
    for (name, stroke, want) in cases {
        let Some(px) = paint_on(blue, &[stroke]) else {
            assert!(bae_gpu::testing::shared_context().is_none(), "{name}");
            return;
        };
        let got = at(&px, 16, 16);
        let far = got.iter().zip(want).any(|(g, w)| g.abs_diff(w) > 2);
        assert!(!far, "{name}: {got:?}, AE {want:?}");
    }
}

/// A soft dab reaches past its diameter, a flat one follows its angle, and
/// the stroke's transform takes the brush with it (AE 26.2.1).
#[test]
fn the_brush_has_ae_shape() {
    let dot = |more: Stroke| {
        let c = DVec2::new(16.0, 16.0);
        let path = stroke(Tool::Brush, c, c, [1.0; 4]).path;
        paint_on([0.0, 0.0, 0.0, 1.0], &[Stroke { path, ..more }])
    };
    let soft = Stroke {
        diameter: 20.0,
        hardness: 0.0,
        ..Default::default()
    };
    let Some(px) = dot(soft) else {
        assert!(bae_gpu::testing::shared_context().is_none(), "rendered");
        return;
    };
    // 0.5 to 13.5 px from the middle, as AE's 20 px brush at hardness 0.
    for (x, want) in [(16, 252), (19, 191), (21, 128), (24, 49), (27, 13)] {
        let got = at(&px, x, 16)[0];
        assert!(got.abs_diff(want) <= 6, "{x}: {got}, AE {want}");
    }
    let flat = Stroke {
        diameter: 20.0,
        roundness: 0.3,
        angle: 90.0,
        ..Default::default()
    };
    let px = dot(flat.clone()).unwrap();
    assert_eq!(at(&px, 16, 8)[0], 255, "upright");
    assert_eq!(at(&px, 8, 16)[0], 0);
    // Turned back and doubled along x by the stroke's transform.
    let place = DVec2::new(16.0, 16.0);
    let turned = Stroke {
        transform: glam::DAffine2::from_scale_angle_translation(
            DVec2::new(1.0, 2.0),
            90f64.to_radians(),
            place,
        ) * glam::DAffine2::from_translation(-place),
        ..Stroke {
            diameter: 14.0,
            ..flat
        }
    };
    let px = dot(turned).unwrap();
    assert_eq!(at(&px, 8, 16)[0], 255, "flat and long");
    assert_eq!(at(&px, 16, 8)[0], 0);
}

/// The Clone Stamp reads another layer of the comp (its Source).
#[test]
fn clone_stamp_reads_another_layer() {
    let Some(ctx) = bae_gpu::testing::shared_context() else {
        return;
    };
    let mut renderer = Renderer::new(ctx);
    bae_effects::register(
        &mut bae_model::EffectRegistry::new(),
        renderer.effects_mut(),
    );
    let mut comp = RenderComp::new(path("/comps/clone"), 32, 32);
    let solid = |name: &str, color: [f32; 4]| {
        RenderLayer::new(
            path(&format!("/comps/clone/layers/{name}")),
            LayerContent::Solid {
                color,
                width: 32,
                height: 32,
            },
        )
    };
    let source = path("/comps/clone/layers/red");
    let mut clone = stroke(
        Tool::Clone,
        DVec2::new(4.0, 16.0),
        DVec2::new(28.0, 16.0),
        [0.0; 4],
    );
    clone.clone_source = Some(source.clone());
    let strokes = [clone];
    let mut white = solid("white", [1.0; 4]);
    let mut params = vec![(1, Value::Bool(false)), (STROKES_PARAM, pack(&strokes))];
    params.extend(bae_render::paint::source_params(&strokes));
    white.effects = vec![RenderEffect {
        path: path("/comps/clone/layers/white/effects/Paint"),
        enabled: true,
        effect: PAINT_EFFECT.into(),
        params,
    }];
    // White on top, the red source below it.
    comp.layers.push(white);
    comp.layers.push(solid("red", [1.0, 0.0, 0.0, 1.0]));
    let frame = renderer
        .render_frame(&comp, &RenderRequest::default())
        .expect("rendered");
    let px = renderer
        .read_rgba8(&frame, OutputAlpha::Premultiplied)
        .expect("read")
        .data;
    assert_eq!(
        at(&px, 16, 16),
        [255, 0, 0, 255],
        "red cloned from the layer below"
    );
    assert_eq!(at(&px, 16, 4), [255, 255, 255, 255], "white elsewhere");
}

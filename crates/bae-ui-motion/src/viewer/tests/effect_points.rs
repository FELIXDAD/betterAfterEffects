//! Effect point crosshairs.

use super::*;

#[test]
fn effect_point_crosshairs_drag_with_the_selection_tool() {
    let mut h = H::new();
    let mut app = bae_app::AppBuilder::new();
    app.add_module(bae_effects::EffectsModule);
    let mut app = app.build();
    let registries = crate::effects::EffectRegistries {
        defs: app.registry::<bae_model::EffectDef>(),
        infos: app.registry::<bae_effects::EffectInfo>(),
    };
    bae_motion::effect::register_effect_commands(&mut h.reg, registries.defs.clone());
    h.resources.insert(registries);
    let solid = h.layer("solid");
    h.select(&[&solid]);
    let out = h.run(
        "effect.apply",
        json!({"layers": [solid], "match_name": "ADBE Ramp"}),
    );
    let fx = path(&out["effects"][0]);
    let start = bae_model::effect::param_attr(1);
    h.run(
        "attr.set",
        json!({"path": fx, "attr": start, "value": {"type": "vec2", "value": [100.0, 50.0]}}),
    );
    let position = h.value(&solid, "transform:position");
    // Only selected effects show (and drag) their points.
    h.session().lock().selected_effects = vec![fx.clone()];
    h.frame(Vec::new(), Modifiers::NONE);
    h.tools().lock().set(Tool::Selection);
    h.drag_to((100.0, 50.0), (200.0, 80.0), Modifiers::NONE);
    let r = h.release((200.0, 80.0), Modifiers::NONE);
    assert_eq!(r.invocations.len(), 1, "one undo step");
    h.apply(&r);
    assert!(close(vec2v(h.value(&fx, &start)), [200.0, 80.0]));
    assert_eq!(
        h.value(&solid, "transform:position"),
        position,
        "the layer stays"
    );
    h.stage.undo(&h.author).unwrap();
    assert!(close(vec2v(h.value(&fx, &start)), [100.0, 50.0]));
    // View Options ▸ Effect Controls off: no crosshair to grab.
    h.session().lock().layer_controls.effect_controls = false;
    h.frame(Vec::new(), Modifiers::NONE);
    h.drag_to((100.0, 50.0), (200.0, 80.0), Modifiers::NONE);
    let r = h.release((200.0, 80.0), Modifiers::NONE);
    h.apply(&r);
    assert!(close(vec2v(h.value(&fx, &start)), [100.0, 50.0]));
}

/// A 3D layer turned away from the camera: the crosshair is where the camera
/// shows the point, and dragging it puts the point under the pointer. So are the
/// handles of AE plug-ins, which get the way there as a matrix.
#[test]
fn points_of_a_3d_layer_are_seen_through_the_camera() {
    use crate::viewer::effect_points::in_comp;
    use crate::viewer::plugin_handles::{Panel, over, seen};
    use bae_anim::glam::{DVec2, DVec3};
    let mut h = H::new();
    let mut app = bae_app::AppBuilder::new();
    app.add_module(bae_effects::EffectsModule);
    let mut app = app.build();
    let registries = crate::effects::EffectRegistries {
        defs: app.registry::<bae_model::EffectDef>(),
        infos: app.registry::<bae_effects::EffectInfo>(),
    };
    bae_motion::effect::register_effect_commands(&mut h.reg, registries.defs.clone());
    h.resources.insert(registries);
    let solid = h.layer("solid");
    for (attr, value) in [
        ("three_d", Value::Bool(true)),
        ("transform:rotation_y", Value::Float(50.0)),
    ] {
        h.run(
            "attr.set",
            json!({"path": solid, "attr": attr, "value": value}),
        );
    }
    h.select(&[&solid]);
    let out = h.run(
        "effect.apply",
        json!({"layers": [solid], "match_name": "ADBE Ramp"}),
    );
    let fx = path(&out["effects"][0]);
    let start = bae_model::effect::param_attr(1);
    h.run(
        "attr.set",
        json!({"path": fx, "attr": start, "value": {"type": "vec2", "value": [40.0, 50.0]}}),
    );
    h.session().lock().selected_effects = vec![fx.clone()];
    h.frame(Vec::new(), Modifiers::NONE);
    h.tools().lock().set(Tool::Selection);
    h.frame(Vec::new(), Modifiers::NONE);
    let (view, comp) = (h.viewer.last_view.unwrap(), h.viewer.last_comp.clone());
    let comp = comp.unwrap();
    let layer = comp.layers.iter().find(|l| l.path == solid).unwrap();
    let at = |x, y| in_comp(layer, &view, DVec3::new(x, y, 0.0)).unwrap();
    let flat = layer
        .effect_to_comp()
        .transform_point3(DVec3::new(40.0, 50.0, 0.0));
    assert!(
        (at(40.0, 50.0) - flat.truncate()).length() > 8.0,
        "the camera moves it"
    );

    let m = seen(layer, &view).unwrap();
    for (x, y) in [(0.0, 0.0), (10.0, 20.0), (150.0, 40.0), (190.0, 90.0)] {
        let [a, b, w] = [0, 1, 2].map(|i| x * m[0][i] + y * m[1][i] + m[2][i]);
        let off = (DVec2::new(a / w, b / w) - at(x, y)).length();
        assert!(off < 1e-6, "{x} {y}: {off}");
    }
    // In the Layer panel they are on the layer as it is.
    let (one, min) = crate::layer_panel::isolated(&comp, &solid, usize::MAX, true).unwrap();
    let flat = crate::render::View {
        camera: None,
        ..view
    };
    let corner = egui::vec2(0.5, 0.25);
    let on = over(&one, &one.layers[0], &flat, Panel::Layer(&comp), corner).unwrap();
    assert_eq!(on.to_comp, m, "the composition has it where it is");
    let [a, b, c, d, e, f] = on.to_frame;
    let there = pos2(
        (40.0 * a + 50.0 * c + e) as f32,
        (40.0 * b + 50.0 * d + f) as f32,
    );
    let shown = flat.to_screen(DVec2::new(40.0, 50.0) - min) - flat.origin + corner;
    assert!((there.to_vec2() - shown).length() < 1e-3);

    let (from, to) = (at(40.0, 50.0), at(90.0, 70.0));
    h.drag_to((from.x, from.y), (to.x, to.y), Modifiers::NONE);
    let r = h.release((to.x, to.y), Modifiers::NONE);
    h.apply(&r);
    let [x, y] = vec2v(h.value(&fx, &start));
    assert!((x - 90.0).abs() < 0.5 && (y - 70.0).abs() < 0.5, "{x} {y}");
}

/// Where AE 26.2.1 says the points of layers are, asked by a plug-in in the
/// Composition and in the Layer panel (`layer_to_comp`): a solid of 400 by 300,
/// turned by 50 degrees, in the middle of 640 by 360; and one of 402 by 300 further
/// away at 500, 100, 200.
#[test]
fn handles_are_told_the_places_ae_tells() {
    use crate::viewer::plugin_handles::seen;
    for (width, position, there) in [
        (400, None, [[210.3430, 52.0529], [261.0938, 88.1279]]),
        (
            402,
            Some([500.0, 100.0, 200.0]),
            [[356.3316, 15.5054], [407.9833, 42.9548]],
        ),
    ] {
        let mut h = H::new();
        let comp = path(&h.run("comp.create", json!({"width": 640, "height": 360}))["path"]);
        h.comp = comp.clone();
        h.session().lock().open_comp(&comp);
        let solid = h.run(
            "layer.create",
            json!({"comp": comp, "kind": "solid", "size": [width, 300]}),
        );
        let solid = path(&solid["path"]);
        let mut values = vec![
            ("three_d", Value::Bool(true)),
            ("transform:rotation_y", Value::Float(50.0)),
        ];
        values.extend(position.map(|at| ("transform:position", Value::Vec3(at))));
        for (attr, value) in values {
            h.run(
                "attr.set",
                json!({"path": solid, "attr": attr, "value": value}),
            );
        }
        h.frame(Vec::new(), Modifiers::NONE);
        let (view, comp) = (h.viewer.last_view.unwrap(), h.viewer.last_comp.clone());
        let comp = comp.unwrap();
        let m = seen(comp.layer(&solid).unwrap(), &view).unwrap();
        for ([x, y], there) in [([0.0, 0.0], there[0]), ([100.5, 50.25], there[1])] {
            let [a, b, w] = [0, 1, 2].map(|i| x * m[0][i] + y * m[1][i] + m[2][i]);
            let off = (DVec2::new(a / w, b / w) - DVec2::from_array(there)).length();
            assert!(off < 0.002, "{width}: {} {}, not {there:?}", a / w, b / w);
        }
    }
}

/// AE: a Point parameter's crosshair button in Effect Controls, then a click
/// in the Composition panel puts the point there (one undo step, whatever
/// the tool); Escape turns the button off.
#[test]
fn a_click_places_the_point_whose_crosshair_button_is_on() {
    let mut h = H::new();
    let mut app = bae_app::AppBuilder::new();
    app.add_module(bae_effects::EffectsModule);
    let mut app = app.build();
    bae_motion::effect::register_effect_commands(
        &mut h.reg,
        app.registry::<bae_model::EffectDef>(),
    );
    let solid = h.layer("solid");
    let out = h.run(
        "effect.apply",
        json!({"layers": [solid], "match_name": "ADBE Ramp"}),
    );
    let fx = path(&out["effects"][0]);
    let start = bae_model::effect::param_attr(1);
    h.frame(Vec::new(), Modifiers::NONE);
    h.tools().lock().set(Tool::Hand);
    h.session().lock().point_pick = Some((fx.clone(), 1));
    let r = h.click(150.0, 90.0, Modifiers::NONE);
    assert_eq!(r.invocations.len(), 1, "one undo step");
    h.apply(&r);
    assert!(close(vec2v(h.value(&fx, &start)), [150.0, 90.0]));
    assert!(
        h.session().lock().point_pick.is_none(),
        "the button turns off"
    );
    h.session().lock().point_pick = Some((fx.clone(), 1));
    h.escape();
    assert!(h.session().lock().point_pick.is_none());
}

#[test]
fn particle_world_guides_follow_the_selected_layer_and_guide_controls() {
    let mut h = H::new();
    let mut app = bae_app::AppBuilder::new();
    app.add_module(bae_effects::EffectsModule);
    bae_motion::effect::register_effect_commands(
        &mut h.reg,
        app.build().registry::<bae_model::EffectDef>(),
    );
    let layer = h.solid([640., 360.], [320., 180.]);
    let fx = path(
        &h.run(
            "effect.apply",
            json!({"layers": [layer], "match_name": "CC Particle World"}),
        )["effects"][0],
    );
    h.select(&[&layer]);
    let set = |h: &mut H, id: u32, value: Value| {
        h.run(
            "attr.set_at",
            json!({"path": fx, "attr": format!("param:{id:04}"), "time": 0, "value": value}),
        );
    };
    let lines = |h: &mut H| {
        h.frame(vec![], Modifiers::NONE);
        h.shapes
            .iter()
            .filter_map(|s| match s.shape {
                egui::Shape::LineSegment { points, .. } => Some(points),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    for id in [51, 52, 53, 55, 60, 61] {
        set(&mut h, id, Value::Bool(false));
    }
    let plain = lines(&mut h);
    for id in [51, 52, 55, 60, 61] {
        set(&mut h, id, Value::Bool(true));
        let shown = lines(&mut h);
        assert!(shown.len() > plain.len(), "guide {id}");
        set(&mut h, id, Value::Bool(false));
    }
    // A quarter layer-width on X becomes a quarter-width on Y after a 90° roll.
    set(&mut h, 51, Value::Bool(true));
    set(&mut h, 7, Value::Float(0.25));
    set(&mut h, 36, Value::Float(90.));
    let center = h.screen(320., 340.);
    let diagonal = vec2(4., 4.);
    assert!(lines(&mut h).contains(&[center - diagonal, center + diagonal]));
    tool_action(
        &h,
        crate::viewer::view3d::ids::SWITCH,
        json!({"view": "front"}),
    );
    let front = h.screen(480., 180.);
    assert!(lines(&mut h).contains(&[front - diagonal, front + diagonal]));
    tool_action(
        &h,
        crate::viewer::view3d::ids::SWITCH,
        json!({"view": "active_camera"}),
    );
    set(&mut h, 51, Value::Bool(false));
    set(&mut h, 7, Value::Float(0.));
    set(&mut h, 36, Value::Float(0.));
    set(&mut h, 55, Value::Bool(true));
    set(&mut h, 58, Value::Float(3.));
    let floor = lines(&mut h);
    assert_eq!(floor.len(), plain.len() + 8);
    set(&mut h, 57, Value::Int(3));
    assert_eq!(lines(&mut h), floor);
    set(&mut h, 56, Value::Int(2));
    assert_ne!(lines(&mut h), floor);
    h.select(&[]);
    let deselected = lines(&mut h);
    set(&mut h, 55, Value::Bool(false));
    assert_eq!(lines(&mut h), deselected);

    h.select(&[&layer]);
    set(&mut h, 53, Value::Bool(true));
    assert_eq!(lines(&mut h), plain);
    h.run(
        "attr.set_animated",
        json!({"path":fx,"attr":"param:0007","time":0,"animated":true}),
    );
    h.run("attr.set_at", json!({"path":fx,"attr":"param:0007","time":bae_model::Time::from_seconds(1.).0,"value":Value::Float(0.3)}));
    set(&mut h, 54, Value::Float(3.));
    assert_eq!(lines(&mut h).len(), plain.len() + 3);
    let info = query::comp_info(&h.stage, &h.comp).unwrap();
    h.session()
        .lock()
        .set_time(&info, bae_model::Time::from_seconds(0.5));
    assert_eq!(lines(&mut h).len(), plain.len() + 6);
}

#[test]
fn cryptomatte_click_commits_one_stable_object_id() {
    use bae_effects::exr_controls::{self, CryptoSelection};
    use bae_gpu::channels::{ChannelInfo, CryptoLayer};
    use std::sync::Arc;
    let mut h = H::new();
    let mut builder = bae_app::AppBuilder::new();
    builder.add_module(bae_effects::EffectsModule);
    let mut app = builder.build();
    let regs = crate::effects::EffectRegistries {
        defs: app.registry::<bae_model::EffectDef>(),
        infos: app.registry::<bae_effects::EffectInfo>(),
    };
    bae_motion::effect::register_effect_commands(&mut h.reg, regs.defs.clone());
    h.resources.insert(regs);
    let layer = h.layer("solid");
    h.select(&[&layer]);
    let applied = h.run(
        "effect.apply",
        json!({"layers":[layer],"match_name":"Cryptomatte"}),
    );
    let effect = path(&applied["effects"][0]);
    h.run("attr.set",json!({"path":effect,"attr":bae_model::effect::param_attr(3),"value":{"type":"bool","value":true}}));
    h.frame(Vec::new(), Modifiers::NONE);
    let dominant: Vec<u32> = (0..640 * 360)
        .map(|i| if i % 640 < 320 { 98 } else { 99 })
        .collect();
    let info = ChannelInfo {
        channels: vec![],
        size: [640, 360],
        crypto: vec![CryptoLayer {
            name: "Object".into(),
            ranks: vec![],
            manifest: Default::default(),
            dominant: std::sync::OnceLock::from(dominant),
        }],
    };
    h.session().lock().channel_frame = Some(Arc::new(crate::gpu_preview::ChannelFrame {
        comp: h.comp.clone(),
        time: bae_model::Time::ZERO,
        layers: [(layer, Arc::new(info))].into(),
    }));
    h.tools().lock().set(Tool::Selection);
    h.session().lock().selected_effects = vec![effect.clone()];
    for (x, mods, ids) in [
        (400., Modifiers::NONE, vec![99]),
        (200., Modifiers::SHIFT, vec![98, 99]),
        (400., Modifiers::ALT, vec![98]),
    ] {
        let result = h.click(x, 125., mods);
        h.apply(&result);
        let value = h.value(&effect, &bae_model::effect::param_attr(1));
        let sel: CryptoSelection = exr_controls::read(value.as_ref());
        assert_eq!(sel.objects.into_iter().collect::<Vec<_>>(), ids);
        assert_eq!(sel.layer, "Object");
    }
}

fn point_viewer() -> (H, std::sync::Arc<bae_app::Registry<dyn bae_render::Effect>>) {
    let mut h = H::new();
    let mut app = bae_app::AppBuilder::new();
    app.add_module(bae_effects::EffectsModule);
    let mut app = app.build();
    let registries = crate::effects::EffectRegistries {
        defs: app.registry::<bae_model::EffectDef>(),
        infos: app.registry::<bae_effects::EffectInfo>(),
    };
    bae_motion::effect::register_effect_commands(&mut h.reg, registries.defs.clone());
    h.resources.insert(registries);
    (h, app.registry::<dyn bae_render::Effect>())
}

fn twirl(h: &mut H, layer: &PrimPath) -> PrimPath {
    let fx = path(
        &h.run(
            "effect.apply",
            json!({"layers":[layer],"match_name":"ADBE Twirl"}),
        )["effects"][0],
    );
    for (id, n) in [(1, 40.), (2, 34.2)] {
        h.run(
            "attr.set",
            json!({"path":fx,"attr":bae_model::effect::param_attr(id),"value":Value::Float(n)}),
        );
    }
    fx
}

#[test]
fn dragging_twirl_on_transformed_text_renders_at_the_crosshair() {
    use bae_render::{AnimEvaluator, CompEvaluator, OutputAlpha, RenderRequest, Renderer};
    let (mut h, effects) = point_viewer();
    let layer = path(
        &h.run(
            "text.create",
            json!({"comp":h.comp,"text":"Vector","position":[244.,228.],
        "style":{"font_size":52.,"fill_color":[0.2,0.8,0.6,1.]}}),
        )["path"],
    );
    for (attr, value) in [
        ("transform:scale", Value::Vec3([136., 84., 100.])),
        ("transform:rotation", Value::Float(-21.)),
    ] {
        h.run("attr.set", json!({"path":layer,"attr":attr,"value":value}));
    }
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let mut r = Renderer::new(gpu);
    r.sync_effects(&effects);
    r.providers_mut()
        .register(bae_text::render::TextProvider::shared());
    let mut picture = |h: &H, comp: &PrimPath| {
        let scene = AnimEvaluator::new(None)
            .evaluate(&h.stage, comp, bae_model::Time::ZERO)
            .unwrap();
        let f = r.render_frame(&scene, &RenderRequest::full()).unwrap();
        assert!(f.warnings.is_empty(), "{:?}", f.warnings);
        r.read_rgba8(&f, OutputAlpha::Premultiplied).unwrap().data
    };
    let original = picture(&h, &h.comp);
    // The reference reads a placed text image, with the target center
    // written directly on its identity precomp layer.
    let outer = path(&h.run("comp.create", json!({"width":640,"height":360}))["path"]);
    let pre = path(
        &h.run(
            "layer.create",
            json!({"comp":outer,"kind":"pre_comp","source":h.comp}),
        )["path"],
    );
    let reference = twirl(&mut h, &pre);
    let center = bae_model::effect::param_attr(3);
    h.run(
        "attr.set",
        json!({"path":reference,"attr":center,"value":Value::Vec2([278.,204.])}),
    );
    let expected = picture(&h, &outer);
    assert!(
        original
            .iter()
            .zip(&expected)
            .filter(|(a, b)| a.abs_diff(**b) > 10)
            .count()
            > 100
    );

    let fx = twirl(&mut h, &layer);
    assert_eq!(h.value(&fx, &center), Some(Value::Vec2([320., 180.])));
    h.select(&[&layer]);
    h.session().lock().selected_effects = vec![fx.clone()];
    h.tools().lock().set(Tool::Selection);
    h.frame(Vec::new(), Modifiers::NONE);
    h.drag_to((320., 180.), (278., 204.), Modifiers::NONE);
    let release = h.release((278., 204.), Modifiers::NONE);
    assert_eq!(release.invocations.len(), 1);
    h.apply(&release);
    assert!(close(vec2v(h.value(&fx, &center)), [278., 204.]));
    let actual = picture(&h, &h.comp);
    let delta = expected
        .iter()
        .zip(&actual)
        .map(|(a, b)| a.abs_diff(*b))
        .max()
        .unwrap();
    assert!(delta <= 2, "twirl center mismatch {delta}");
}

#[test]
fn placing_a_point_on_a_3d_shape_uses_composition_pixels() {
    let (mut h, _) = point_viewer();
    let layer = path(
        &h.run(
            "layer.create",
            json!({"comp":h.comp,"kind":"shape","shape":"rect","position":[180.,157.]}),
        )["path"],
    );
    for (attr, value) in [
        ("three_d", Value::Bool(true)),
        ("transform:rotation_y", Value::Float(51.)),
        ("transform:scale", Value::Vec3([87., 143., 100.])),
    ] {
        h.run("attr.set", json!({"path":layer,"attr":attr,"value":value}));
    }
    let fx = twirl(&mut h, &layer);
    h.select(&[&layer]);
    assert_eq!(h.value(&fx, "param:0003"), Some(Value::Vec2([320., 180.])));
    h.session().lock().point_pick = Some((fx.clone(), 3));
    let click = h.click(216., 104., Modifiers::NONE);
    h.apply(&click);
    assert!(close(vec2v(h.value(&fx, "param:0003")), [216., 104.]));
}

#[test]
fn tracker_maps_source_pixels_into_the_destination_effect_space() {
    let (mut h, _) = point_viewer();
    let source = h.solid([100., 100.], [262., 200.]);
    let target = path(
        &h.run(
            "text.create",
            json!({"comp":h.comp,"text":"Tracked","position":[128.,77.]}),
        )["path"],
    );
    h.run(
        "attr.set",
        json!({"path":target,"attr":"transform:rotation","value":Value::Float(41.)}),
    );
    let tracker = h.run("tracker.create", json!({"layer":source,"center":[18.,26.]}));
    h.run(
        "tracker.record",
        json!({"tracker":tracker,"frames":[
            {"time":0,"points":[{"center":[18.,26.],"attach":[18.,26.],"confidence":95}]},
            {"time":100,"points":[{"center":[19.,28.],"attach":[19.,28.],"confidence":95}]}
        ]}),
    );
    let solid = h.solid([100., 100.], [162., 113.]);
    for (layer, want) in [(target, [230., 176.]), (solid, [118., 113.])] {
        let fx = twirl(&mut h, &layer);
        h.run("tracker.configure",json!({"tracker":tracker,"values":{
            "target":Value::PrimRef(fx.clone()),"target_property":Value::String("param:0003".to_owned())
        }}));
        h.run("tracker.apply", json!({"tracker":tracker}));
        let keys = &query::attr_spec(&h.stage, &fx, "param:0003")
            .unwrap()
            .keyframes;
        assert_eq!(keys[&bae_model::Time::ZERO].value, Value::Vec2(want));
    }
}

#[test]
fn a_mask_used_by_a_3d_effect_keeps_its_local_vertices() {
    let (mut h, _) = point_viewer();
    let layer = path(
        &h.run(
            "layer.create",
            json!({"comp":h.comp,"kind":"shape","shape":"rect","position":[282.,156.]}),
        )["path"],
    );
    for (attr, value) in [
        ("three_d", Value::Bool(true)),
        ("transform:rotation_y", Value::Float(49.)),
    ] {
        h.run("attr.set", json!({"path":layer,"attr":attr,"value":value}));
    }
    let mask = path(
        &h.run(
            "mask.create",
            json!({"layer":layer,"kind":"rect","position":[0.,0.],"size":[62.,34.]}),
        )["mask"],
    );
    twirl(&mut h, &layer);
    let comp = bae_anim::evaluate_comp(&h.stage, &h.comp, bae_model::Time::ZERO).unwrap();
    let l = comp.layer(&layer).unwrap();
    let (preview, min) = crate::layer_panel::isolated(&comp, &layer, 1, true).unwrap();
    assert_eq!(min, DVec2::ZERO);
    assert_eq!((preview.width, preview.height), (640, 360));
    assert_eq!(preview.layers[0].world_matrix, l.world_matrix);
    assert!(preview.layers[0].switches.three_d);
    assert_eq!(preview.layers[0].masks.len(), 1);
    let size = DVec2::new(640., 360.);
    let camera = super::super::view3d::active_camera(&comp, size);
    let mut alternate = camera;
    alternate.world.w_axis.x += 45.;
    let view = crate::render::View {
        origin: Pos2::ZERO,
        scale: 1.,
        aspect: 1.,
        point: 4.,
        camera: Some((alternate, size)),
    };
    for (view, camera) in [(None, camera), (Some(&view), alternate)] {
        let paths = super::super::overlay::editable_paths(
            &h.stage,
            &comp,
            std::slice::from_ref(&layer),
            None,
            view,
        );
        let path = paths.iter().find(|p| p.prim == mask).unwrap();
        for v in &path.path.vertices {
            let world = l.world_matrix.transform_point3(DVec2::from(*v).extend(0.));
            let pixels = camera.project(world, size).unwrap();
            assert!(near(path.to_local(pixels), *v));
        }
    }
}

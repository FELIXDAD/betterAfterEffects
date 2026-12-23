use super::*;

/// A pre-comp layer whose effect reads another layer showing the same comp
/// (Set Matte) sees that comp with its own Essential Properties over the
/// read layer's. Built like the AE 26.2.1 project it is measured in: `src`
/// is a white solid with Fill, Fill's color published (50% grey); in `main`
/// A shows it white, B 25% grey taking A's luminance as its matte, C is a red
/// solid taking the same, D keeps the comp's grey and takes the same, E
/// shows another comp (`src2`, the same build) at 25% grey and takes the
/// same. AE (straight colors): A white; B 25% grey at 25% coverage (the
/// matte is A's comp with B's grey); C red, D 50% grey and E 25% grey, all
/// opaque (the matte is A's white).
#[test]
fn layer_params_see_a_precomp_with_the_readers_essential_properties() {
    let mut fx = Fx::new();
    if fx.renderer.is_none() {
        return;
    }
    let published = |fx: &mut Fx| {
        let out = fx.run("comp.create", json!({"width": 16, "height": 16, "fps": 30}));
        let comp = p(out["path"].as_str().unwrap());
        let solid = fx.solid(&comp, [1.0; 3], [16, 16]);
        let fill = fx.apply(&solid, "ADBE Fill");
        fx.param(
            &fill,
            2,
            json!({"type": "color", "value": [0.5, 0.5, 0.5, 1.0]}),
        );
        let out = fx.run(
            "essential.add",
            json!({"path": fill, "attr": "param:0002", "name": "Color"}),
        );
        let attr = bae_model::essential::override_attr(&p(out["path"].as_str().unwrap()));
        (comp, attr)
    };
    let (src, color) = published(&mut fx);
    let (src2, color2) = published(&mut fx);
    let out = fx.run("comp.create", json!({"width": 80, "height": 16, "fps": 30}));
    let main = p(out["path"].as_str().unwrap());
    let place = |fx: &mut Fx, layer: &PrimPath, column: usize| {
        let x = 8.0 + 16.0 * column as f64;
        fx.run(
            "attr.set",
            json!({"path": layer, "attr": "transform:position", "value": {"type": "vec3", "value": [x, 8.0, 0.0]}}),
        );
    };
    let shown = |fx: &mut Fx, comp: &PrimPath, column: usize, own: Option<(&str, f64)>| {
        let out = fx.run(
            "layer.create",
            json!({"comp": main, "kind": "pre_comp", "source": comp}),
        );
        let layer = p(out["path"].as_str().unwrap());
        place(fx, &layer, column);
        if let Some((attr, v)) = own {
            fx.run(
                "attr.set",
                json!({"path": layer, "attr": attr, "value": {"type": "color", "value": [v, v, v, 1.0]}}),
            );
        }
        layer
    };
    let a = shown(&mut fx, &src, 0, Some((&color, 1.0)));
    let b = shown(&mut fx, &src, 1, Some((&color, 0.25)));
    let c = fx.solid(&main, [1.0, 0.0, 0.0], [16, 16]);
    place(&mut fx, &c, 2);
    let d = shown(&mut fx, &src, 3, None);
    let e = shown(&mut fx, &src2, 4, Some((&color2, 0.25)));
    for layer in [&b, &c, &d, &e] {
        let matte = fx.apply(layer, "ADBE Set Matte3");
        fx.param(&matte, 1, json!({"type": "prim_ref", "value": a}));
        // Luminance.
        fx.param(&matte, 2, json!({"type": "int", "value": 5}));
    }
    let px = |fx: &mut Fx, column: u32| fx.pixel(&main, 8 + 16 * column, 8).unwrap();
    close(px(&mut fx, 0), [1.0, 1.0, 1.0, 1.0], 1, "A");
    close(px(&mut fx, 1), [0.25, 0.25, 0.25, 0.25], 2, "B");
    close(px(&mut fx, 2), [1.0, 0.0, 0.0, 1.0], 1, "C");
    close(px(&mut fx, 3), [0.5, 0.5, 0.5, 1.0], 1, "D");
    close(px(&mut fx, 4), [0.25, 0.25, 0.25, 1.0], 1, "E");
    // B's own value changed: the matte follows.
    fx.run(
        "attr.set",
        json!({"path": b, "attr": color, "value": {"type": "color", "value": [0.5, 0.5, 0.5, 1.0]}}),
    );
    close(px(&mut fx, 1), [0.5, 0.5, 0.5, 0.5], 2, "B at 50%");
}

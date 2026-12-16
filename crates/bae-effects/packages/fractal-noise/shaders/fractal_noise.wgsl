fn evolution() -> Evolution {
    // AE: a new lattice value about every 130 degrees of evolution.
    let planes = 360.0 / 130.0;
    let seed = u32(params.random_seed) * 747796405u;
    let turns = params.evolution / 360.0;
    if params.cycle_evolution != 0u {
        let period = max(2, i32(round(params.cycle_in_revolutions * planes)));
        return Evolution(seed, fract(turns / params.cycle_in_revolutions) * f32(period), period);
    }
    return Evolution(seed, turns * planes, 0);
}

fn fractal_noise(c:vec4f,px:BaePixel)->vec4f {
    return render_fractal(c,px,evolution(),bae_to_layer(params.sub_offset),params.sub_rotation,params.center_subscale!=0u,0.,false);
}

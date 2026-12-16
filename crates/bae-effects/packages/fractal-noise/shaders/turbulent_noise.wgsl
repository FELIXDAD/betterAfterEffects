fn turbulent_noise(c:vec4f,px:BaePixel)->vec4f {
    let e=Evolution(u32(params.random_seed)*747796405u,params.evolution/180.,0);
    return render_fractal(c,px,e,vec2f(0.),0.,false,params.turbulence_factor,true);
}

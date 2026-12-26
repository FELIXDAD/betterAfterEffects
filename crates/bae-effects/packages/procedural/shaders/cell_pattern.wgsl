// AE 26.2.1's Cell Pattern, measured at 16 bits: a site in every cell of a
// square lattice, moved from the middle by Disperse times a noise that changes
// with Evolution (the lattice noise of Fractal Noise), and every pattern a
// function of how far the sites near a pixel are, in cells.
//
// Wrap the site labels, not the distances, so a tile seam has the same
// neighbours as any other pixel.
fn cell_hash(value: u32) -> u32 {
    let s = value*747796405u+2891336453u;
    let w = ((s>>((s>>28u)+4u))^s)*277803737u;
    return (w>>22u)^w;
}

fn cell_mixed(cell: vec2<i32>) -> u32 {
    var label = cell;
    if params.enable_tiling != 0u {
        let tiles = vec2<i32>(params.horizontal_cells,params.vertical_cells);
        label = ((cell%tiles)+tiles)%tiles;
    }
    return (u32(label.x)*747796405u)^(u32(label.y)*2891336453u);
}

// Two noises of a cell, about 0: a cubic B-spline of random values, a new one
// every 90 degrees.
fn cell_noise(mixed: u32, seed: u32) -> vec2<f32> {
    let phase = f32(cell_hash(seed^0x68e31da4u^mixed)>>8u)/16777216.0;
    let turns = params.evolution/360.0;
    var period = 0;
    var z = turns*4.0;
    if params.cycle_evolution != 0u {
        let cycle = max(1.0,params.cycle_in_revolutions);
        period = i32(round(cycle*4.0));
        z = fract(turns/cycle)*f32(period);
    }
    z += phase;
    let k = i32(floor(z));
    let t = z-floor(z);
    let t2 = t*t;
    let t3 = t2*t;
    let w = vec4<f32>(1.0-3.0*t+3.0*t2-t3,4.0-6.0*t2+3.0*t3,1.0+3.0*t+3.0*t2-3.0*t3,t3)/6.0;
    var sum = vec2<f32>(0);
    for (var i=0;i<4;i++) {
        var plane = k+i;
        if period>0 { plane = plane%period; }
        let h = cell_hash((u32(plane)*0x9e3779b9u+seed)^mixed);
        sum += w[i]*vec2<f32>(f32(h&0xffffu),f32(h>>16u))/65535.0;
    }
    return 1.14*(sum-0.5);
}

fn cell_site(cell: vec2<i32>) -> vec2<f32> {
    return vec2<f32>(cell)+0.5+params.disperse*cell_noise(cell_mixed(cell),u32(params.random_seed));
}

// 0, -1, 1, -2, 2: the nearest cells first.
fn cell_ring(i: i32) -> i32 { let h = (i+1)/2; return select(h,-h,(i&1)==1); }

// The nearest a site can be to q, squared.
fn cell_least(q: vec2<f32>, cell: vec2<i32>) -> f32 {
    let d = max(abs(vec2<f32>(cell)+0.5-q)-0.57*params.disperse,vec2<f32>(0));
    return dot(d,d);
}

fn cell_gray(cell: vec2<i32>) -> f32 {
    let mixed = cell_mixed(cell);
    let seed = u32(params.random_seed)^0x51ed270bu;
    // Static Plates keep their gray.
    if params.cell_pattern == 4u || params.cell_pattern == 10u { return f32(cell_hash(seed^mixed)>>8u)/16777216.0; }
    return 0.5+cell_noise(mixed,seed).x;
}

fn cell_color(site: vec2<f32>) -> vec4<f32> {
    let p = vec2<i32>(floor(site*params.size*frame.downsample+params.offset+0.5*frame.downsample));
    let rect = bae_rect_input();
    return bae_premultiply(bae_input_straight(bae_load_input(clamp(p,rect.min,rect.max-1))));
}

fn cell_clamp(value: f32) -> f32 {
    switch params.overflow {
        case 3u: { return 1.0-abs(fract(value*0.5)*2.0-1.0); }
        default: { return saturate(value); }
    }
}

@compute @workgroup_size(8,8)
fn cell_pattern(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = bae_target_pixel(id);
    if !bae_in_target(p) { return; }
    let pattern = params.cell_pattern;
    // A point is the middle of its pixel.
    let q = (vec2<f32>(p)+0.5-0.5*frame.downsample-params.offset)/(params.size*frame.downsample);
    let base = vec2<i32>(floor(q));
    // The two nearest sites, their cells and squared distances.
    var near = vec2<f32>(0);
    var other = near;
    var near_cell = base;
    var other_cell = base;
    var f1 = 1e8;
    var f2 = 1e8;
    for (var i=0;i<5;i++) {
        for (var j=0;j<5;j++) {
            let cell = base+vec2<i32>(cell_ring(j),cell_ring(i));
            if cell_least(q,cell)>=f2 { continue; }
            let site = cell_site(cell);
            let d = dot(q-site,q-site);
            if d<f1 {
                f2=f1; other=near; other_cell=near_cell;
                f1=d; near=site; near_cell=cell;
            } else if d<f2 { f2=d; other=site; other_cell=cell; }
        }
    }
    // Twice how far the edge of the cell is: from the squares, or for the HQ
    // patterns, Pillow and Mixed Crystals exactly.
    var edge = f2-f1;
    let near_far = sqrt(f1);
    var lines = 0.0;
    if (pattern>=7u && pattern<=12u) {
        edge = (f2-f1)/max(distance(near,other),1e-4);
        for (var i=0;i<5;i++) {
            for (var j=0;j<5;j++) {
                let cell = base+vec2<i32>(cell_ring(j),cell_ring(i));
                let far = near_far+select(edge,0.6,pattern==7u);
                if all(cell==near_cell) || cell_least(q,cell)>=far*far { continue; }
                let site = cell_site(cell);
                let to = 0.5*(dot(q-site,q-site)-f1)/max(distance(near,site),1e-4);
                if pattern==7u { lines += exp(-25.0*(sqrt(to*to+1e-4)-0.01)); }
                else if 2.0*to<edge { edge=2.0*to; other=site; other_cell=cell; }
            }
        }
    }
    let contrast = params.context_slider/100.0;
    // Where two cells meet they run into each other, the less the higher the slider.
    let blend = 0.5*saturate(1.0-edge*(10.0+4.5*max(contrast,0.0)));
    var out: vec4<f32>;
    if pattern==5u || pattern==11u {
        let color = mix(cell_color(near),cell_color(other),blend);
        out = select(color,vec4<f32>(color.a-color.rgb,color.a),params.invert!=0u);
    } else {
        var gray = 0.0;
        // Patterns that fall from white, that rise from black, and the rest.
        var fall = -1.0;
        switch pattern {
            case 2u,8u: {
                let v = 0.75*contrast*edge;
                gray = select(cell_clamp(v),v/(1.0+v),params.overflow==2u);
            }
            case 3u,4u,9u,10u: { gray = saturate(mix(cell_gray(near_cell),cell_gray(other_cell),blend)); }
            case 7u: { fall = 0.75*lines; }
            case 12u: {
                let v = 0.78*contrast*edge*(cell_gray(near_cell)-0.5);
                gray = 0.5+select(v,v/(1.0+2.0*abs(v)),params.overflow==2u);
                gray = cell_clamp(gray);
            }
            case 13u: {
                // Sites less than a cell apart are ends of a tube.
                var least = f1;
                for (var a=0;a<25;a++) {
                    let first = base+vec2<i32>(cell_ring(a%5),cell_ring(a/5));
                    if cell_least(q,first)>=least+0.25 { continue; }
                    let from_site = cell_site(first);
                    let d = q-from_site;
                    if dot(d,d)>=least+0.25 { continue; }
                    for (var b=0;b<25;b++) {
                        let second = base+vec2<i32>(cell_ring(b%5),cell_ring(b/5));
                        if all(first==second) || cell_least(from_site,second)>=1.0 { continue; }
                        let along = cell_site(second)-from_site;
                        let long = dot(along,along);
                        if long>=1.0 { continue; }
                        let off = d-along*saturate(dot(d,along)/max(long,1e-6));
                        least = min(least,dot(off,off));
                    }
                }
                fall = 1.5*least;
            }
            default: { fall = 0.75*f1; }
        }
        if fall>=0.0 {
            fall *= contrast;
            gray = select(cell_clamp(1.0-fall),1.0/(1.0+fall),params.overflow==2u);
        }
        gray = select(gray,1.0-gray,params.invert!=0u);
        // The pattern takes the layer's place, not its shape.
        out = vec4<f32>(vec3<f32>(gray),1.0)*bae_input_straight(bae_load_input(p)).a;
    }
    bae_store(p,bae_depth_clamp(out));
}

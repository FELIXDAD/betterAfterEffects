struct Settings {
    image: FxImage, origin: vec2i, size: vec2u, mode: u32, equalize: u32,
    neutral: u32, amount: f32, black: f32, white: f32, endpoints: u32,
}
@group(0) @binding(0) var<uniform> u: Settings;
@group(0) @binding(1) var dst: texture_storage_2d<WORKING_FORMAT, write>;
@group(0) @binding(2) var src: texture_2d<f32>;
@group(0) @binding(3) var mapping: texture_2d<f32>;

fn lightness_bin(rgb: vec3u) -> u32 {
    return (max(rgb.r, max(rgb.g, rgb.b)) + min(rgb.r, min(rgb.g, rgb.b))) / 2u;
}

var<workgroup> counts: array<atomic<u32>, 1024>;
// Auto Color's fourth histogram: the pixels of the 32 dark groups, 4 levels of
// the strongest channel to each, then of the 32 light ones, by the weakest; for
// each group 255 times how many there are and the sums of their channels.
fn add_end(group: u32, rgb: vec3u) {
    let slot = 768u + 4u * group;
    atomicAdd(&counts[slot], 255u);
    atomicAdd(&counts[slot + 1u], rgb.r);
    atomicAdd(&counts[slot + 2u], rgb.g);
    atomicAdd(&counts[slot + 3u], rgb.b);
}

@compute @workgroup_size(8, 8)
fn auto_histogram(@builtin(global_invocation_id) id: vec3u, @builtin(workgroup_id) group: vec3u,
                  @builtin(local_invocation_index) lane: u32) {
    for (var k = lane; k < 1024u; k += 64u) { atomicStore(&counts[k], 0u); }
    workgroupBarrier();
    // Each workgroup accumulates its part of the full layer in a private histogram.
    for (var y = id.y; y < u.image.size.y; y += 128u) {
        for (var x = id.x; x < u.image.size.x; x += 128u) {
            let c = fx_load(src, u.image, vec2i(vec2u(x,y)), true);
            let rgb = vec3u(round(saturate(c.rgb) * 255.0));
            if u.mode==5u {
                // The average colour of what is visible: a transparent pixel's
                // colour is undefined.
                if c.a<=0.0 { continue; }
                let bin=u32(round(fx_luma(vec3f(rgb))));
                atomicAdd(&counts[bin],rgb.r);
                atomicAdd(&counts[256u+bin],rgb.g);
                atomicAdd(&counts[512u+bin],rgb.b);
                atomicAdd(&counts[768u+bin],1u);
                continue;
            }
            // Equalize counts what is visible only (AE 26.2.1).
            if u.mode==3u && c.a<=0.0 { continue; }
            // Color Link (mode 4) averages the colour of what is visible; the
            // alpha histogram still counts every pixel.
            if u.mode != 4u || c.a > 0.0 {
                atomicAdd(&counts[rgb.r], 1u);
                atomicAdd(&counts[256u + rgb.g], 1u);
                atomicAdd(&counts[512u + rgb.b], 1u);
            }
            // The weights AE 26.2.1's Auto Contrast finds its levels with.
            let y8 = u32(round(dot(vec3f(rgb), vec3f(0.30, 0.59, 0.11))));
            if u.mode == 2u {
                let low = min(rgb.r, min(rgb.g, rgb.b));
                let high = max(rgb.r, max(rgb.g, rgb.b));
                if high < 128u { add_end(high / 4u, rgb); }
                if low >= 128u { add_end(low / 4u, rgb); }
            } else {
                let bin = select(select(y8, lightness_bin(rgb), u.mode == 3u),u32(round(saturate(c.a)*255.0)),u.mode==4u);
                atomicAdd(&counts[768u + bin], 1u);
            }
        }
    }
    workgroupBarrier();
    for (var k = lane; k < 256u; k += 64u) {
        let v = vec4u(atomicLoad(&counts[k]), atomicLoad(&counts[256u + k]),
                      atomicLoad(&counts[512u + k]), atomicLoad(&counts[768u + k]));
        var partial = vec4f(v) / 1024.0;
        if u.mode==5u { partial=vec4f(partial.rgb/255.0,partial.a); }
        if u.mode == 2u {
            partial.w /= 128.;
        }
        textureStore(dst, vec2u(k, group.y*16u + group.x), partial);
    }
}

var<workgroup> density: array<vec4f, 256>;
// What Temporal Smoothing compares frames by: the share of the pixels at each
// level, of the brightness alone for Auto Contrast.
fn store_histogram(lane: u32, at: u32, total: vec4f) {
    for (var k = lane * 4u; k < lane * 4u + 4u; k++) {
        let part = density[k] / max(total, vec4f(1e-8));
        textureStore(dst, vec2u(at + k, 0u), vec4f(select(part.rgb, part.www, u.mode == 1u), 1.0));
    }
}
// The colour of the darkest pixels (`start` 0) or of the lightest (63), 0-255,
// much as AE 26.2.1 finds them (its black points to within 3 levels): the 6 %
// of all pixels nearest to that end. `neutral` where those are not all dark, or
// light.
fn end_color(start: u32, pixels: f32, neutral: f32) -> vec3f {
    // (255 to a pixel, on a 128th of the other histograms' scale.)
    let wanted = 0.06 * pixels * 255.0 / 128.0;
    var sum = vec4f(0.0);
    for (var k = 0u; k < 32u; k++) {
        let at = 4u * select(start + k, start - k, start > 0u);
        let group = vec4f(density[at + 1u].w, density[at + 2u].w, density[at + 3u].w, density[at].w);
        if sum.w + group.w >= wanted {
            sum += group * (wanted - sum.w) / max(group.w, 1e-12);
            return 255.0 * sum.rgb / max(sum.w, 1e-12);
        }
        sum += group;
    }
    return vec3f(neutral);
}
@compute @workgroup_size(8, 8)
fn auto_mapping(@builtin(local_invocation_index) lane: u32) {
    for (var k = lane; k < 256u; k += 64u) {
        var sum = vec4f(0);
        for (var row = 0u; row < 256u; row++) { sum += textureLoad(src, vec2u(k, row), 0); }
        density[k] = sum;
    }
    workgroupBarrier();
    var total = vec4f(0);
    for (var k = 0u; k < 256u; k++) { total += density[k]; }
    if u.mode>=4u {
        if lane!=0u { return; }
        let mode=u.equalize;
        // Find the clipped low/high quantiles and the median of each channel.
        let trim=min(u.black,0.49999);
        let low_cut=trim*total;
        let high_cut=total-low_cut;
        var cum=vec4f(0); var sums=vec4f(0); var median=vec4f(0);
        var low=vec4f(0); var high=vec4f(0);
        for(var k=0u;k<256u;k++) {
            let next=cum+density[k];
            let weight=max(vec4f(0),min(high_cut,next)-max(low_cut,cum));
            sums+=weight*f32(k);
            low=select(low,vec4f(f32(k)),(cum<=low_cut)&(next>low_cut));
            high=select(high,vec4f(f32(k)),(cum<high_cut)&(next>=high_cut));
            median=select(median,vec4f(f32(k)),(cum<total*0.5)&(next>=total*0.5));
            cum=next;
        }
        var linked=sums/max(vec4f(1e-10),high_cut-low_cut)/255.0;
        switch mode {
            case 2u,9u: { linked=median/255.0; }
            case 3u,4u: {
                let bin=u32(select(low.w,high.w,mode==3u));
                let v=density[bin]; linked=vec4f(v.xyz/max(1e-10,v.w),1);
            }
            case 5u,10u: { linked=high/255.0; }
            case 6u,11u: { linked=low/255.0; }
            default: {}
        }
        if mode>=8u { linked=vec4f(linked.www,1); }
        textureStore(dst,vec2u(0),vec4f(linked.rgb,1));
        return;
    }
    var lo = vec4f(255);
    var hi = vec4f(0);
    var cumulative = vec4f(0);
    for (var k = 0u; k < 256u; k++) {
        // AE 26.2.1 clips a level once that takes less than half of its pixels
        // too many, and only levels that have some count.
        let middle = cumulative + 0.5 * density[k];
        let used = density[k] > vec4f(0.0);
        lo = select(lo, min(lo, vec4f(f32(k))), (middle > total*u.black) & used);
        hi = select(hi, max(hi, vec4f(f32(k))), (middle < total*(1.0-u.white)) & used);
        cumulative += density[k];
    }
    if u.mode == 1u {
        lo = lo.wwww;
        hi = hi.wwww;
    } else if u.mode == 2u {
        // Black moves from the dark colour, and white from the light one, along
        // gray to where the first channel reaches its own end.
        let dark = end_color(0u, total.r, 0.0);
        let light = end_color(63u, total.r, 255.0);
        let down = lo.rgb - dark;
        let up = hi.rgb - light;
        lo = vec4f(dark + min(down.r, min(down.g, down.b)), 0.);
        hi = vec4f(light + max(up.r, max(up.g, up.b)), 255.);
    }
    if u.endpoints != 0u {
        if lane == 0u {
            let valid = hi > lo;
            textureStore(dst, vec2u(0, 0), select(vec4f(0.0), lo / 255.0, valid));
            textureStore(dst, vec2u(1, 0), select(vec4f(1.0), hi / 255.0, valid));
        }
        store_histogram(lane, 2u, total);
        return;
    }
    if (u.neutral & 2u) != 0u { store_histogram(lane, 258u, total); }
    if u.neutral != 0u && lane == 0u {
        textureStore(dst, vec2u(256, 0), lo / 255.);
        textureStore(dst, vec2u(257, 0), hi / 255.);
    }
    var cdf = vec4f(0);
    for (var k = 0u; k < lane*4u; k++) { cdf += density[k]; }
    for (var k = lane*4u; k < lane*4u+4u; k++) {
        cdf += density[k];
        let x = f32(k);
        var result = select(vec4f(x/255.), saturate((x-lo)/max(hi-lo, vec4f(1))), hi>lo);
        if u.mode == 3u {
            let combined = dot(cdf.rgb, vec3f(1));
            let norm = max(dot(total.rgb, vec3f(1)), 1e-8);
            var mapped = ceil(combined/norm*256.) - 1.;
            if u.equalize == 3u {
                // Photoshop Style maps the centers of occupied bins and anchors both endpoints.
                let first = u32(min(lo.r, min(lo.g, lo.b)));
                let last = u32(max(hi.r, max(hi.g, hi.b)));
                let start = 0.5 * dot(density[first].rgb, vec3f(1));
                let end = norm - 0.5 * dot(density[last].rgb, vec3f(1));
                let center = combined - 0.5 * dot(density[k].rgb, vec3f(1));
                mapped = select(x, floor(255.*(center-start)/max(end-start, 1e-8)-0.5), end > start);
            } else if combined == dot(density[k].rgb, vec3f(1)) && combined < 0.25*norm {
                // The darkest level is black, unless it is much of the picture.
                mapped = 0.;
            }
            let lightness = max(floor(cdf.w / max(total.w, 1e-8) * 256.) - 1., 0.);
            result = saturate(vec4f(vec3f(mapped), lightness)/255.);
        }
        textureStore(dst, vec2u(k, 0), result);
    }
}

fn corrected_rgb(p: vec2i, low: vec3f, high: vec3f) -> vec3f {
    let rgb = saturate(fx_load(src, u.image, p, true).rgb);
    return round(255. * select(rgb, saturate((rgb-low)/max(high-low, vec3f(1./255.))), high>low));
}

fn neutral_distance(rgb: vec3f) -> f32 {
    let high = max(rgb.r, max(rgb.g, rgb.b));
    let low = min(rgb.r, min(rgb.g, rgb.b));
    let sat = (high-low) / max(1., 255.-abs(high+low-255.));
    return (abs((high+low)*0.5-127.5) + 255.*sat) / 64.;
}

@compute @workgroup_size(8, 8)
fn auto_midtones(@builtin(global_invocation_id) id: vec3u, @builtin(workgroup_id) group: vec3u,
                 @builtin(local_invocation_index) lane: u32) {
    let low = textureLoad(mapping, vec2u(256, 0), 0).rgb;
    let high = textureLoad(mapping, vec2u(257, 0), 0).rgb;
    for (var k = lane; k < 128u; k += 64u) { atomicStore(&counts[k], 0u); }
    workgroupBarrier();
    for (var y = id.y+1u; y < u.image.size.y; y += 128u) {
        for (var x = id.x+1u; x < u.image.size.x; x += 128u) {
            let p = vec2i(vec2u(x,y));
            let rgb = corrected_rgb(p, low, high);
            // AE only admits a complete 2x2 neighborhood and takes its bottom-right color.
            let d = max(max(neutral_distance(rgb), neutral_distance(corrected_rgb(p-vec2i(1,0), low, high))),
                        max(neutral_distance(corrected_rgb(p-vec2i(0,1), low, high)),
                            neutral_distance(corrected_rgb(p-vec2i(1,1), low, high))));
            if d <= 1. {
                let b = 4u * min(u32(d*32.), 31u);
                atomicAdd(&counts[b], u32(rgb.r));
                atomicAdd(&counts[b+1u], u32(rgb.g));
                atomicAdd(&counts[b+2u], u32(rgb.b));
                atomicAdd(&counts[b+3u], 1u);
            }
        }
    }
    workgroupBarrier();
    if lane < 32u {
        let b = lane*4u;
        let v = vec4u(atomicLoad(&counts[b]), atomicLoad(&counts[b+1u]),
                      atomicLoad(&counts[b+2u]), atomicLoad(&counts[b+3u]));
        textureStore(dst, vec2u(lane, group.y*16u+group.x), vec4f(v)/vec4f(261120.,261120.,261120.,1024.));
    }
}

@compute @workgroup_size(8, 8)
fn auto_snap(@builtin(local_invocation_index) lane: u32) {
    if lane < 32u {
        var band = vec4f(0);
        for (var row = 0u; row < 256u; row++) { band += textureLoad(mapping, vec2u(lane,row), 0); }
        density[lane] = band;
    }
    workgroupBarrier();
    let population = f32(u.image.size.x)*f32(u.image.size.y)/1024.;
    var count = 0.;
    var last = 0u;
    // A full tenth of the image establishes the search radius. Fewer than
    // one percent qualified even at the widest radius leaves the curve alone.
    for (var i=0u; i<32u; i++) {
        count += density[i].a;
        last = i;
        if count >= 0.1*population { break; }
    }
    var exponent = vec3f(1);
    if count >= 0.01*population {
        var sum = vec4f(0);
        for (var i=0u; i<=last; i++) {
            sum += density[i] * f32(last-i+1u);
        }
        let mid = sum.rgb / sum.a;
        let gray = dot(mid, vec3f(1./3.));
        exponent = log(vec3f(gray)) / log(mid);
    }
    for (var k = lane; k < 256u; k += 64u) {
        let value = textureLoad(src, vec2u(k, 0), 0);
        textureStore(dst, vec2u(k, 0), vec4f(pow(value.rgb, exponent), value.a));
    }
}

fn mapped(x: f32, ch: u32) -> f32 {
    let level = saturate(x)*255.;
    let i = u32(level);
    return mix(textureLoad(mapping, vec2u(i, 0), 0)[ch],
               textureLoad(mapping, vec2u(min(i+1u, 255u), 0), 0)[ch], fract(level));
}
@compute @workgroup_size(8, 8)
fn auto_apply(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= u.size) { return; }
    let c = saturate(fx_sample(src, u.image, vec2f(u.origin) + vec2f(id.xy) + 0.5, true));
    var rgb: vec3f;
    if u.endpoints != 0u {
        let low = textureLoad(mapping, vec2u(0, 0), 0).rgb;
        let high = textureLoad(mapping, vec2u(1, 0), 0).rgb;
        rgb = saturate((c.rgb - low) / max(high - low, vec3f(1. / 255.)));
    } else {
        rgb = vec3f(mapped(c.r, 0u), mapped(c.g, 1u), mapped(c.b, 2u));
    }
    if u.mode == 3u && u.equalize == 2u {
        let bin = lightness_bin(vec3u(round(saturate(c.rgb)*255.)));
        let new_l = textureLoad(mapping, vec2u(bin, 0), 0).w;
        let hsl = fx_hsl(c.rgb);
        rgb = fx_rgb(vec3f(hsl.xy, new_l));
    }
    textureStore(dst, id.xy, vec4f(mix(c.rgb, rgb, u.amount)*c.a, c.a));
}

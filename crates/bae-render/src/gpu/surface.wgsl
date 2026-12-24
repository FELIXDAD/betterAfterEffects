// What a surface makes of light in After Effects' Advanced 3D (26.2.1), from its
// pictures of balls and of flat layers: for 3D models (mesh.wgsl) and for the
// other 3D layers of such a comp (composite.wgsl).

fn to_display(c: vec3<f32>) -> vec3<f32> {
    let x = max(c, vec3<f32>(0.0));
    return select(1.055 * pow(x, vec3<f32>(1.0 / 2.4)) - 0.055, x * 12.92, x <= vec3<f32>(0.0031308));
}

fn from_display(c: vec3<f32>) -> vec3<f32> {
    let x = max(c, vec3<f32>(0.0));
    return select(pow((x + 0.055) / 1.055, vec3<f32>(2.4)), x / 12.92, x <= vec3<f32>(0.04045));
}

// The linear light a surface gets from a lamp. After Effects multiplies the
// lamp's color and strength, its falloff and the angle as display values: a
// lamp of 50 % gives a fifth of the light. (Its curve is this approximation of
// sRGB's; light.rs `lamp`.) A highlight is as bright as the numbers say.
fn lamp(x: vec3<f32>) -> vec3<f32> {
    return x * (x * (x * 0.305306011 + 0.682171111) + 0.012522878);
}

// What a surface of color `base` (linear) mirrors seen from the front: `plain` is
// what it would without metal, `weight` how much of it the layer's Specular
// leaves (metal minds it less). What is not a metal mirrors less the rougher it is.
fn mirror_front(base: vec3<f32>, metal: f32, plain: f32, weight: f32, rough2: f32) -> vec3<f32> {
    let rest = 1.0 - metal;
    let kept = metal + rest * rest / (1.0 + 3.0 * rough2 * rough2);
    return weight * kept * mix(vec3<f32>(plain), base, metal);
}

// What a surface that mirrors `shiny` seen from the front does at an angle.
fn mirror_at(shiny: vec3<f32>, rough2: f32, nv: f32) -> vec3<f32> {
    let grazing = (1.0 - rough2) * (1.0 - min(nv, 1.0));
    let grazing2 = grazing * grazing;
    return shiny + (1.0 - shiny) * (grazing2 * grazing2 * grazing);
}

// The light a matt surface and one that mirrors get.
struct Got {
    matte: vec3<f32>,
    mirrored: vec3<f32>,
}

// Of a lamp whose strength there is `light`, `nh` the cosine between the normal
// and the middle of the lamp and the eye, `a2` the squared width of its
// highlight. Of what a surface mirrors, the square of the roughness goes
// everywhere, as from a matt one.
fn from_lamp(light: vec3<f32>, nh: f32, a2: f32, rough2: f32) -> Got {
    let dd = nh * nh * (a2 - 1.0) + 1.0;
    let highlight = a2 / (3.14159265 * dd * dd);
    let matte = lamp(light);
    return Got(matte, mix(light * highlight, matte, rough2));
}

// Of the hidden light of a comp without lights (exec/studio.rs): `matte` where
// the surface faces, `seen` in the mirrored direction.
fn from_studio(matte: f32, seen: f32, rough2: f32) -> Got {
    let color = vec3<f32>(1.0505, 1.0, 0.9616);
    let everywhere = matte * color + 0.02441;
    return Got(everywhere, mix(seen * color + 0.02441, everywhere, rough2));
}

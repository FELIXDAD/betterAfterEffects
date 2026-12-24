// Three independent numbers in 0..1 for a pixel and a step (PCG3D).
fn noise_random(cell:vec2i, step:i32)->vec3f {
    var v=bitcast<vec3u>(vec3i(cell,step))*1664525u+1013904223u;
    v.x+=v.y*v.z;v.y+=v.z*v.x;v.z+=v.x*v.y;
    v^=v>>vec3u(16u);
    v.x+=v.y*v.z;v.y+=v.z*v.x;v.z+=v.x*v.y;
    return vec3f(v>>vec3u(8u))/16777216.;
}

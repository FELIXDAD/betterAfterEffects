// The vertices of a mesh of an Alembic file at a moment: between two samples
// of its points, placed, with the file's normals or those of its faces. What
// `Frame::vertices` does.
//
// A vertex comes out as ten numbers: position, normal, tangent and its side.

struct Job {
    // Vertices of the part, points of the mesh.
    count: u32,
    points: u32,
    // How far it is from the first sample to the second.
    part: f32,
    // Whether the file has normals.
    lit: u32,
    // The rows of what places the points, then of what turns the normals.
    rows: array<vec4<f32>, 6>,
}

@group(0) @binding(0) var<uniform> job: Job;
@group(0) @binding(1) var<storage, read> points_a: array<f32>;
@group(0) @binding(2) var<storage, read> points_b: array<f32>;
// The point of each vertex.
@group(0) @binding(3) var<storage, read> places: array<u32>;
// Where the neighbours of each point begin (and the end of the last), then
// pairs of them.
@group(0) @binding(4) var<storage, read> round: array<u32>;
// One per vertex.
@group(0) @binding(5) var<storage, read> normals_a: array<f32>;
@group(0) @binding(6) var<storage, read> normals_b: array<f32>;
@group(0) @binding(7) var<storage, read_write> moved: array<f32>;

const WIDTH: u32 = 10u;
const GROUP: u32 = 64u;
// The most groups in a row of a dispatch.
const ROW: u32 = 65535u;

fn point(p: u32) -> vec3<f32> {
    let i = p * 3u;
    let a = vec3<f32>(points_a[i], points_a[i + 1u], points_a[i + 2u]);
    let b = vec3<f32>(points_b[i], points_b[i + 1u], points_b[i + 2u]);
    return a + (b - a) * job.part;
}

fn own_normal(v: u32) -> vec3<f32> {
    let i = v * 3u;
    let a = vec3<f32>(normals_a[i], normals_a[i + 1u], normals_a[i + 2u]);
    let b = vec3<f32>(normals_b[i], normals_b[i + 1u], normals_b[i + 2u]);
    return a + (b - a) * job.part;
}

@compute @workgroup_size(64)
fn cs_film(@builtin(workgroup_id) group: vec3<u32>, @builtin(local_invocation_index) local: u32) {
    let v = (group.y * ROW + group.x) * GROUP + local;
    if v >= job.count {
        return;
    }
    let p = places[v];
    let at = point(p);
    var normal = vec3<f32>(0.0);
    if job.lit != 0u {
        normal = own_normal(v);
    } else {
        let pairs = job.points + 1u;
        for (var k = round[p]; k < round[p + 1u]; k++) {
            let a = point(round[pairs + 2u * k]) - at;
            let b = point(round[pairs + 2u * k + 1u]) - at;
            normal += cross(a, b);
        }
    }
    let here = vec4<f32>(at, 1.0);
    let position = vec3<f32>(dot(job.rows[0], here), dot(job.rows[1], here), dot(job.rows[2], here));
    var turned = vec3<f32>(dot(job.rows[3].xyz, normal), dot(job.rows[4].xyz, normal), dot(job.rows[5].xyz, normal));
    let long = dot(turned, turned);
    if long > 0.0 {
        turned = turned / sqrt(long);
    }
    let to = v * WIDTH;
    for (var k = 0u; k < 3u; k++) {
        moved[to + k] = position[k];
        moved[to + 3u + k] = turned[k];
    }
    moved[to + 6u] = 1.0;
    moved[to + 7u] = 0.0;
    moved[to + 8u] = 0.0;
    moved[to + 9u] = 1.0;
}

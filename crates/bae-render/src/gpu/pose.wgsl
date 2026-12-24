// A mesh of a model file at a moment of its animation: shape keys move its
// vertices, joints (nodes and bones) place them. What `Body::bent` does, into
// the vertices the drawing passes read.
//
// A vertex is ten numbers: position, normal, tangent and its side.

struct Job {
    // Vertices of the mesh, or of the shape key.
    count: u32,
    // How much of the shape key shows.
    amount: f32,
    // Whether shape keys have moved the vertices (they are in `moved` then).
    shaped: u32,
    // Whether the vertices have lists of joints.
    pulled: u32,
}

@group(0) @binding(0) var<uniform> job: Job;
@group(0) @binding(1) var<storage, read> rest: array<f32>;
@group(0) @binding(2) var<storage, read_write> moved: array<f32>;
// Six rows per joint: three of its matrix, three that turn normals.
@group(0) @binding(3) var<storage, read> joints: array<vec4<f32>>;
// Where each vertex's joints begin (and the end of the last), then pairs of a
// joint and the bits of its weight. For a shape key: per vertex its number,
// then the bits of how far its position and its normal move.
@group(0) @binding(4) var<storage, read> lists: array<u32>;

const WIDTH: u32 = 10u;
const GROUP: u32 = 64u;
// The most groups in a row of a dispatch.
const ROW: u32 = 65535u;

fn number(group: vec3<u32>, local: u32) -> u32 {
    return (group.y * ROW + group.x) * GROUP + local;
}

@compute @workgroup_size(64)
fn cs_shape(@builtin(workgroup_id) group: vec3<u32>, @builtin(local_invocation_index) local: u32) {
    let i = number(group, local);
    if i >= job.count {
        return;
    }
    let entry = i * 7u;
    let vertex = lists[entry] * WIDTH;
    for (var k = 0u; k < 6u; k++) {
        moved[vertex + k] += bitcast<f32>(lists[entry + 1u + k]) * job.amount;
    }
}

fn unit(v: vec3<f32>) -> vec3<f32> {
    let long = dot(v, v);
    if long > 0.0 {
        return v / sqrt(long);
    }
    return v;
}

@compute @workgroup_size(64)
fn cs_bend(@builtin(workgroup_id) group: vec3<u32>, @builtin(local_invocation_index) local: u32) {
    let v = number(group, local);
    if v >= job.count {
        return;
    }
    let at = v * WIDTH;
    var own: array<f32, 10>;
    for (var k = 0u; k < WIDTH; k++) {
        if job.shaped != 0u {
            own[k] = moved[at + k];
        } else {
            own[k] = rest[at + k];
        }
    }
    var rows: array<vec4<f32>, 6>;
    if job.pulled != 0u {
        let pairs = job.count + 1u;
        for (var pull = lists[v]; pull < lists[v + 1u]; pull++) {
            let joint = lists[pairs + 2u * pull] * 6u;
            let weight = bitcast<f32>(lists[pairs + 2u * pull + 1u]);
            for (var r = 0u; r < 6u; r++) {
                rows[r] += joints[joint + r] * weight;
            }
        }
    } else {
        for (var r = 0u; r < 6u; r++) {
            rows[r] = joints[r];
        }
    }
    let p = vec4<f32>(own[0], own[1], own[2], 1.0);
    let n = vec3<f32>(own[3], own[4], own[5]);
    let t = vec3<f32>(own[6], own[7], own[8]);
    let position = vec3<f32>(dot(rows[0], p), dot(rows[1], p), dot(rows[2], p));
    let normal = unit(vec3<f32>(dot(rows[3].xyz, n), dot(rows[4].xyz, n), dot(rows[5].xyz, n)));
    let tangent = unit(vec3<f32>(dot(rows[0].xyz, t), dot(rows[1].xyz, t), dot(rows[2].xyz, t)));
    for (var k = 0u; k < 3u; k++) {
        moved[at + k] = position[k];
        moved[at + 3u + k] = normal[k];
        moved[at + 6u + k] = tangent[k];
    }
    moved[at + 9u] = own[9];
}

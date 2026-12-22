//! Stroke segments and stackless bounding-volume hierarchy in pixel coordinates.
use crate::{effects::image_grid, params::Params};
use bae_model::{BezierPath, Value};
type Point = [f32; 2];
fn plus(a: Point, b: Point) -> Point {
    [a[0] + b[0], a[1] + b[1]]
}
fn minus(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1]]
}
fn mul(a: Point, s: f32) -> Point {
    [a[0] * s, a[1] * s]
}
fn length(a: Point) -> f32 {
    a[0].hypot(a[1])
}
fn unit(p: Point) -> Point {
    mul(p, length(p).max(1e-8).recip())
}
fn lerp(a: Point, b: Point, t: f32) -> Point {
    plus(a, mul(minus(b, a), t))
}
fn flatten(mask: &BezierPath, scale: f32) -> Vec<Point> {
    if !mask.is_consistent() || mask.vertices.len() < 2 {
        return Vec::new();
    }
    // Like the points, AE puts a mask's vertices on pixel centres.
    let pt = |v: [f64; 2]| v.map(|c| (c as f32 + 0.5) * scale);
    let tangent = |v: [f64; 2]| v.map(|c| c as f32 * scale);
    let mut path = vec![pt(mask.vertices[0])];
    let n = mask.vertices.len();
    for i in 0..if mask.closed { n } else { n - 1 } {
        let j = (i + 1) % n;
        let a = pt(mask.vertices[i]);
        let d = pt(mask.vertices[j]);
        let b = plus(a, tangent(mask.out_tangents[i]));
        let c = plus(d, tangent(mask.in_tangents[j]));
        let steps = if a == b && c == d {
            1
        } else {
            ((length(minus(b, a)) + length(minus(c, b)) + length(minus(d, c))) / 4.0)
                .ceil()
                .clamp(4.0, 128.0) as usize
        };
        for k in 1..=steps {
            let t = k as f32 / steps as f32;
            let x = lerp(a, b, t);
            let y = lerp(b, c, t);
            let z = lerp(c, d, t);
            path.push(lerp(lerp(x, y, t), lerp(y, z, t), t));
        }
    }
    path
}
#[derive(Clone, Copy)]
struct Line {
    a: Point,
    b: Point,
    phase: f32,
    /// The stroke's half width at `a`; it is the full radius at `b`.
    from: f32,
}
/// Each node contains its bounds, its segment, then [end index, leaf flag, hue, half width at the segment's start].
/// A rejected branch skips directly to its end; the GPU needs no traversal stack.
fn tree(lines: &[Line], radius: f32, nodes: &mut Vec<[f32; 12]>) -> [f32; 4] {
    let index = nodes.len();
    nodes.push([0.0; 12]);
    let bounds = if let [line] = lines {
        let b = [
            line.a[0].min(line.b[0]) - radius,
            line.a[1].min(line.b[1]) - radius,
            line.a[0].max(line.b[0]) + radius,
            line.a[1].max(line.b[1]) + radius,
        ];
        nodes[index][4..8].copy_from_slice(&[line.a[0], line.a[1], line.b[0], line.b[1]]);
        nodes[index][9] = 1.0;
        nodes[index][10] = line.phase;
        nodes[index][11] = line.from;
        b
    } else {
        let (left, right) = lines.split_at(lines.len() / 2);
        let l = tree(left, radius, nodes);
        let r = tree(right, radius, nodes);
        [
            l[0].min(r[0]),
            l[1].min(r[1]),
            l[2].max(r[2]),
            l[3].max(r[3]),
        ]
    };
    nodes[index][..4].copy_from_slice(&bounds);
    nodes[index][8] = nodes.len() as f32;
    bounds
}

pub(super) fn nodes(p: Params<'_>, spectrum: bool, radius: f32, reach: f32) -> Vec<[f32; 12]> {
    // Without sound AE draws every band and sample at 0: a flat line.
    let silence;
    let values = match p.value(bae_render::effect::AUDIO_VISUAL_VALUES) {
        Some(Value::FloatList(values)) if !values.is_empty() => values,
        _ => {
            let count = if spectrum {
                p.f(8).round().clamp(1.0, 4096.0)
            } else {
                2.0 * p.f(5).round().clamp(1.0, 44100.0)
            };
            silence = vec![0.0; count as usize];
            &silence
        }
    };
    let scale = p.p.scale as f32;
    // AE's points are pixel centres; one never set is where AE starts it on
    // the layer.
    let layer = image_grid::layer_rect(p.p);
    let origin = [f64::from(layer.x0), f64::from(layer.y0)];
    let point = |id| {
        p.def
            .param(id)
            .and_then(|d| p.render_point(d, origin, layer.size().map(f64::from)))
            .map_or([0.0; 2], |v| v.map(|c| c as f32 + 0.5 * scale))
    };
    let a = point(2);
    let b = point(3);
    let polar = spectrum && p.b(5);
    let (path, closed) = match p.value(bae_render::effect::AUDIO_VISUAL_PATH) {
        Some(Value::Bezier(mask)) => (flatten(mask, scale), mask.closed),
        _ => (vec![], false),
    };
    let mut distances = vec![0.0];
    for pair in path.windows(2) {
        distances.push(distances.last().copied().unwrap() + length(minus(pair[1], pair[0])));
    }
    let total = *distances.last().unwrap();
    // Where the value at `t` sits and which way side A points.
    let locate = |t: f32| {
        if polar {
            // Every band radiates from the start point, or the mask's first
            // vertex (the end point is unused): side A fans over the upper
            // half turn from -x to +x, side B mirrors it below.
            let angle = t * std::f32::consts::PI;
            (
                path.first().copied().unwrap_or(a),
                [-angle.cos(), -angle.sin()],
            )
        } else if path.len() > 1 && total > 0.0 {
            let s = t * total;
            let i = distances
                .partition_point(|&x| x <= s)
                .saturating_sub(1)
                .min(path.len() - 2);
            let pos = lerp(
                path[i],
                path[i + 1],
                (s - distances[i]) / (distances[i + 1] - distances[i]).max(1e-8),
            );
            let axis = unit(minus(path[i + 1], path[i]));
            (pos, [axis[1], -axis[0]])
        } else {
            let axis = unit(minus(b, a));
            (lerp(a, b, t), [axis[1], -axis[0]])
        }
    };
    let height = p.f(if spectrum { 9 } else { 6 }) as f32 * scale;
    let mode = p.popup(if spectrum { 20 } else { 15 });
    // 1 Side A, 2 Side B, 3 both; a polar spectrum always shows both.
    let side = match (spectrum, polar) {
        (true, true) => 3,
        (true, false) => p.popup(21),
        (false, _) => 1,
    };
    // The spectrum's bands; the waveform's samples, each a block's
    // `[min, max]`.
    let count = if spectrum {
        values.len()
    } else {
        values.len() / 2
    };
    // Hue Interpolation turns the hue band by band (back to the start with
    // Color Symmetry); Dynamic Hue Phase starts it at the loudest band.
    let along = |i: usize| {
        if p.b(19) {
            2.0 * i.min(count + 1 - i) as f32 / count as f32
        } else {
            i as f32 / count as f32
        }
    };
    let loudest = values
        .iter()
        .enumerate()
        .fold(0, |best, (i, v)| if *v > values[best] { i } else { best });
    let first_hue = if p.b(18) { along(loudest) } else { 0.0 };
    let turns = p.f(17) as f32 / 360.0;
    let seed = if spectrum { 0 } else { p.f(11) as u32 };
    let frame = p.p.frame_rate.time_to_frame(p.p.comp_time);
    let mut lines = Vec::with_capacity(count * 2);
    let mut chain = Vec::with_capacity(count);
    let mut back = Vec::new();
    for i in 0..count {
        // Round a closed mask the last band stops short of the first.
        let spans = if closed && path.len() > 1 && !polar {
            count
        } else {
            count.saturating_sub(1).max(1)
        };
        let t = i as f32 / spans as f32;
        let jitter = if seed > 0 && mode != 1 {
            let hash = (i as u32 ^ seed).wrapping_mul(2654435761);
            (hash as f32 / u32::MAX as f32 - 0.5) / count as f32
        } else {
            0.0
        };
        let (pos, n) = locate((t + jitter).clamp(0.0, 1.0));
        // AE's waveform: whole pixels downwards (half the Maximum Height for
        // ±1); an analog sample shows its block's max or min, alternating,
        // which one also flipping from frame to frame.
        let wave = |v: f64| (-0.5 * height * v as f32).trunc();
        let m = if spectrum {
            height * values[i] as f32
        } else if ((count - 1 - i) as i64 + frame).rem_euclid(2) == 0 {
            wave(values[2 * i + 1])
        } else {
            wave(values[2 * i])
        };
        let phase = if spectrum {
            (along(i) - first_hue) * turns
        } else {
            0.0
        };
        let up = plus(pos, mul(n, m));
        // A polar side B mirrors side A across the horizontal.
        let down = if polar {
            plus(pos, [n[0] * m, -n[1] * m])
        } else {
            plus(pos, mul(n, -m))
        };
        let line = |a, b| Line {
            a,
            b,
            phase,
            from: radius,
        };
        match mode {
            // A waveform sample's bar spans its block, min to max.
            1 if !spectrum => lines.push(line(
                plus(pos, mul(n, wave(values[2 * i]))),
                plus(pos, mul(n, wave(values[2 * i + 1]))),
            )),
            // A polar band is two spokes that narrow to a quarter pixel at the
            // start point.
            1 if polar => {
                for tip in [up, down] {
                    lines.push(Line {
                        from: 0.25 * scale,
                        ..line(pos, tip)
                    });
                }
            }
            1 => lines.push(match side {
                1 => line(pos, up),
                2 => line(pos, down),
                _ => line(down, up),
            }),
            2 => {
                chain.push(match side {
                    1 => line(up, up),
                    2 => line(down, down),
                    // Both sides: the line zigzags, even bands on side A; a
                    // polar line goes round side A, then back along side B.
                    _ if polar => {
                        back.push(line(down, down));
                        line(up, up)
                    }
                    _ if i % 2 == 0 => line(up, up),
                    _ => line(down, down),
                });
            }
            _ => {
                if side != 2 {
                    lines.push(line(up, up));
                }
                if side != 1 {
                    lines.push(line(down, down));
                }
            }
        }
    }
    // An analog line joins the tips; each segment takes its later tip's hue.
    if polar && !chain.is_empty() {
        let first = chain[0];
        chain.extend(back.into_iter().rev());
        chain.push(first);
    }
    if let [single] = chain[..] {
        lines.push(single);
    }
    for pair in chain.windows(2) {
        lines.push(Line {
            a: pair[0].a,
            b: pair[1].a,
            ..pair[1]
        });
    }
    let mut nodes = Vec::with_capacity(lines.len() * 2);
    if !lines.is_empty() {
        tree(&lines, reach, &mut nodes);
    }
    nodes
}

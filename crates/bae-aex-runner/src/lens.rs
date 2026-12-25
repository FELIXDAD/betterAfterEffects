//! What a plug-in draws over a 3D layer, put where the camera shows it.
//!
//! A plug-in gets the way from its layer to the composition as a matrix, and
//! many multiply by it as if there were no camera (Sapphire): with the whole
//! perspective they draw further off than with none. So the matrix it gets needs
//! no division, whether the plug-in divides or not, and what it drew on that
//! plane goes through the difference to what the camera sees, as does the
//! pointer the other way.

use bae_aex_host::ui::{DrawCmd, PathEl};

/// A point is a row before it, as everywhere in AE: `[x, y, 1]` times this is
/// `[x' w, y' w, w]`.
pub(crate) type Matrix = [[f64; 3]; 3];

pub(crate) fn affine([a, b, c, d, e, f]: [f64; 6]) -> Matrix {
    [[a, b, 0.0], [c, d, 0.0], [e, f, 1.0]]
}

/// First `a`, then `b`.
pub(crate) fn then(a: &Matrix, b: &Matrix) -> Matrix {
    std::array::from_fn(|i| std::array::from_fn(|j| (0..3).map(|k| a[i][k] * b[k][j]).sum::<f64>()))
}

pub(crate) fn inverse(m: &Matrix) -> Matrix {
    // The cofactors: rows and columns go round.
    let part = |i: usize, j: usize| {
        let at = |i: usize, j: usize| m[i % 3][j % 3];
        at(i + 1, j + 1) * at(i + 2, j + 2) - at(i + 1, j + 2) * at(i + 2, j + 1)
    };
    let det: f64 = (0..3).map(|j| m[0][j] * part(0, j)).sum();
    if det.abs() < 1e-12 {
        return affine([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
    }
    std::array::from_fn(|i| std::array::from_fn(|j| part(j, i) / det))
}

fn times([x, y]: [f64; 2], m: &Matrix) -> [f64; 3] {
    [0, 1, 2].map(|i| x * m[0][i] + y * m[1][i] + m[2][i])
}

/// Where `m` puts the point `at`.
pub(crate) fn place(at: [f64; 2], m: &Matrix) -> [f64; 2] {
    let [x, y, w] = times(at, m);
    [x / w, y / w]
}

/// The matrix nearest to `m` around the point `at` that needs no division.
pub(crate) fn without_camera(m: &Matrix, at: [f64; 2]) -> Matrix {
    let [x, y, w] = times(at, m);
    let there = [x / w, y / w];
    let along = |row: usize| [0, 1].map(|i| (m[row][i] - there[i] * m[row][2]) / w);
    let ([a, b], [c, d]) = (along(0), along(1));
    let from = |i: usize| there[i] - at[0] * [a, b][i] - at[1] * [c, d][i];
    affine([a, b, c, d, from(0), from(1)])
}

/// From where a plug-in draws with [`without_camera`]'s matrix, in the panel, to
/// where the camera shows it. `None`: there is no perspective.
pub(crate) fn lens(to_comp: &Matrix, at: [f64; 2], to_frame: &Matrix) -> Option<Matrix> {
    let [_, _, w] = times(at, to_comp);
    let flat = then(&without_camera(to_comp, at), to_frame);
    // As far away as the point is, everything is as large as it was.
    let seen = then(to_comp, to_frame).map(|row| row.map(|v| v / w));
    let lens = then(&inverse(&flat), &seen);
    let bends = lens[0][2].abs().max(lens[1][2].abs()) > 1e-9;
    (bends && lens.as_flattened().iter().all(|v| v.is_finite())).then_some(lens)
}

/// Nothing nearer to the camera shows, nor further away than one through this (1:
/// as far away as the middle).
const NEAR: f64 = 0.02;

/// Where the plug-in is to take the pointer to be that is at `at`: on what it
/// drew that shows there.
pub(crate) fn pointer(at: [i32; 2], lens: &Matrix) -> [i32; 2] {
    let [x, y, w] = times(at.map(f64::from), &inverse(lens));
    // (There is nothing of the layer's plane beyond its horizon.)
    [x, y].map(|v| (v / w.max(NEAR)).round() as i32)
}

/// `drawing`, seen through `lens`: outlines go where their points go, their
/// lines, text and images stay as large as they are.
pub(crate) fn through(drawing: Vec<DrawCmd>, lens: &Matrix) -> Vec<DrawCmd> {
    let mut now = affine([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
    let mut saved = Vec::new();
    let mut out = Vec::with_capacity(drawing.len());
    // (Text and images are turned as they are, and only moved.)
    let moved = |out: &mut Vec<DrawCmd>, now: &Matrix, anchor: [f64; 2], command| {
        let from = place(anchor, now);
        if times(from, lens)[2] < NEAR {
            return;
        }
        let to = place(from, lens);
        let mut there = *now;
        there[2][0] += to[0] - from[0];
        there[2][1] += to[1] - from[1];
        let [[a, b, _], [c, d, _], [e, f, _]] = there.map(|row| row.map(|v| v as f32));
        out.extend([
            DrawCmd::Save,
            DrawCmd::Transform([a, b, c, d, e, f]),
            command,
            DrawCmd::Restore,
        ]);
    };
    for command in drawing {
        let larger = (now[0][0] * now[1][1] - now[0][1] * now[1][0]).abs().sqrt() as f32;
        match command {
            DrawCmd::Save => {
                saved.push(now);
                out.push(DrawCmd::Save);
            }
            DrawCmd::Restore => {
                now = saved.pop().unwrap_or(now);
                out.push(DrawCmd::Restore);
            }
            DrawCmd::Transform(m) => now = then(&affine(m.map(f64::from)), &now),
            DrawCmd::Clip([left, top, right, bottom]) => {
                let path = [[left, top], [right, top], [right, bottom], [left, bottom]];
                let mut path = path.map(PathEl::Line).to_vec();
                path.push(PathEl::Close);
                // What is around it.
                let mut around = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
                for piece in outline(&path, &now, lens, true) {
                    if let PathEl::Move([x, y]) | PathEl::Line([x, y]) = piece {
                        let [l, t, r, b] = around;
                        around = [l.min(x), t.min(y), r.max(x), b.max(y)];
                    }
                }
                let nothing = around[0] > around[2];
                out.push(DrawCmd::Clip(if nothing { [0.0; 4] } else { around }));
            }
            DrawCmd::Fill {
                path,
                color,
                even_odd,
            } => out.push(DrawCmd::Fill {
                path: outline(&path, &now, lens, true),
                color,
                even_odd,
            }),
            DrawCmd::Stroke {
                path,
                color,
                width,
                dashes,
            } => out.push(DrawCmd::Stroke {
                path: outline(&path, &now, lens, false),
                color,
                width: width * larger,
                dashes: dashes.into_iter().map(|v| v * larger).collect(),
            }),
            DrawCmd::Text { origin, .. } => {
                moved(&mut out, &now, origin.map(f64::from), command);
            }
            DrawCmd::Image {
                origin: [x, y],
                size: [w, h],
                scale,
                ..
            } => {
                let half = |v: u32| f64::from(v) * f64::from(scale) / 2.0;
                let middle = [f64::from(x) + half(w), f64::from(y) + half(h)];
                moved(&mut out, &now, middle, command);
            }
        }
    }
    out
}

/// `path`, drawn with `now`, through `lens`: in straight pieces, without what is
/// behind the camera. `whole`: what is left of an outline stays one, to be filled.
fn outline(path: &[PathEl], now: &Matrix, lens: &Matrix, whole: bool) -> Vec<PathEl> {
    let to_lens = then(now, lens);
    let seen = |p: [f64; 2]| times(p, &to_lens);
    let mut out = Vec::new();
    for (mut line, closed) in lines(path) {
        if closed {
            line.push(line[0]);
        }
        let line: Vec<_> = line.into_iter().map(seen).collect();
        let whole_line = line.iter().all(|p| p[2] >= NEAR);
        let (mut on, mut first) = (false, true);
        let mut to = |out: &mut Vec<PathEl>, [x, y, w]: [f64; 3], on: &mut bool| {
            let at = [(x / w) as f32, (y / w) as f32];
            let begins = !std::mem::replace(on, true) && !(whole && !first);
            first = false;
            out.push(match begins {
                true => PathEl::Move(at),
                false => PathEl::Line(at),
            });
        };
        let begun = out.len();
        for (i, p) in line.iter().enumerate() {
            let before = i.checked_sub(1).map(|i| line[i]);
            if let Some(q) = before.filter(|q| (q[2] < NEAR) != (p[2] < NEAR)) {
                let t = (NEAR - q[2]) / (p[2] - q[2]);
                let [x, y, _] = [0, 1, 2].map(|i| q[i] + (p[i] - q[i]) * t);
                to(&mut out, [x, y, NEAR], &mut on);
            }
            match p[2] >= NEAR {
                true => to(&mut out, *p, &mut on),
                false => on = false,
            }
        }
        if closed && out.len() > begun && (whole || whole_line) {
            // (Its last point is its first again.)
            if whole_line {
                out.pop();
            }
            out.push(PathEl::Close);
        }
    }
    out
}

/// The outlines of a path in straight pieces, and whether they are closed.
fn lines(path: &[PathEl]) -> Vec<(Vec<[f64; 2]>, bool)> {
    let mut all: Vec<(Vec<[f64; 2]>, bool)> = Vec::new();
    let mut begun = false;
    for piece in path {
        if matches!(piece, PathEl::Close) {
            if let Some(last) = all.last_mut().filter(|_| begun) {
                last.1 = true;
            }
            begun = false;
            continue;
        }
        if !begun || matches!(piece, PathEl::Move(_)) {
            all.push((Vec::new(), false));
            begun = true;
        }
        let Some((line, _)) = all.last_mut() else {
            continue;
        };
        match *piece {
            PathEl::Move(to) | PathEl::Line(to) => line.push(to.map(f64::from)),
            PathEl::Curve(points) => {
                const PIECES: i32 = 24;
                let [a, b, to] = points.map(|p| p.map(f64::from));
                let from = line.last().copied().unwrap_or(a);
                if line.is_empty() {
                    line.push(from);
                }
                line.extend((1..=PIECES).map(|i| {
                    let t = f64::from(i) / f64::from(PIECES);
                    let s = 1.0 - t;
                    [0, 1].map(|i| {
                        s * s * s * from[i]
                            + 3.0 * s * t * (s * a[i] + t * b[i])
                            + t * t * t * to[i]
                    })
                }));
            }
            PathEl::Arc {
                center,
                radius,
                start,
                sweep,
            } => {
                let pieces = (sweep.abs() / 3.0).ceil().clamp(1.0, 240.0) as i32;
                line.extend((0..=pieces).map(|i| {
                    let at = f64::from(start) + f64::from(sweep) * f64::from(i) / f64::from(pieces);
                    let (sin, cos) = at.to_radians().sin_cos();
                    let r = f64::from(radius);
                    [
                        f64::from(center[0]) + r * cos,
                        f64::from(center[1]) + r * sin,
                    ]
                }));
            }
            PathEl::Close => {}
        }
    }
    all.retain(|(line, _)| !line.is_empty());
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A layer of 320 by 180, turned by 50 degrees, and the panel at 200 %.
    fn turned() -> (Matrix, Matrix) {
        let (sin, cos) = 50f64.to_radians().sin_cos();
        let g = sin / 444.4;
        let w = 1.0 - 160.0 * g;
        let to_comp = [
            [160.0 * g + cos, 90.0 * g, g],
            [0.0, 1.0, 0.0],
            [160.0 * (w - cos), 90.0 * w - 90.0, w],
        ];
        (to_comp, affine([2.0, 0.0, 0.0, 2.0, 0.0, 0.0]))
    }

    fn near(a: [f64; 2], b: [f64; 2]) -> bool {
        (a[0] - b[0]).hypot(a[1] - b[1]) < 0.01
    }

    /// What is drawn with the matrix that knows no camera ends where the camera
    /// shows it, however far from the middle, and the pointer goes the other way.
    #[test]
    fn a_drawing_goes_where_the_camera_shows_it() {
        let (to_comp, to_frame) = turned();
        let middle = [160.0, 90.0];
        let lens = lens(&to_comp, middle, &to_frame).unwrap();
        let flat = then(&without_camera(&to_comp, middle), &to_frame);
        let seen = then(&to_comp, &to_frame);
        for at in [middle, [0.0, 0.0], [320.0, 20.0], [90.0, 170.0]] {
            let drawn = place(at, &flat).map(|v| v as f32);
            let command = DrawCmd::Stroke {
                path: vec![PathEl::Move([0.0; 2]), PathEl::Line([1.0, 0.0])],
                color: [1.0; 4],
                width: 1.0,
                dashes: Vec::new(),
            };
            // (Moved there by the plug-in's own transform.)
            let drawing = vec![
                DrawCmd::Save,
                DrawCmd::Transform([1.0, 0.0, 0.0, 1.0, drawn[0], drawn[1]]),
                command,
                DrawCmd::Restore,
            ];
            let out = through(drawing, &lens);
            let [
                DrawCmd::Save,
                DrawCmd::Stroke { path, .. },
                DrawCmd::Restore,
            ] = &out[..]
            else {
                panic!("{out:?}");
            };
            let PathEl::Move(there) = path[0] else {
                panic!("{path:?}");
            };
            assert!(near(there.map(f64::from), place(at, &seen)), "{at:?}");
            let shown = place(at, &seen).map(|v| v.round() as i32);
            let [x, y] = pointer(shown, &lens);
            let [there_x, there_y] = place(at, &flat);
            // (The pointer is on whole points.)
            let off = (f64::from(x) - there_x).hypot(f64::from(y) - there_y);
            assert!(off < 2.0, "{at:?}: {off}");
        }
        let far = near(place([0.0, 0.0], &flat), place([0.0, 0.0], &seen));
        assert!(!far, "the camera makes a difference");
        // Without one there is nothing to do.
        let still = affine([1.5, 0.2, -0.2, 1.5, 10.0, 4.0]);
        assert!(super::lens(&still, middle, &to_frame).is_none());
        // The pointer crosses the horizon: it stays on the same side.
        let horizon = [[1.0, 0.0, 0.01], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        let [near_it, beyond] = [90, 150].map(|x| pointer([x, 0], &horizon)[0]);
        assert!(near_it > 90 && beyond >= near_it, "{near_it} {beyond}");
    }

    /// A line that ends behind the camera ends at it; an area stays one.
    #[test]
    fn nothing_is_drawn_from_behind_the_camera() {
        // Twice as far to the left is at the camera.
        let lens = [[1.0, 0.0, 0.01], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        let square = [[-200.0, 0.0], [0.0, 0.0], [0.0, 50.0], [-200.0, 50.0]];
        let mut path = vec![PathEl::Move(square[0])];
        path.extend(square[1..].iter().map(|p| PathEl::Line(*p)));
        path.push(PathEl::Close);
        let now = affine([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
        let area = outline(&path, &now, &lens, true);
        let begins = |p: &[PathEl]| p.iter().filter(|e| matches!(e, PathEl::Move(_))).count();
        assert_eq!(begins(&area), 1);
        assert_eq!(area.last(), Some(&PathEl::Close));
        let line = outline(&path, &now, &lens, false);
        assert_eq!(begins(&line), 1, "{line:?}");
        assert_ne!(line.last(), Some(&PathEl::Close));
        for piece in area.iter().chain(&line) {
            if let PathEl::Move([x, y]) | PathEl::Line([x, y]) = piece {
                assert!(*x <= 0.0 && *y >= 0.0, "{piece:?}");
            }
        }
        let behind = outline(
            &[PathEl::Move([-300.0, 0.0]), PathEl::Line([-200.0, 0.0])],
            &now,
            &lens,
            false,
        );
        assert!(behind.is_empty());
    }

    /// Curves and circles keep their shape.
    #[test]
    fn curves_stay_curves() {
        let circle = PathEl::Arc {
            center: [10.0, 20.0],
            radius: 5.0,
            start: 0.0,
            sweep: 360.0,
        };
        let all = lines(&[circle, PathEl::Close]);
        let [(points, true)] = &all[..] else {
            panic!("{all:?}");
        };
        assert!(points.len() > 100);
        for [x, y] in points {
            assert!(((x - 10.0).hypot(y - 20.0) - 5.0).abs() < 1e-6);
        }
        let curve = PathEl::Curve([[0.0, 10.0], [10.0, 10.0], [10.0, 0.0]]);
        let all = lines(&[PathEl::Move([0.0, 0.0]), curve]);
        let (points, closed) = &all[0];
        assert!(!closed && near(points[points.len() / 2], [5.0, 7.5]));
        assert_eq!(points.last(), Some(&[10.0, 0.0]));
    }
}

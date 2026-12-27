use super::*;

#[test]
fn a_path_moves_with_its_tangents() {
    let square = BezierPath {
        vertices: vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]],
        in_tangents: vec![[0.0, 0.0], [0.0, -2.0], [0.0, 0.0], [0.0, 0.0]],
        out_tangents: vec![[2.0, 0.0], [0.0, 0.0], [0.0, 0.0], [0.0, 0.0]],
        closed: true,
        ..Default::default()
    };
    // Turned 90° about the origin, doubled, moved by (5, 7).
    let warp = DMat3::from_scale_angle_translation(
        DVec2::splat(2.0),
        std::f64::consts::FRAC_PI_2,
        DVec2::new(5.0, 7.0),
    );
    let path = moved(&square, &warp);
    let close = |a: [f64; 2], b: [f64; 2]| DVec2::from(a).distance(DVec2::from(b)) < 1e-9;
    assert!(close(path.vertices[1], [5.0, 27.0]), "{path:?}");
    assert!(close(path.out_tangents[0], [0.0, 4.0]), "{path:?}");
}

/// Waves of many sizes and directions, and a plain place in the middle.
fn light(p: DVec2) -> f64 {
    let waves = (0..8).map(|i| {
        let i = f64::from(i);
        let (sin, cos) = (i * 2.4).sin_cos();
        ((p.x * cos + p.y * sin) * std::f64::consts::TAU / (9.0 + 3.0 * i * i) + i).sin()
    });
    let plain = 1.0 / (1.0 + (-(p.length() - 40.0) / 4.0).exp());
    0.45 + 0.04 * plain * waves.sum::<f64>()
}

/// What is at `p` of the reference is at `warp(p)`; `front` hides it.
fn seen(warp: DMat3, front: impl Fn(DVec2) -> bool) -> Picture {
    let back = warp.inverse();
    let size = [320, 280];
    let pixels = (0..size[0] * size[1]).map(|n| {
        let p = DVec2::new((n % size[0]) as f64 + 0.5, (n / size[0]) as f64 + 0.5)
            - DVec2::new(150.0, 130.0);
        let light = if front(p) {
            0.4 + 0.2 * light(p * 1.7 + 90.0)
        } else {
            // Brighter and with more contrast than it was.
            1.2 * light(point(&back, p)) - 0.05
        };
        light as f32
    });
    Picture::new(DVec2::new(-150.0, -130.0), 1.0, size, pixels.collect()).unwrap()
}

fn rectangle([x, y]: [f64; 2]) -> BezierPath {
    BezierPath {
        vertices: vec![[-x, -y], [x, -y], [x, y], [-x, y]],
        in_tangents: vec![[0.0; 2]; 4],
        out_tangents: vec![[0.0; 2]; 4],
        closed: true,
        ..Default::default()
    }
}

/// How far the corners are off, the farthest.
fn off(found: &DMat3, real: &DMat3, path: &BezierPath) -> f64 {
    let far = |p: &[f64; 2]| {
        let p = DVec2::from(*p);
        point(found, p).distance(point(real, p))
    };
    path.vertices.iter().map(far).fold(0.0, f64::max)
}

#[test]
fn every_method_follows_its_own_motion() {
    let path = rectangle([80.0, 55.0]);
    let of = |a: [f64; 9]| DMat3::from_cols_array(&a);
    let moves = [
        (
            MaskMethod::Position,
            of([1., 0., 0., 0., 1., 0., 17.3, -9.6, 1.]),
        ),
        (
            MaskMethod::PositionRotation,
            DMat3::from_translation(DVec2::new(8.0, 5.5)) * DMat3::from_angle(0.12),
        ),
        (
            MaskMethod::PositionScaleRotation,
            DMat3::from_scale_angle_translation(DVec2::splat(1.15), -0.1, DVec2::new(-12.0, 7.7)),
        ),
        (
            MaskMethod::PositionScaleRotationSkew,
            of([1.06, 0.05, 0., -0.08, 0.95, 0., 9.0, 4.2, 1.]),
        ),
        (
            MaskMethod::Perspective,
            of([1.04, 0.03, 4e-4, -0.05, 0.97, -3e-4, 6.0, -8.3, 1.]),
        ),
    ];
    for (method, real) in moves {
        let first = seen(DMat3::IDENTITY, |_| false);
        let mut mask = Followed::new(&path, method.freedom(), first).unwrap();
        let place = mask.follow(Some(seen(real, |_| false)));
        let off = off(&place.moved, &real, &path);
        assert!(
            off < 0.1 && place.sure > 95.0,
            "{method:?}: {off} {}",
            place.sure
        );
    }
}

/// Nothing adds up, something that passes in front, fast or slowly, does not take the mask
/// along, and behind it it is found again.
#[test]
fn a_mask_does_not_slide_and_comes_back() {
    let path = rectangle([70.0, 50.0]);
    let real = |n: f64| {
        DMat3::from_scale_angle_translation(
            DVec2::splat(1.0 + 0.002 * n),
            0.15 * (n * 0.05).sin(),
            DVec2::new(40.0 * (n * 0.04).sin(), 0.3 * n - 10.0 * (n * 0.09).sin()),
        )
    };
    for (half, speed, frames) in [(100.0, 16.0, 55), (100.0, 5.0, 120), (40.0, 8.0, 75)] {
        let start = seen(real(0.0), |_| false);
        let mut mask = Followed::new(&path, Freedom::Scale, start).unwrap();
        let mut last = f64::MAX;
        for n in 1..=frames {
            let bar = speed * f64::from(n) - 300.0;
            let shown = seen(real(f64::from(n)), |p| (p.x - bar).abs() < half);
            let place = mask.follow(Some(shown));
            last = off(&place.moved, &real(f64::from(n)), &path);
            let most = if place.sure > 80.0 { 4.0 } else { 12.0 };
            assert!(
                last < most || place.sure == 0.0,
                "bar of {half} by {speed}, frame {n}: {last}, sure {}",
                place.sure
            );
        }
        assert!(last < 0.3, "bar of {half} by {speed}: {last} in the end");
    }
}

/// Half of what is in the mask lies farther behind and moves on at another pace: what it
/// began as is gone in the end, and it is still where it was.
#[test]
fn what_changes_slowly_is_not_lost() {
    let path = rectangle([60.0, 45.0]);
    let shown = |n: i32| {
        let n = f64::from(n);
        let real = DMat3::from_translation(DVec2::new(1.5 * n, 0.0));
        let behind = |p: DVec2| 0.5 * light(p - DVec2::new(0.4 * n, 0.0) + 70.0) + 0.2;
        let pixels = (0..320 * 280).map(|i| {
            let p = DVec2::new((i % 320) as f64 + 0.5, (i / 320) as f64 + 0.5)
                - DVec2::new(150.0, 130.0);
            let own = p - DVec2::new(1.5 * n, 0.0);
            // Its trunk is itself, both sides of it are what is behind.
            let light = if own.x.abs() < 32.0 {
                light(own * 1.3 - 60.0)
            } else {
                behind(p)
            };
            light as f32
        });
        let size = [320, 280];
        let picture = Picture::new(DVec2::new(-150.0, -130.0), 1.0, size, pixels.collect());
        (real, picture.unwrap())
    };
    let mut mask = Followed::new(&path, Freedom::Move, shown(0).1).unwrap();
    for n in 1..=50 {
        let (real, picture) = shown(n);
        let place = mask.follow(Some(picture));
        let off = off(&place.moved, &real, &path);
        assert!(
            off < 2.0 && place.sure > 0.0,
            "frame {n}: {off}, sure {}",
            place.sure
        );
    }
}

/// It is followed as long as a good part of it is in the picture.
#[test]
fn a_mask_leaves_the_picture() {
    let path = rectangle([50.0, 40.0]);
    let mut mask = Followed::new(&path, Freedom::Scale, seen(DMat3::IDENTITY, |_| false)).unwrap();
    for n in 1..=16 {
        // The picture ends at 170.
        let real = DMat3::from_translation(DVec2::new(9.5 * f64::from(n), f64::from(n)));
        let place = mask.follow(Some(seen(real, |_| false)));
        let off = off(&place.moved, &real, &path);
        assert!(
            off < 0.5 && place.sure > 0.0,
            "frame {n}: {off}, sure {}",
            place.sure
        );
    }
}

#[test]
fn a_mask_outside_the_picture_is_not_seen() {
    let path = rectangle([70.0, 50.0]);
    let start = seen(DMat3::IDENTITY, |_| false);
    let mut mask = Followed::new(&path, Freedom::Move, start).unwrap();
    assert_eq!(mask.follow(None).sure, 0.0);
    assert_eq!(mask.moved, DMat3::IDENTITY);
}

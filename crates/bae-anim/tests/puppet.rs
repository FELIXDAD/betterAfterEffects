//! The Puppet effect's deformation against After Effects 26.2.1: a 200 × 100
//! layer whose color says where each pixel came from, with pins at (180, 50),
//! (100, 50), (20, 50) and, in the second project, (60, 20). The fixtures are
//! the `fpms` and `PEdt` chunks AE stored for them, the last one the Legacy
//! engine's `fpms`.

use bae_anim::puppet::{Mesh, Pin, PinKind, Rig, legacy_mesh_of_ae, point_at, rig_of_ae};
use glam::DVec2;

const THREE: &[u8] = include_bytes!("fixtures/puppet_three_pins.bin");
const FOUR: &[u8] = include_bytes!("fixtures/puppet_four_pins.bin");
const LEGACY: &[u8] = include_bytes!("fixtures/puppet_legacy.bin");
const PLACES: [[f64; 2]; 4] = [[180.0, 50.0], [100.0, 50.0], [20.0, 50.0], [60.0, 20.0]];

fn pins(to: &[[f64; 2]]) -> Vec<Pin> {
    to.iter()
        .zip(PLACES)
        .map(|(to, rest)| Pin {
            kind: PinKind::Position,
            rest: rest.into(),
            position: (*to).into(),
            scale: 100.0,
            rotation: 0.0,
            amount: 0.3,
            extent: 15.0,
            in_front: 0.0,
        })
        .collect()
}

fn turned(mut pins: Vec<Pin>, kind: PinKind) -> Vec<Pin> {
    (pins[1].kind, pins[1].rotation, pins[1].scale) = (kind, 40.0, 150.0);
    pins
}

/// Where the point `p` of the layer goes. Both as `sampleImage` counts, which
/// read them in AE: from the middle of the first pixel.
fn moved(mesh: &Mesh, to: &[DVec2], p: [f64; 2]) -> DVec2 {
    let p = DVec2::from(p) + 0.5;
    mesh.tris
        .iter()
        .find_map(|t| {
            let [a, b, c] = t.map(|v| mesh.rest[v as usize]);
            let area = (b - a).perp_dot(c - a);
            let v = (p - a).perp_dot(c - a) / area;
            let w = (b - a).perp_dot(p - a) / area;
            let [a, b, c] = t.map(|v| to[v as usize]);
            (v >= 0.0 && w >= 0.0 && v + w <= 1.0).then(|| a * (1.0 - v - w) + b * v + c * w - 0.5)
        })
        .expect("a point on the mesh")
}

/// From (layer pixels) and to, as AE draws them.
type Drawn<'a> = &'a [([f64; 2], [f64; 2])];

struct Case<'a> {
    name: &'a str,
    data: &'a [u8],
    pins: Vec<Pin>,
    refinement: f64,
    drawn: Drawn<'a>,
}

fn cases() -> Vec<Case<'static>> {
    let bent = [[180.0, 50.0], [100.0, 90.0], [20.0, 50.0]];
    let round = |by: f64| {
        let (sin, cos) = 175f64.to_radians().sin_cos();
        [100.0 + by * cos, 50.0 + by * sin]
    };
    vec![
        Case {
            name: "position pins",
            data: THREE,
            pins: pins(&bent),
            refinement: 20.0,
            drawn: &[
                ([59.497, 29.5981], [62.5, 54.5]),
                ([189.9043, 25.1932], [180.5, 26.5]),
                ([145.3888, 20.8125], [140.5, 44.5]),
                ([10.1409, 80.4441], [0.5, 78.5]),
                ([14.0624, 61.3732], [10.5, 60.5]),
                ([113.3702, 22.5325], [112.5, 58.5]),
                ([162.608, 40.433], [160.5, 52.5]),
                ([50.4103, 74.2432], [44.5, 92.5]),
            ],
        },
        Case {
            name: "a bend pin",
            data: THREE,
            pins: turned(pins(&bent), PinKind::Bend),
            refinement: 8.0,
            drawn: &[
                ([47.6465, 7.7893], [62.5, -3.5]),
                ([170.6423, 53.0086], [170.5, 56.5]),
                ([27.9205, 83.5682], [20.5, 74.5]),
                ([74.8208, 48.3154], [74.5, 38.5]),
                ([121.6288, 14.1515], [146.5, 20.5]),
                ([24.5051, 31.2947], [26.5, 26.5]),
                ([72.9315, 91.8345], [44.5, 86.5]),
                ([60.5744, 43.7243], [62.5, 32.5]),
            ],
        },
        Case {
            name: "an advanced pin",
            data: THREE,
            pins: turned(pins(&bent), PinKind::Advanced),
            refinement: 8.0,
            drawn: &[
                ([172.4771, 70.3382], [176.5, 80.5]),
                ([58.2009, 39.4876], [62.5, 50.5]),
                ([105.1047, 36.3926], [116.5, 74.5]),
                ([98.2831, 19.0998], [122.5, 50.5]),
                ([107.7869, 87.7175], [80.5, 128.5]),
                ([106.5916, 45.4186], [110.5, 86.5]),
                ([48.7144, 86.595], [26.5, 92.5]),
                ([3.4071, 68.4675], [-3.5, 56.5]),
            ],
        },
        // Mesh Rotation Refinement 15 goes round 26 times.
        Case {
            name: "turned over",
            data: THREE,
            pins: pins(&[round(80.0), round(0.0), round(-80.0)]),
            refinement: 15.0,
            drawn: &[
                ([46.987, 64.0338], [150.5, 30.5]),
                ([126.6784, 70.882], [70.5, 30.5]),
                ([130.271, 31.0331], [70.5, 70.5]),
                ([86.8599, 67.4829], [110.5, 30.5]),
                ([50.6063, 24.1831], [150.5, 70.5]),
                ([90.403, 27.6333], [110.5, 70.5]),
                ([10.8164, 20.5721], [190.5, 70.5]),
                ([166.4424, 74.4007], [30.5, 30.5]),
            ],
        },
        Case {
            name: "four pins",
            data: FOUR,
            pins: pins(&[bent[0], bent[1], bent[2], [60.0, -20.0]]),
            refinement: 7.0,
            drawn: &[
                ([140.254, 47.0694], [140.5, 68.5]),
                ([96.2513, 14.4397], [98.5, 20.5]),
                ([57.1756, 24.8007], [56.5, -9.5]),
                ([85.239, 23.1562], [86.5, 20.5]),
                ([69.3938, 36.7504], [68.5, 26.5]),
                ([63.8302, 38.98], [62.5, 26.5]),
                ([172.5982, 33.7153], [170.5, 38.5]),
                ([8.5554, 41.3326], [8.5, 38.5]),
            ],
        },
    ]
}

/// The farthest a point is from where AE drew it.
fn off(rig: &Rig, case: &Case<'_>) -> f64 {
    let to = rig.pose(&case.pins, case.refinement);
    case.drawn
        .iter()
        .map(|(from, there)| moved(&rig.mesh, &to, *from).distance((*there).into()))
        .fold(0.0, f64::max)
}

#[test]
fn aes_meshes_deform_as_in_ae() {
    for case in cases() {
        let rig = rig_of_ae(case.data, &case.pins, 200.0).expect(case.name);
        let off = off(&rig, &case);
        assert!(off < 0.005, "{}: {off} px off", case.name);
    }
}

/// The same meshes with weights BAE works out, and a plain grid.
#[test]
fn meshes_bound_in_bae_come_close() {
    for case in cases() {
        let mesh_only = case.data.len() - 8 - solver_size(case.data);
        let rig = rig_of_ae(&case.data[..mesh_only], &case.pins, 200.0).expect(case.name);
        let same_mesh = off(&rig, &case);
        assert!(same_mesh < 1.5, "{}: {same_mesh} px off", case.name);
        let grid = off(&Rig::new(grid(), &case.pins), &case);
        assert!(grid < 2.5, "{} on a grid: {grid} px off", case.name);
    }
}

fn solver_size(data: &[u8]) -> usize {
    let mesh = u32::from_be_bytes(data[4..8].try_into().unwrap()) as usize;
    data.len() - 16 - mesh
}

fn grid() -> Mesh {
    let (columns, rows) = (20u32, 10u32);
    let rest = (0..=rows)
        .flat_map(|y| (0..=columns).map(move |x| (x, y)))
        .map(|(x, y)| DVec2::new(f64::from(x) / 20.0 * 209.0, f64::from(y) / 10.0 * 109.0) - 4.5)
        .collect();
    let tris = (0..rows)
        .flat_map(|y| (0..columns).map(move |x| y * (columns + 1) + x))
        .flat_map(|a| {
            [
                [a, a + 1, a + columns + 2],
                [a, a + columns + 2, a + columns + 1],
            ]
        })
        .collect();
    Mesh { rest, tris }
}

#[test]
fn data_for_other_pins_is_not_used() {
    let mut own = pins(&[[180.0, 50.0], [100.0, 90.0], [20.0, 50.0]]);
    assert!(
        rig_of_ae(THREE, &own[..2], 200.0).is_none(),
        "a pin removed"
    );
    own[1].rest.x += 1.0;
    assert!(rig_of_ae(THREE, &own, 200.0).is_none(), "a pin elsewhere");
    for cut in [0, 7, 100, 9000, THREE.len() - 40] {
        assert!(rig_of_ae(&THREE[..cut], &own, 200.0).is_none(), "{cut}");
    }
}

/// Parts of a mesh that do not touch: pins only move the one they are on. One
/// pin moves its part as it is.
#[test]
fn a_pin_moves_only_its_part() {
    let mut mesh = grid();
    mesh.tris
        .retain(|t| t.iter().all(|v| v % 21 < 8) || t.iter().all(|v| v % 21 > 12));
    let mut pin = pins(&[[185.0, 57.0]]);
    let rig = Rig::new(mesh, &pin);
    let to = rig.pose(&pin, 20.0);
    for (rest, to) in rig.mesh.rest.iter().zip(&to) {
        let by = if rest.x > 125.0 {
            DVec2::new(5.0, 7.0)
        } else {
            DVec2::ZERO
        };
        assert!(to.distance(*rest + by) < 1e-6, "{rest} went to {to}");
    }
    // A Bend pin by itself turns it about where it is.
    (pin[0].kind, pin[0].position, pin[0].rotation) = (PinKind::Bend, pin[0].rest, 90.0);
    let to = rig.pose(&pin, 20.0);
    let v = rig.mesh.rest.iter().position(|v| v.x > 200.0).unwrap();
    let want = pin[0].rest + (rig.mesh.rest[v] - pin[0].rest).perp();
    assert!(to[v].distance(want) < 1e-6, "{} instead of {want}", to[v]);
}

/// Folded over, what AE shows where two parts of the layer meet: without an
/// Overlap pin, with one at (170, 50) that puts what is near it behind, and
/// with one at (30, 50) that brings what is near it to the front.
#[test]
fn folds_cover_each_other_as_in_ae() {
    let overlap = |x: f64, in_front: f64| Pin {
        kind: PinKind::Overlap,
        position: DVec2::new(x, 50.0),
        extent: 30.0,
        in_front,
        ..pins(&[[0.0; 2]])[0]
    };
    // Where, and what of the layer is there.
    let cases: [(Option<Pin>, Drawn<'_>); 3] = [
        (
            None,
            &[
                ([32.5, 56.5], [159.303, 85.3714]),
                ([20.5, 60.5], [166.2438, 90.1109]),
                ([40.5, 64.5], [164.1363, 62.9601]),
                ([48.5, 52.5], [152.5917, 75.087]),
            ],
        ),
        (
            Some(overlap(170.0, -1.0)),
            &[
                ([17.5, 62.5], [168.9511, 89.6654]),
                ([56.5, 47.5], [145.9966, 76.2375]),
                ([17.5, 65.5], [171.8433, 85.054]),
                ([17.5, 59.5], [166.0589, 94.2769]),
                ([35.5, 59.5], [27.698, 76.9136]),
                ([20.5, 68.5], [10.0349, 72.3689]),
                ([32.5, 77.5], [18.9102, 90.8377]),
                ([32.5, 80.5], [17.8616, 93.7041]),
            ],
        ),
        (
            Some(overlap(30.0, 80.0)),
            &[
                ([26.5, 80.5], [179.0197, 57.7272]),
                ([56.5, 41.5], [134.5055, 94.1551]),
                ([47.5, 59.5], [159.035, 63.5463]),
                ([23.5, 89.5], [190.3491, 58.9081]),
                ([32.5, 65.5], [22.9831, 79.4273]),
                ([20.5, 65.5], [11.3724, 69.3023]),
                ([14.5, 68.5], [3.1786, 70.0653]),
                ([29.5, 53.5], [24.3252, 63.8387]),
            ],
        ),
    ];
    for (over, shown) in cases {
        let mut pins = pins(&[[30.0, 85.0], [110.0, 5.0], [20.0, 50.0]]);
        pins.extend(over);
        let rig = rig_of_ae(THREE, &pins, 200.0).unwrap();
        let to = rig.pose(&pins, 8.0);
        let order = rig.drawing_order(&pins);
        for (at, from) in shown {
            let top = point_at(&rig.mesh, &to, &order, DVec2::from(*at) + 0.5);
            let top = top.expect("a point on the mesh") - 0.5;
            assert!(
                top.distance((*from).into()) < 0.02,
                "{over:?} {at:?}: {top}"
            );
        }
    }
}

/// The Legacy engine: the vertices closest to the pins hold them, Starch pins
/// stiffen what is around them.
#[test]
fn the_legacy_engine_deforms_as_in_ae() {
    let starch = |amount: f64, extent: f64| Pin {
        kind: PinKind::Starch,
        position: DVec2::new(60.0, 50.0),
        amount,
        extent,
        ..pins(&[[0.0; 2]])[0]
    };
    let cases: [(Vec<Pin>, Drawn<'_>); 5] = [
        (
            vec![],
            &[
                ([64.0654, 42.0725], [60.5, 65.5]),
                ([96.6735, 90.1965], [95.5, 120.5]),
                ([60.6271, 89.2809], [50.5, 110.5]),
                ([193.8699, 49.7575], [180.5, 45.5]),
                ([163.8089, 68.2057], [165.5, 80.5]),
                ([108.548, 95.1871], [110.5, 125.5]),
                ([133.335, 66.3923], [135.5, 95.5]),
                ([120.8648, 85.6523], [125.5, 115.5]),
            ],
        ),
        (
            vec![starch(1.0, 60.0)],
            &[
                ([93.6184, 31.5531], [95.5, 60.5]),
                ([153.4168, 89.8621], [155.5, 110.5]),
                ([171.4826, 93.3869], [180.5, 100.5]),
                ([75.7008, 22.952], [80.5, 45.5]),
                ([6.0262, 87.7328], [-9.5, 80.5]),
                ([122.4853, 82.2393], [110.5, 115.5]),
                ([164.0772, 75.8751], [165.5, 90.5]),
                ([125.1093, 95.7366], [115.5, 125.5]),
            ],
        ),
        (
            vec![starch(300.0, 60.0)],
            &[
                ([160.7679, 29.3815], [150.5, 60.5]),
                ([146.6691, 89.8585], [145.5, 115.5]),
                ([137.6036, 75.6916], [130.5, 105.5]),
                ([96.7869, 14.1032], [105.5, 45.5]),
                ([80.9756, 57.3954], [75.5, 80.5]),
                ([132.4828, 89.4607], [125.5, 120.5]),
                ([68.0876, 78.5302], [55.5, 95.5]),
                ([97.3775, 88.3603], [80.5, 115.5]),
            ],
        ),
        (
            vec![starch(0.3, 15.0)],
            &[
                ([132.7238, 26.2432], [125.5, 60.5]),
                ([113.7406, 86.9176], [110.5, 115.5]),
                ([87.3425, 81.8107], [75.5, 105.5]),
                ([95.898, 14.0981], [95.5, 45.5]),
                ([30.3974, 77.9319], [15.5, 80.5]),
                ([106.2999, 92.7733], [100.5, 120.5]),
                ([175.0346, 88.9713], [185.5, 90.5]),
                ([147.7786, 92.0491], [155.5, 110.5]),
            ],
        ),
        (
            vec![starch(1.0, 60.0), starch(-1.0, 30.0)],
            &[
                ([102.2247, 27.8839], [105.5, 60.5]),
                ([159.456, 94.4427], [165.5, 110.5]),
                ([58.4887, 93.0636], [40.5, 105.5]),
                ([84.0768, 19.2145], [90.5, 45.5]),
                ([14.9066, 84.0943], [0.5, 80.5]),
                ([129.1145, 84.0291], [120.5, 115.5]),
                ([170.8211, 82.1379], [175.5, 90.5]),
                ([118.1211, 95.8831], [105.5, 125.5]),
            ],
        ),
    ];
    let mesh = legacy_mesh_of_ae(LEGACY, 200.0).expect("a mesh");
    for (stiff, drawn) in cases {
        let mut pins = pins(&[[180.0, 50.0], [100.0, 90.0], [20.0, 50.0]]);
        // What only the Advanced engine has says nothing here.
        (pins[1].kind, pins[1].rotation) = (PinKind::Advanced, 40.0);
        pins.extend(&stiff);
        let rig = Rig::legacy(&mesh, &pins);
        let to = rig.pose(&pins, 20.0);
        for (from, there) in drawn {
            let off = moved(&rig.mesh, &to, *from).distance((*there).into());
            assert!(off < 0.005, "{stiff:?} {from:?}: {off} px off");
        }
    }
    assert!(
        legacy_mesh_of_ae(THREE, 200.0).is_none(),
        "the Advanced engine's"
    );
}

/// One pin moves its part of the mesh as it is, no pin leaves it.
#[test]
fn a_legacy_pin_moves_only_its_part() {
    let mut mesh = grid();
    mesh.tris
        .retain(|t| t.iter().all(|v| v % 21 < 8) || t.iter().all(|v| v % 21 > 12));
    let pin = pins(&[[185.0, 57.0]]);
    let rig = Rig::legacy(&mesh, &pin);
    let to = rig.pose(&pin, 20.0);
    assert_eq!(rig.mesh.tris.len(), mesh.tris.len());
    for (rest, to) in rig.mesh.rest.iter().zip(&to) {
        let by = if rest.x > 125.0 {
            DVec2::new(5.0, 7.0)
        } else {
            DVec2::ZERO
        };
        assert!(to.distance(*rest + by) < 1e-9, "{rest} went to {to}");
    }
}

/// The order is worked out once and Overlap pins start from it: it is the one
/// that sorting every triangle by its part, what lifts it and how far right it
/// rests gives.
#[test]
fn the_drawing_order_goes_by_part_lift_and_place() {
    // Two parts, the second one with the pins.
    let mut mesh = grid();
    mesh.tris
        .retain(|t| t.iter().all(|v| v % 21 < 8) || t.iter().all(|v| v % 21 > 12));
    let held = pins(&[[185.0, 57.0]]);
    let rig = Rig::legacy(&mesh, &held);
    let mesh = &rig.mesh;
    let whole = |n: usize| (0..n as u32).collect::<Vec<u32>>();
    let part = |t: usize| mesh.rest[mesh.tris[t][0] as usize].x > 125.0;
    let overlap = |x: f64, extent: f64, in_front: f64| Pin {
        kind: PinKind::Overlap,
        position: DVec2::new(x, 40.0),
        extent,
        in_front,
        ..held[0]
    };
    let cases = [
        vec![],
        vec![overlap(160.0, 30.0, 0.0)],
        vec![overlap(160.0, 30.0, 20.0), overlap(30.0, 25.0, -5.0)],
        vec![overlap(150.0, 30.0, 7.5), overlap(165.0, 30.0, -2.5)],
    ];
    for over in cases {
        let mut front = vec![0.0; mesh.tris.len()];
        for p in &over {
            for t in mesh.reached(p.position, p.extent) {
                front[t] += p.in_front;
            }
        }
        let right = |t: usize| mesh.tris[t].map(|v| mesh.rest[v as usize].x).iter().sum();
        let mut want = whole(mesh.tris.len());
        want.sort_by(|a, b| {
            let of = |t: u32| -> (bool, f64, f64) {
                (part(t as usize), front[t as usize], right(t as usize))
            };
            let (a, b) = (of(*a), of(*b));
            (a.0.cmp(&b.0))
                .then(a.1.total_cmp(&b.1))
                .then(a.2.total_cmp(&b.2))
        });
        let pins: Vec<Pin> = held.iter().chain(&over).copied().collect();
        assert_eq!(rig.drawing_order(&pins)[..], want[..], "{over:?}");
    }
}

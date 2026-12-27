use bae_anim::glam::{DQuat, DVec3};
use bae_model::Time;
use bae_motion::camera_track::{
    ANGLE, FEW, Measurements, NO_CAMERA, Pose, Sample, Settings, UNSTABLE, WIDE, solve,
    widest_angle,
};
#[test]
fn reconstructs_perspective_and_zoom_from_image_measurements() {
    for (shot, method) in [(4, 3), (1, 1), (2, 5)] {
        let zoom = 480.;
        let settings = Settings {
            shot,
            method,
            angle: 2. * (320_f64 / zoom).atan().to_degrees(),
            detailed: false,
        };
        let frames = (0..10)
            .map(|i| {
                let t = i as f64;
                let pose = Pose {
                    center: if method == 5 {
                        [0.; 3]
                    } else {
                        [0.06 * t, 0.003 * t * t, 0.02 * t]
                    },
                    rotation: DQuat::from_rotation_y(t * 0.012).to_array(),
                    zoom: if shot == 2 { zoom + 8. * t } else { zoom },
                };
                let samples = (0..80)
                    .map(|id| {
                        let p = DVec3::new(
                            f64::from(id % 10) * 0.3 - 1.5,
                            f64::from(id / 10) * 0.23 - 0.8,
                            3.5 + f64::from(id * 17 % 23) * 0.17,
                        );
                        Sample {
                            id,
                            pixel: pose.pixel(p).unwrap().as_vec2().to_array(),
                        }
                    })
                    .collect();
                Measurements {
                    time: Time(i),
                    samples,
                    layer_from_comp: bae_anim::glam::DAffine2::IDENTITY.to_cols_array(),
                }
            })
            .collect();
        let solution = solve([640, 360], frames, settings, || false).unwrap();
        assert_eq!(solution.frames.len(), 10);
        assert!(solution.points.len() >= 70);
        assert!(solution.error < 1.5, "{shot}: {}", solution.error);
        let last = solution.frames.last().unwrap().camera;
        if shot == 4 {
            assert!((last.zoom - zoom).abs() < 1e-7);
            assert!(last.position().length() > 0.1);
        }
        if shot == 2 {
            assert_eq!(last.center, [0.; 3]);
            assert!(last.zoom > solution.frames[0].camera.zoom * 1.05);
        }
    }
}
#[test]
fn empty_measurements_and_cancellation_do_not_produce_cameras() {
    let settings = Settings {
        shot: 1,
        angle: 0.,
        method: 1,
        detailed: false,
    };
    let empty = || {
        (0..2)
            .map(|i| Measurements {
                time: Time(i),
                samples: vec![],
                layer_from_comp: bae_anim::glam::DAffine2::IDENTITY.to_cols_array(),
            })
            .collect()
    };
    assert!(solve([640, 360], empty(), settings, || false).is_err());
    assert_eq!(
        solve([640, 360], empty(), settings, || true).unwrap_err(),
        "Tracking stopped"
    );
}

#[test]
fn an_angle_too_wide_for_a_camera_is_reported() {
    let specified = |angle| Settings {
        shot: 4,
        angle,
        ..auto()
    };
    for (width, widest) in [(640, 179.64), (1920, 179.88), (3840, 179.94)] {
        assert_eq!(widest_angle(width), widest);
        assert!(specified(widest).zoom(width).unwrap().unwrap() >= 1.);
        assert_eq!(specified(widest + 0.01).zoom(width), Err(WIDE));
    }
    assert_eq!(specified(180.).zoom(1920), Err(WIDE));
    assert_eq!(specified(0.).zoom(1920), Err(ANGLE));
    assert_eq!(auto().zoom(1920), Ok(None));
    let frames = sequence(8, |i| camera(i * 0.08, 0.), scene);
    let wide = solve([1920, 1080], frames, specified(179.95), || false);
    assert_eq!(wide.unwrap_err(), WIDE);
}

#[test]
fn a_solved_zoom_too_short_for_a_camera_is_a_failure() {
    let pan = |i| Pose {
        zoom: 0.6,
        ..camera(0., i * 0.01)
    };
    let solved = solve([1, 1], sequence(20, pan, scene), auto(), || false);
    let said = solved.unwrap_err();
    assert!(said.starts_with(UNSTABLE), "{said}");
    assert!(said.contains(NO_CAMERA), "{said}");
}

fn auto() -> Settings {
    Settings {
        shot: 1,
        angle: 0.,
        method: 1,
        detailed: false,
    }
}

fn sequence(
    count: i64,
    pose: impl Fn(f64) -> Pose,
    world: impl Fn(u32) -> DVec3,
) -> Vec<Measurements> {
    (0..count)
        .map(|i| {
            let camera = pose(i as f64);
            Measurements {
                time: Time(100 * i + i / 3),
                layer_from_comp: bae_anim::glam::DAffine2::IDENTITY.to_cols_array(),
                samples: (0..96)
                    .map(|id| Sample {
                        id,
                        pixel: camera.pixel(world(id)).unwrap().as_vec2().to_array(),
                    })
                    .collect(),
            }
        })
        .collect()
}

fn scene(id: u32) -> DVec3 {
    let z = 4. + f64::from((id * 37) % 53) / 16.;
    DVec3::new(
        (f64::from(id % 12) - 5.5) * 0.09,
        (f64::from(id / 12) - 3.5) * 0.1,
        1.,
    ) * z
}

fn camera(x: f64, angle: f64) -> Pose {
    Pose {
        center: [x, 0., 0.],
        rotation: DQuat::from_rotation_y(angle).to_array(),
        zoom: 540.,
    }
}

#[test]
fn tripod_is_selected_even_when_an_essential_fit_is_possible() {
    let frames = sequence(24, |i| camera(0., i * 0.012), scene);
    let s = solve([640, 480], frames, auto(), || false).unwrap();
    let end = s.frames.last().unwrap();
    assert_eq!(end.time, Time(2307));
    assert!(s.frames.iter().all(|f| f.camera.center == [0.; 3]));
    assert!((end.camera.zoom - 540.).abs() < 8.);
    assert!(end.camera.quat().angle_between(camera(0., 0.276).quat()) < 0.005);
    assert!(s.error < 0.2);
}

#[test]
fn six_spread_out_tracks_are_enough_for_a_tripod_pan() {
    let mut frames = sequence(12, |i| camera(0., i * 0.012), scene);
    for f in &mut frames {
        f.samples.retain(|s| [0, 8, 29, 58, 75, 95].contains(&s.id));
    }
    let s = solve([640, 480], frames, auto(), || false).unwrap();
    assert_eq!(s.points.len(), 6);
    assert!(s.frames.iter().all(|f| f.camera.center == [0.; 3]));
    assert!(s.error < 0.2);
}

#[test]
fn automatic_plane_preserves_translation_on_a_slanted_surface() {
    let frames = sequence(
        18,
        |i| camera(i * 0.08, 0.),
        |id| {
            let mut p = scene(id);
            p.z = 6. + 0.38 * p.x;
            p
        },
    );
    let s = solve(
        [640, 480],
        frames,
        Settings {
            shot: 4,
            angle: 2. * (320_f64 / 540.).atan().to_degrees(),
            ..auto()
        },
        || false,
    )
    .unwrap();
    let end = s.frames.last().unwrap().camera;
    // 17 steps of 0.08 along a surface about 6 away.
    let mut depths: Vec<_> = s.points.values().map(|p| p.world[2]).collect();
    depths.sort_by(f64::total_cmp);
    let moved = end.position() / depths[depths.len() / 2];
    assert!((moved.x - 17. * 0.08 / 6.).abs() < 0.01, "{moved}");
    assert!(end.quat().angle_between(DQuat::IDENTITY) < 0.005);
    assert!(s.error < 0.1, "{}", s.error);
}

#[test]
fn later_baseline_recovers_depth_and_rejects_a_moving_foreground() {
    // A static lead-in has no baseline within the first 45 frames.
    let mut frames = sequence(76, |i| camera((i - 50.).max(0.) * 0.04, 0.), scene);
    for (i, f) in frames.iter_mut().enumerate() {
        for s in &mut f.samples {
            if (3..9).contains(&(s.id % 12)) && (2..6).contains(&(s.id / 12)) {
                s.pixel[0] += 8. * i as f32;
            }
        }
    }
    let s = solve(
        [640, 480],
        frames,
        Settings {
            method: 3,
            ..auto()
        },
        || false,
    )
    .unwrap();
    assert!(s.error < 0.2, "{}", s.error);
    assert!(s.points.len() >= 70);
    assert!(!s.points.contains_key(&40));
    assert!(s.frames[0].camera.position().length() < 1e-8);
    assert!(s.frames.last().unwrap().camera.position().x > 0.5);
}

/// Spray or a crowd, gone again in the next frame, before a few things that stay: a
/// camera so few of the points agree with is none.
#[test]
fn a_camera_most_track_points_disagree_with_is_refused() {
    let among = |others: u32| {
        let mut frames = sequence(60, |i| camera(i * 0.04, 0.), scene);
        for (i, f) in (0..).zip(&mut frames) {
            f.samples.extend((0..others).map(|n| {
                let at = |by: u32, size: u32| (((i * 977 + n) * by) % (size * 8)) as f32 / 8.;
                Sample {
                    id: 1000 + i * others + n,
                    pixel: [at(7919, 640) - 320., at(6067, 480) - 240.],
                }
            }));
        }
        let settings = Settings {
            method: 3,
            ..auto()
        };
        solve([640, 480], frames, settings, || false)
    };
    assert!(among(96).unwrap().error < 0.2);
    let refused = among(250).unwrap_err();
    assert!(refused.contains(FEW), "{refused}");
}

#[test]
fn distinct_diagnostics_for_a_cut_and_collinear_features() {
    use bae_motion::camera_track::{FEATURES, LINKS, SHORT};
    let frames = || sequence(3, |i| camera(i * 0.05, 0.), scene);
    let mut cut = frames();
    for s in &mut cut[2].samples {
        s.id += 1000;
    }
    assert_eq!(
        solve([640, 480], cut, auto(), || false).err().unwrap(),
        LINKS
    );
    let mut line = frames();
    for f in &mut line {
        for s in &mut f.samples {
            s.pixel[1] = 0.;
        }
    }
    assert_eq!(
        solve([640, 480], line, auto(), || false).err().unwrap(),
        FEATURES
    );
    assert_eq!(
        solve([640, 480], vec![], auto(), || false).err().unwrap(),
        SHORT
    );
}

#[test]
fn auto_detects_a_zoom_during_a_tripod_pan() {
    let frames = sequence(
        25,
        |i| Pose {
            zoom: 540. + 6. * i,
            ..camera(0., 0.008 * i)
        },
        scene,
    );
    let s = solve([640, 480], frames, Settings { shot: 2, ..auto() }, || false).unwrap();
    let last = s.frames.last().unwrap().camera;
    assert_eq!(last.center, [0.; 3]);
    assert!((last.zoom / s.frames[0].camera.zoom - 684. / 540.).abs() < 0.005);
    assert!(s.error < 0.1, "{}", s.error);
}

#[test]
fn resects_new_landmarks_during_a_long_move_with_track_turnover() {
    let mut frames = sequence(160, |i| camera(i * 0.01, 0.001 * i), scene);
    for (i, f) in frames.iter_mut().enumerate() {
        for s in &mut f.samples {
            // Stagger replacements so no ID survives the entire clip.
            s.id += 96 * ((i as u32 + s.id % 50) / 50);
        }
    }
    let s = solve(
        [640, 480],
        frames,
        Settings {
            shot: 4,
            method: 3,
            angle: 2. * (320_f64 / 540.).atan().to_degrees(),
            ..auto()
        },
        || false,
    )
    .unwrap();
    let last = s.frames.last().unwrap().camera;
    assert!(last.quat().angle_between(camera(0., 0.159).quat()) < 0.01);
    assert!(last.position().normalize().dot(DVec3::X) > 0.99);
    assert!(s.error < 0.1, "{}", s.error);
}

/// Solves positions `track_survey` (`bae-ui-motion`) measured:
/// `BAE_TRACKS=/a.tracks.json,/b.tracks.json BAE_TRACK_OUT=/dir`.
#[test]
#[ignore = "needs measured tracks"]
fn solve_survey() {
    #[derive(serde::Deserialize)]
    struct Frame {
        time: Time,
        samples: Vec<Sample>,
        layer_from_comp: [f64; 6],
    }
    #[derive(serde::Deserialize)]
    struct Tracks {
        size: [u32; 2],
        frames: Vec<Frame>,
    }
    let out = std::path::PathBuf::from(std::env::var("BAE_TRACK_OUT").expect("BAE_TRACK_OUT"));
    let method = std::env::var("BAE_TRACK_METHOD").map_or(1, |v| v.parse().unwrap());
    for file in std::env::var("BAE_TRACKS").expect("BAE_TRACKS").split(',') {
        let read: Tracks = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
        let frames = read
            .frames
            .into_iter()
            .map(|f| Measurements {
                time: f.time,
                samples: f.samples,
                layer_from_comp: f.layer_from_comp,
            })
            .collect();
        let name = std::path::Path::new(file).file_name().unwrap();
        let name = name.to_string_lossy().replace(".tracks", "");
        let started = std::time::Instant::now();
        let solved = solve(read.size, frames, Settings { method, ..auto() }, || false);
        let ms = started.elapsed().as_secs_f64() * 1e3;
        match solved {
            Ok(s) => {
                println!(
                    "{name}: solve {ms:.0} ms, {} points, {:.3} px",
                    s.points.len(),
                    s.error
                );
                std::fs::write(out.join(&name), serde_json::to_vec(&s).unwrap()).unwrap();
            }
            Err(e) => println!("{name}: {e} ({ms:.0} ms)"),
        }
    }
}

/// Samples are packed in the project; ones saved as plain JSON still open.
#[test]
fn samples_read_back_packed_and_plain() {
    use bae_motion::camera_track::Frame;
    let samples = [(7, [1.5, -2.25]), (u32::MAX, [0.1, 3e5])];
    let frame = Frame {
        time: Time(5),
        layer_from_comp: [0.; 6],
        camera: Pose {
            center: [0.; 3],
            rotation: [0., 0., 0., 1.],
            zoom: 1.,
        },
        samples: samples.map(|(id, pixel)| Sample { id, pixel }).to_vec(),
    };
    let mut json = serde_json::to_value(&frame).unwrap();
    assert!(json["samples"].is_string());
    let read = |json: &serde_json::Value| {
        let frame: Frame = serde_json::from_value(json.clone()).unwrap();
        frame
            .samples
            .iter()
            .map(|s| (s.id, s.pixel))
            .collect::<Vec<_>>()
    };
    assert_eq!(read(&json), samples);
    json["samples"] = serde_json::to_value(&frame.samples).unwrap();
    assert!(json["samples"].is_array());
    assert_eq!(read(&json), samples);
}

// Fractal Noise draws its own random field: the same seed gives another
// pattern than AE's, so frames differ texel by texel (categories/noise-grain.md).
// Its statistics are compared instead, on the probes of cases-fractal-stats.json
// (scale 25: about 15 x 7 lattice cells per frame): mean, spread, correlation
// at 1, 2, 4, 8 and 16 px, and the correlation between evolution angles. The
// AE values below were measured on AE 26.2.1 renders of these probes (8 bpc,
// grey of the red channel); regenerate with `ae_compare prepare` (BAE_07_CASES
// = cases-fractal-stats.json), `render_cases.jsx` and the same measures. One
// frame per probe: the bounds leave room for one seed's variation.

/// AE: probe, mean, standard deviation, correlation at 1, 2, 4, 8, 16 px.
const FRACTAL_STATS_AE: &[(&str, f64, f64, [f64; 5])] = &[
    ("fstat_seed0", 0.5086, 0.1232, [0.962, 0.885, 0.729, 0.462, 0.157]),
    ("fstat_seed1", 0.4896, 0.1217, [0.961, 0.883, 0.722, 0.448, 0.119]),
    ("fstat_seed2", 0.4906, 0.1257, [0.963, 0.889, 0.738, 0.487, 0.180]),
    ("fstat_seed3", 0.4672, 0.1256, [0.962, 0.887, 0.735, 0.479, 0.183]),
    ("fstat_contrast50", 0.5043, 0.0616, [0.962, 0.885, 0.729, 0.462, 0.157]),
    ("fstat_contrast200", 0.5169, 0.2416, [0.962, 0.885, 0.730, 0.464, 0.159]),
    ("fstat_complexity1", 0.5034, 0.1760, [0.995, 0.979, 0.916, 0.699, 0.214]),
    ("fstat_complexity2_5", 0.5104, 0.1449, [0.990, 0.959, 0.849, 0.562, 0.190]),
    ("fstat_complexity10", 0.5086, 0.1232, [0.962, 0.885, 0.729, 0.462, 0.157]),
    ("fstat_noise_block", 0.5082, 0.1567, [0.935, 0.821, 0.629, 0.353, 0.062]),
    ("fstat_noise_linear", 0.5088, 0.1109, [0.968, 0.901, 0.761, 0.517, 0.204]),
    ("fstat_noise_spline", 0.5118, 0.1060, [0.984, 0.944, 0.846, 0.659, 0.366]),
    ("fstat_type1", 0.5086, 0.1232, [0.962, 0.885, 0.729, 0.462, 0.157]),
    ("fstat_type3", 0.2899, 0.1524, [0.925, 0.806, 0.577, 0.274, 0.065]),
    ("fstat_type4", 0.5104, 0.1999, [0.931, 0.819, 0.592, 0.286, 0.078]),
    ("fstat_type5", 0.7358, 0.1337, [0.925, 0.808, 0.580, 0.285, 0.086]),
    ("fstat_type7", 0.5069, 0.1219, [0.960, 0.885, 0.729, 0.464, 0.169]),
    ("fstat_type8", 0.5070, 0.1218, [0.959, 0.883, 0.728, 0.464, 0.166]),
    ("fstat_type9", 0.5091, 0.1231, [0.956, 0.878, 0.724, 0.463, 0.155]),
    ("fstat_type11", 0.3588, 0.1571, [0.968, 0.895, 0.702, 0.353, 0.096]),
    ("fstat_type12", 0.7369, 0.1318, [0.912, 0.778, 0.538, 0.247, 0.043]),
    ("fstat_type13", 0.5795, 0.1478, [0.897, 0.750, 0.499, 0.223, 0.057]),
    ("fstat_type14", 0.5134, 0.1652, [0.937, 0.839, 0.659, 0.393, 0.124]),
    ("fstat_type15", 0.7667, 0.0967, [0.942, 0.850, 0.661, 0.394, 0.169]),
    ("fstat_type16", 0.8069, 0.2228, [0.948, 0.864, 0.691, 0.411, 0.154]),
    ("fstat_type17", 0.5119, 0.1080, [0.940, 0.840, 0.653, 0.376, 0.101]),
    ("fstat_type18", 0.3092, 0.1643, [0.977, 0.935, 0.827, 0.572, 0.141]),
    ("fstat_type19", 0.5778, 0.2904, [0.975, 0.916, 0.741, 0.393, 0.152]),
    ("fstat_type20", 0.3205, 0.0961, [0.882, 0.727, 0.455, 0.159, 0.097]),
    ("fstat_evolution30", 0.5061, 0.1259, [0.963, 0.888, 0.733, 0.464, 0.152]),
    ("fstat_evolution90", 0.4943, 0.1257, [0.961, 0.884, 0.722, 0.440, 0.115]),
    ("fstat_evolution180", 0.4884, 0.1257, [0.963, 0.888, 0.735, 0.474, 0.169]),
];

/// AE: correlation of seed 0 at evolution 0 with the probe.
const FRACTAL_EVOLUTION_AE: &[(&str, f64)] = &[
    ("fstat_evolution30", 0.932),
    ("fstat_evolution90", 0.566),
    ("fstat_evolution180", 0.032),
];

fn fractal_grey(pixels: &[[u8; 4]]) -> Vec<f64> {
    pixels.iter().map(|p| f64::from(p[0]) / 255.0).collect()
}

/// Mean, standard deviation and correlation at 1, 2, 4, 8, 16 px (rows and
/// columns together).
fn fractal_stats(v: &[f64]) -> (f64, f64, [f64; 5]) {
    let [w, h] = harness::SIZE.map(|v| v as usize);
    let n = v.len() as f64;
    let mean = v.iter().sum::<f64>() / n;
    let var = v.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / n;
    let corr = [1, 2, 4, 8, 16].map(|l| {
        let (mut sum, mut count) = (0.0, 0.0);
        for y in 0..h {
            for x in 0..w {
                let a = v[y * w + x] - mean;
                if x + l < w {
                    sum += a * (v[y * w + x + l] - mean);
                    count += 1.0;
                }
                if y + l < h {
                    sum += a * (v[(y + l) * w + x] - mean);
                    count += 1.0;
                }
            }
        }
        sum / count / var
    });
    (mean, var.sqrt(), corr)
}

fn fractal_pearson(a: &[f64], b: &[f64]) -> f64 {
    let n = a.len() as f64;
    let (ma, mb) = (a.iter().sum::<f64>() / n, b.iter().sum::<f64>() / n);
    let cov = a.iter().zip(b).map(|(x, y)| (x - ma) * (y - mb)).sum::<f64>() / n;
    let sa = (a.iter().map(|x| (x - ma).powi(2)).sum::<f64>() / n).sqrt();
    let sb = (b.iter().map(|y| (y - mb).powi(2)).sum::<f64>() / n).sqrt();
    cov / (sa * sb)
}

#[test]
fn fractal_noise_statistics_match_ae() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let cases = harness::parse_cases(include_str!("../../cases-fractal-stats.json"));
    let mut frames = std::collections::HashMap::new();
    let mut failures = Vec::new();
    for case in &cases {
        frames.insert(case.name.clone(), fractal_grey(&harness::render(&gpu, case)));
    }
    for &(name, mean, sd, corr) in FRACTAL_STATS_AE {
        let (m, s, c) = fractal_stats(&frames[name]);
        let corr_ok = c
            .iter()
            .zip(corr)
            .enumerate()
            .all(|(i, (got, want))| (got - want).abs() <= if i == 4 { 0.17 } else { 0.13 });
        eprintln!("{name}: mean {m:.3} / {mean:.3}, sd {s:.3} / {sd:.3}, corr {c:.2?} / {corr:.2?}");
        if (m - mean).abs() > 0.05 || (s - sd).abs() > 0.02 + 0.15 * sd || !corr_ok {
            failures.push(name);
        }
    }
    for &(name, want) in FRACTAL_EVOLUTION_AE {
        let got = fractal_pearson(&frames["fstat_seed0"], &frames[name]);
        eprintln!("{name}: correlation with evolution 0 {got:.3} / {want:.3}");
        if (got - want).abs() > 0.1 {
            failures.push(name);
        }
    }
    assert!(failures.is_empty(), "Fractal Noise statistics differ from AE: {failures:?}");
}

/// Contrast scales about a level that depends on the fractal type (AE 26.2.1:
/// at 200 % against 100 %, the same seed, every texel is 2 v - pivot): 0 for
/// Turbulent Smooth, 0.5 for Basic, 1 for Smeary.
#[test]
fn fractal_noise_contrast_pivots_match_ae() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    for (fractal_type, pivot) in [(1, 0.5), (3, 0.0), (12, 1.0)] {
        let frame = |contrast: f64| {
            let row = serde_json::json!({"cases": [{
                "name": format!("pivot_{fractal_type}_{contrast}"), "effect": "ADBE Fractal Noise",
                "params": {"1": fractal_type, "2": 1, "15": 2, "10": 25, "4": contrast},
                "input": "chart", "tolerance": 255, "mean": 255,
            }]});
            fractal_grey(&harness::render(&gpu, &harness::parse_cases(&row.to_string())[0]))
        };
        let (base, doubled) = (frame(100.0), frame(200.0));
        let mut checked = 0;
        for (v, d) in base.iter().zip(&doubled) {
            let want = 2.0 * v - pivot;
            if (0.02..0.98).contains(&want) {
                assert!((d - want).abs() <= 2.5 / 255.0, "type {fractal_type}: {v} -> {d}, AE {want}");
                checked += 1;
            }
        }
        assert!(checked > 1000, "type {fractal_type}: {checked} texels in range");
    }
}

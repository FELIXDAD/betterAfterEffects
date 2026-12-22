// Fractal Noise draws its own random field: the same seed gives another
// pattern than AE's, so frames differ texel by texel (categories/noise-grain.md).
// Its statistics are compared instead, on the probes of cases-fractal-stats.json
// (scale 25: about 15 x 7 lattice cells per frame): mean, spread, correlation
// at 1, 2, 4, 8 and 16 px, and the correlation between evolution angles. One
// frame's mean alone moves by 0.02 from seed to seed, so both sides are
// averages over eight seeds (the probe's own + 0, 100 .. 700). The AE values
// below were measured on AE 26.2.1 renders of these probes (8 bpc, grey of the
// red channel); regenerate with `ae_compare prepare` (BAE_07_CASES
// = cases-fractal-stats.json), `render_cases.jsx` and the same measures.

/// AE: probe, mean, standard deviation, correlation at 1, 2, 4, 8, 16 px.
const FRACTAL_STATS_AE: &[(&str, f64, f64, [f64; 5])] = &[
    ("fstat_seed0", 0.4997, 0.1254, [0.962, 0.886, 0.728, 0.454, 0.126]),
    ("fstat_seed1", 0.4998, 0.1227, [0.961, 0.882, 0.719, 0.439, 0.109]),
    ("fstat_seed2", 0.4980, 0.1232, [0.960, 0.880, 0.713, 0.426, 0.085]),
    ("fstat_seed3", 0.5036, 0.1220, [0.959, 0.877, 0.710, 0.424, 0.097]),
    ("fstat_contrast50", 0.4989, 0.0627, [0.962, 0.885, 0.728, 0.454, 0.126]),
    ("fstat_contrast200", 0.5011, 0.2421, [0.961, 0.884, 0.726, 0.454, 0.126]),
    ("fstat_complexity1", 0.4969, 0.1731, [0.994, 0.976, 0.910, 0.685, 0.195]),
    ("fstat_complexity2_5", 0.4997, 0.1453, [0.989, 0.957, 0.844, 0.552, 0.154]),
    ("fstat_complexity10", 0.4997, 0.1254, [0.962, 0.886, 0.728, 0.454, 0.126]),
    ("fstat_noise_block", 0.4996, 0.1585, [0.937, 0.824, 0.633, 0.353, 0.042]),
    ("fstat_noise_linear", 0.4997, 0.1129, [0.967, 0.900, 0.758, 0.506, 0.170]),
    ("fstat_noise_spline", 0.5002, 0.1068, [0.983, 0.941, 0.838, 0.639, 0.319]),
    ("fstat_type1", 0.4997, 0.1254, [0.962, 0.886, 0.728, 0.454, 0.126]),
    ("fstat_type3", 0.2844, 0.1565, [0.926, 0.809, 0.588, 0.270, 0.064]),
    ("fstat_type4", 0.5016, 0.2015, [0.931, 0.821, 0.604, 0.284, 0.064]),
    ("fstat_type5", 0.7307, 0.1337, [0.926, 0.811, 0.590, 0.275, 0.054]),
    ("fstat_type7", 0.4996, 0.1252, [0.961, 0.886, 0.730, 0.458, 0.128]),
    ("fstat_type8", 0.4996, 0.1252, [0.960, 0.885, 0.729, 0.457, 0.127]),
    ("fstat_type9", 0.4997, 0.1253, [0.957, 0.879, 0.723, 0.454, 0.129]),
    ("fstat_type11", 0.3529, 0.1571, [0.968, 0.896, 0.705, 0.346, 0.084]),
    ("fstat_type12", 0.7238, 0.1325, [0.907, 0.771, 0.530, 0.235, 0.039]),
    ("fstat_type13", 0.5752, 0.1523, [0.903, 0.769, 0.534, 0.253, 0.060]),
    ("fstat_type14", 0.4992, 0.1672, [0.939, 0.843, 0.665, 0.401, 0.115]),
    ("fstat_type15", 0.7868, 0.0969, [0.952, 0.875, 0.719, 0.468, 0.206]),
    ("fstat_type16", 0.7455, 0.2434, [0.954, 0.879, 0.722, 0.451, 0.186]),
    ("fstat_type17", 0.5013, 0.1109, [0.943, 0.845, 0.656, 0.374, 0.090]),
    ("fstat_type18", 0.3145, 0.1663, [0.977, 0.935, 0.828, 0.570, 0.141]),
    ("fstat_type19", 0.5771, 0.2904, [0.976, 0.918, 0.749, 0.402, 0.097]),
    ("fstat_type20", 0.3153, 0.1001, [0.892, 0.751, 0.502, 0.212, 0.134]),
    ("fstat_evolution30", 0.4992, 0.1262, [0.962, 0.886, 0.728, 0.454, 0.123]),
    ("fstat_evolution90", 0.4949, 0.1252, [0.961, 0.883, 0.720, 0.440, 0.116]),
    ("fstat_evolution180", 0.4926, 0.1272, [0.963, 0.888, 0.733, 0.465, 0.149]),
];

/// AE: correlation of seed 0 at evolution 0 with the probe.
const FRACTAL_EVOLUTION_AE: &[(&str, f64)] = &[
    ("fstat_evolution30", 0.929),
    ("fstat_evolution90", 0.513),
    ("fstat_evolution180", 0.054),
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
    const SEEDS: u64 = 8;
    let rows: serde_json::Value =
        serde_json::from_str(include_str!("../../cases-fractal-stats.json")).unwrap();
    let frames: Vec<_> = (0..SEEDS)
        .map(|round| {
            let mut rows = rows.clone();
            for row in rows["cases"].as_array_mut().unwrap() {
                let seed = row["params"]["27"].as_u64().unwrap_or(0);
                row["params"]["27"] = (seed + 100 * round).into();
            }
            harness::parse_cases(&rows.to_string())
                .iter()
                .map(|case| (case.name.clone(), fractal_grey(&harness::render(&gpu, case))))
                .collect::<std::collections::HashMap<_, _>>()
        })
        .collect();
    let mut failures = Vec::new();
    for &(name, mean, sd, corr) in FRACTAL_STATS_AE {
        let (mut m, mut s, mut c) = (0.0, 0.0, [0.0; 5]);
        for frame in &frames {
            let one = fractal_stats(&frame[name]);
            m += one.0 / SEEDS as f64;
            s += one.1 / SEEDS as f64;
            for (sum, v) in c.iter_mut().zip(one.2) {
                *sum += v / SEEDS as f64;
            }
        }
        let corr_ok = c
            .iter()
            .zip(corr)
            .enumerate()
            .all(|(i, (got, want))| (got - want).abs() <= if i == 4 { 0.17 } else { 0.13 });
        eprintln!("{name}: mean {m:.3} / {mean:.3}, sd {s:.3} / {sd:.3}, corr {c:.2?} / {corr:.2?}");
        if (m - mean).abs() > 0.02 || (s - sd).abs() > 0.015 || !corr_ok {
            failures.push(name);
        }
    }
    for &(name, want) in FRACTAL_EVOLUTION_AE {
        let got = frames
            .iter()
            .map(|frame| fractal_pearson(&frame["fstat_seed0"], &frame[name]))
            .sum::<f64>()
            / SEEDS as f64;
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

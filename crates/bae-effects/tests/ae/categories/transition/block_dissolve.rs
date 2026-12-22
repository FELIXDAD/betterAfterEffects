// Block Dissolve's grid, edges and kernels, on each engine's own blocks: AE's
// 16.16 fixed-point grid, hard edges, and the Soft Edges and Feather kernels
// fitted to AE renders (cases-block-dissolve.json, golden/block_*.png). Those
// cases also compare the pictures pixel by pixel.

/// The Feather tent's half-width in px, as in block_dissolve.wgsl.
fn block_feather_width(feather: u32) -> f64 {
    match feather {
        1 => 2.0,
        4 => 5.1,
        20 => 19.0,
        40 => 36.5,
        _ => unreachable!(),
    }
}

fn block_alpha(pixels: &[[u8; 4]]) -> Vec<f64> {
    pixels.iter().map(|p| f64::from(p[3]) / 255.0).collect()
}

/// Where a hard mask changes between neighbours, modulo the block size.
fn block_edges(mask: &[f64], [bw, bh]: [usize; 2]) -> (Vec<usize>, Vec<usize>) {
    let [w, h] = harness::SIZE.map(|v| v as usize);
    let mut xs = std::collections::BTreeSet::new();
    let mut ys = std::collections::BTreeSet::new();
    for y in 0..h {
        for x in 0..w {
            let v = mask[y * w + x] > 0.5;
            if x > 0 && v != (mask[y * w + x - 1] > 0.5) {
                xs.insert(x % bw);
            }
            if y > 0 && v != (mask[(y - 1) * w + x] > 0.5) {
                ys.insert(y % bh);
            }
        }
    }
    (xs.into_iter().collect(), ys.into_iter().collect())
}

/// Soft Edges from a hard mask: a box of one block (AE's fixed-point block)
/// at each whole pixel position.
fn block_soft(mask: &[f64], [bw, bh]: [usize; 2]) -> Vec<f64> {
    let [w, h] = harness::SIZE.map(|v| v as usize);
    let step = [bw, bh].map(|b| 65536.0 / (65536.0 / b as f64).round());
    // A cell's value: the mask at its first pixel (clamped to the image).
    let value = |kx: i64, ky: i64| {
        let first = |k: i64, s: f64, n: usize| ((k as f64 * s).ceil().max(0.0) as usize).min(n - 1);
        mask[first(ky, step[1], h) * w + first(kx, step[0], w)]
    };
    let overlap = |p: f64, k: i64, s: f64| {
        let (a, b) = (k as f64 * s, (k + 1) as f64 * s);
        ((p + 0.5 * s).min(b) - (p - 0.5 * s).max(a)).max(0.0) / s
    };
    let mut out = vec![0.0; w * h];
    for y in 0..h {
        for x in 0..w {
            let (px, py) = (x as f64, y as f64);
            let mut v = 0.0;
            for ky in ((py - step[1]) / step[1]).floor() as i64..=((py + step[1]) / step[1]) as i64 {
                for kx in ((px - step[0]) / step[0]).floor() as i64..=((px + step[0]) / step[0]) as i64 {
                    v += overlap(px, kx, step[0]) * overlap(py, ky, step[1]) * value(kx, ky);
                }
            }
            out[y * w + x] = v;
        }
    }
    out
}

/// A separable discrete tent (half-width `hw`) over the image, zero outside.
fn block_tent(image: &[f64], hw: f64) -> Vec<f64> {
    let [w, h] = harness::SIZE.map(|v| v as usize);
    let r = hw.ceil() as i64;
    let taps: Vec<f64> = (-r..=r).map(|t| (1.0 - t.abs() as f64 / hw).max(0.0)).collect();
    let norm: f64 = taps.iter().sum();
    let pass = |src: &[f64], horizontal: bool| {
        let mut out = vec![0.0; w * h];
        for y in 0..h as i64 {
            for x in 0..w as i64 {
                let mut v = 0.0;
                for (i, k) in taps.iter().enumerate() {
                    let t = i as i64 - r;
                    let (sx, sy) = if horizontal { (x + t, y) } else { (x, y + t) };
                    if (0..w as i64).contains(&sx) && (0..h as i64).contains(&sy) {
                        v += k * src[sy as usize * w + sx as usize];
                    }
                }
                out[y as usize * w + x as usize] = v / norm;
            }
        }
        out
    };
    pass(&pass(image, true), false)
}

/// Mean and largest difference (8-bit levels) inside a `margin` px border.
fn block_error(a: &[f64], b: &[f64], margin: usize) -> (f64, f64) {
    let [w, h] = harness::SIZE.map(|v| v as usize);
    let (mut sum, mut max, mut n) = (0.0, 0.0f64, 0.0);
    for y in margin..h - margin {
        for x in margin..w - margin {
            let d = (a[y * w + x] - b[y * w + x]).abs() * 255.0;
            sum += d;
            max = max.max(d);
            n += 1.0;
        }
    }
    (sum / n, max)
}

#[test]
fn block_dissolve_structure_matches_ae() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/ae/golden");
    let cases = harness::parse_cases(include_str!("../../cases-block-dissolve.json"));
    let images = |name: &str| {
        let case = cases.iter().find(|c| c.name == name).unwrap();
        let ae = harness::read_png(&dir.join(format!("{name}.png")), case.bpc).unwrap();
        [("AE", block_alpha(&ae)), ("BAE", block_alpha(&harness::render(&gpu, case)))]
    };
    let mut failures = Vec::new();
    // Hard edges: every pixel all its block's, and the blocks start where AE's
    // fixed point puts them (a pixel after 12 * k and 5 * k, 7 * k).
    let mut hard = std::collections::HashMap::new();
    for (name, size) in [("block_hard_8", [8, 8]), ("block_hard_12x8", [12, 8]), ("block_hard_5x7", [5, 7])] {
        let [(_, ae), (_, bae)] = images(name);
        for (engine, mask) in [("AE", &ae), ("BAE", &bae)] {
            if mask.iter().any(|&v| v > 0.0 && v < 1.0) {
                failures.push(format!("{name} {engine}: not binary"));
            }
        }
        let (want, got) = (block_edges(&ae, size), block_edges(&bae, size));
        if want != got {
            failures.push(format!("{name}: block edges {got:?}, AE {want:?}"));
        }
        hard.insert(name, [ae, bae]);
    }
    let check = |failures: &mut Vec<String>, what: &str, (mean, max): (f64, f64), [mean_tol, max_tol]: [f64; 2]| {
        eprintln!("{what}: mean {mean:.3} max {max:.2}");
        if mean > mean_tol || max > max_tol {
            failures.push(format!("{what}: mean {mean:.3} / {mean_tol}, max {max:.2} / {max_tol}"));
        }
    };
    // Soft Edges: the hard blocks through a one-block box (8-bit rounding).
    for (name, mask, size) in [("block_soft_8", "block_hard_8", [8, 8]), ("block_soft_12x8", "block_hard_12x8", [12, 8])] {
        for ((engine, out), base) in images(name).into_iter().zip(&hard[mask]) {
            let model = block_soft(base, size);
            check(&mut failures, &format!("{name} {engine}"), block_error(&out, &model, 16), [0.6, 1.5]);
        }
    }
    // Feather: the hard blocks through the fitted tent. AE itself is within
    // about 1.1 levels of it on average.
    for feather in [1, 4, 20, 40] {
        let name = format!("block_feather_{feather}");
        let hw = block_feather_width(feather);
        for ((engine, out), base) in images(&name).into_iter().zip(&hard["block_hard_8"]) {
            let model = block_tent(base, hw);
            let margin = 16.max(hw.ceil() as usize + 8);
            check(&mut failures, &format!("{name} {engine}"), block_error(&out, &model, margin), [1.5, 7.0]);
        }
    }
    // Both: the tent over the soft image.
    for ((engine, out), (_, soft)) in images("block_feather_4_soft").into_iter().zip(images("block_soft_8")) {
        let model = block_tent(&soft, block_feather_width(4));
        check(&mut failures, &format!("block_feather_4_soft {engine}"), block_error(&out, &model, 16), [1.0, 3.0]);
    }
    // The same blocks are there in both, so the pictures are the same; a wide
    // Feather differs a little at the layer's edges.
    for case in &cases {
        let [(_, ae), (_, bae)] = images(&case.name);
        let limits = match case.name.as_str() {
            "block_feather_4" | "block_feather_4_soft" => [0.4, 6.0],
            "block_feather_20" | "block_feather_40" => [1.2, 10.0],
            _ => [0.01, 1.0],
        };
        check(&mut failures, &format!("{} BAE and AE", case.name), block_error(&ae, &bae, 0), limits);
    }
    assert!(failures.is_empty(), "Block Dissolve: {}", failures.join("; "));
}

/// Like AE (1,900 probe frames): a block is gone from one completion on, so
/// what is gone at a completion stays gone at any higher one, and the gone
/// share follows the completion.
#[test]
fn block_dissolve_blocks_go_in_order() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let render = |completion: u32| {
        let row = serde_json::json!({"cases": [{
            "name": format!("order_{completion}"), "effect": "ADBE Block Dissolve",
            "params": {"1": completion, "2": 2, "3": 2, "5": 0}, "input": "chart",
            "tolerance": 255, "mean": 255,
        }]});
        let case = &harness::parse_cases(&row.to_string())[0];
        block_alpha(&harness::render(&gpu, case))
    };
    let mut before: Option<Vec<f64>> = None;
    for completion in (10..=90).step_by(20) {
        let mask = render(completion);
        let gone = mask.iter().filter(|&&v| v < 0.5).count() as f64 / mask.len() as f64;
        assert!(
            (gone - f64::from(completion) / 100.0).abs() < 0.03,
            "completion {completion}: {:.1} % gone",
            gone * 100.0
        );
        if let Some(before) = &before {
            assert!(
                before.iter().zip(&mask).all(|(&b, &m)| b >= 0.5 || m < 0.5),
                "completion {completion}: a block came back"
            );
        }
        before = Some(mask);
    }
}

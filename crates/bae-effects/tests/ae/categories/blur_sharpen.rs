use super::{ORIGINAL, Suite};

pub(super) const SUITE: Suite = Suite {
    default_cases: &[ORIGINAL],
    golden_only: &[include_str!("../cases-blur.json")],
    probes: &[
        ("step", step),
        ("line", line),
        ("lineg", lineg),
        ("ush", ush),
        ("alpha", alpha),
        ("dots", dots),
        ("stairs", stairs),
        ("stairs-blue", stairs_blue),
        ("spots", spots),
        ("across", across),
        ("bands", bands),
    ],
    // Its alpha may open what was transparent, with the colours there.
    straight_inputs: &["ADBE Channel Blur"],
    ..Suite::EMPTY
};

fn step(x: u32, _y: u32) -> [f64; 4] {
    let [w, _] = super::SIZE;
    let v = if x >= w / 2 { 1.0 } else { 0.0 };
    [v, v, v, 1.0]
}

fn line(x: u32, _y: u32) -> [f64; 4] {
    let [w, _] = super::SIZE;
    let v = if x == w / 2 { 1.0 } else { 0.0 };
    [v, v, v, 1.0]
}

fn lineg(x: u32, _y: u32) -> [f64; 4] {
    let [w, _] = super::SIZE;
    // A white line on 50 % grey (negative kernel lobes show).
    let v = if x == w / 2 { 1.0 } else { 0.5 };
    [v, v, v, 1.0]
}

fn ush(x: u32, y: u32) -> [f64; 4] {
    let a = [255., 192., 128., 64.][(y / 16 % 4) as usize] / 255.;
    let [r, g, b] = if x % 32 >= 16 {
        [180., 80., 120.]
    } else {
        [60., 140., 124.]
    };
    [r / 255., g / 255., b / 255., a]
}

fn alpha(x: u32, _y: u32) -> [f64; 4] {
    [
        220. / 255.,
        93. / 255.,
        47. / 255.,
        if x % 32 >= 16 {
            192. / 255.
        } else {
            64. / 255.
        },
    ]
}

/// White pixels on black, each as far from the next as a blur of 30 pixels needs.
fn dots(x: u32, y: u32) -> [f64; 4] {
    let v = f64::from(u8::from(x % 64 == 32 && y % 64 == 32));
    [v, v, v, 1.0]
}

/// In the middle, steps of 4 levels up to 128, one below the other.
fn stair(x: u32, y: u32) -> f64 {
    let up = [4, 8, 16, 24, 32, 48, 64, 128][(y / 16) as usize];
    f64::from(96 + if x >= 128 { up } else { 0 }) / 255.0
}

fn stairs(x: u32, y: u32) -> [f64; 4] {
    let v = stair(x, y);
    [v, v, v, 1.0]
}

fn stairs_blue(x: u32, y: u32) -> [f64; 4] {
    [96.0 / 255.0, 96.0 / 255.0, stair(x, y), 1.0]
}

/// Single pixels a little lighter or darker than the grey around them.
fn spots(x: u32, y: u32) -> [f64; 4] {
    let mut v = 128;
    if x % 32 == 16 && y % 32 == 16 {
        let by = [4, 8, 12, 16, 24, 32, 48, 64][(x / 32) as usize];
        v += if (y / 32).is_multiple_of(2) { by } else { -by };
    }
    let v = f64::from(v) / 255.0;
    [v, v, v, 1.0]
}

fn across(x: u32, _y: u32) -> [f64; 4] {
    let v = f64::from(x) / 255.0;
    [v, v, v, 1.0]
}

/// Red up, green down, in four bands; blue more and more downwards.
fn bands(x: u32, y: u32) -> [f64; 4] {
    let i = (x / 64) as usize;
    let [r, g] = [[0, 64, 128, 255][i], [255, 128, 64, 0][i]].map(|v: u8| f64::from(v) / 255.0);
    [r, g, f64::from(y) / 127.0, 1.0]
}

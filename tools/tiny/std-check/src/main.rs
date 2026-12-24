//! The patched standard library: stable sorts against a simple insertion sort, maps that grow.
mod btree;
mod channels;
use std::cmp::Ordering;
use std::collections::HashMap;
struct Rng(u64);
impl Rng { fn below(&mut self, n: u64) -> u64 { self.0 ^= self.0 << 13; self.0 ^= self.0 >> 7; self.0 ^= self.0 << 17; (self.0 >> 11) % n } }
fn slow<T: Clone>(v: &[T], cmp: &mut dyn FnMut(&T, &T) -> Ordering) -> Vec<T> {
    let mut out: Vec<T> = Vec::new();
    for x in v { let mut i = out.len(); while i > 0 && cmp(x, &out[i - 1]) == Ordering::Less { i -= 1; } out.insert(i, x.clone()); }
    out
}
fn check<T: Clone + PartialEq + std::fmt::Debug, K: Ord>(name: &str, r: &mut Rng, mut make: impl FnMut(&mut Rng, usize) -> T, key: impl Fn(&T) -> K) {
    for len in (0..70).chain([100, 255, 700, 1500]) {
        for shape in 0..4 {
            let mut v: Vec<T> = (0..len).map(|i| make(r, i)).collect();
            if shape == 1 { v = slow(&v, &mut |a, b| key(a).cmp(&key(b))); }
            if shape == 2 { v = slow(&v, &mut |a, b| key(b).cmp(&key(a))); }
            if shape == 3 && len > 3 { let n = r.below(len as u64) as usize; v = slow(&v, &mut |a, b| key(a).cmp(&key(b))); let x = v.remove(n); v.push(x); }
            let want = slow(&v, &mut |a, b| key(a).cmp(&key(b)));
            let mut a = v.clone(); a.sort_by(|a, b| key(a).cmp(&key(b))); assert_eq!(a, want, "{name} sort_by {len}");
            let mut a = v.clone(); a.sort_by_key(|x| key(x)); assert_eq!(a, want, "{name} sort_by_key {len}");
            let mut a = v.clone(); a.sort_by_cached_key(|x| key(x)); assert_eq!(a, want, "{name} cached {len}");
        }
    }
    println!("{name}: ok");
}
#[derive(Clone, PartialEq, Debug)] #[repr(align(16))] struct Wide(u8, [u64; 5]);
#[derive(Clone, PartialEq, Debug)] struct Odd([u8; 7]);
fn main() {
    let mut r = Rng(0x9E3779B97F4A7C15);
    check("u32", &mut r, |r, _| r.below(50) as u32, |x| x / 4);
    check("u8", &mut r, |r, _| r.below(50) as u8, |x| x / 4);
    check("u16", &mut r, |r, _| r.below(50) as u16, |x| x / 4);
    check("u64", &mut r, |r, _| r.below(50), |x| x / 4);
    check("[f32; 2]", &mut r, |r, i| [r.below(9) as f32, i as f32], |x| x[0] as i32);
    check("(u64, u64)", &mut r, |r, i| (r.below(9), i), |x| x.0);
    check("u128", &mut r, |r, i| (r.below(9) as u128) << 64 | i as u128, |x| x >> 64);
    check("String", &mut r, |r, i| format!("{} {i}", r.below(9)), |x| x[..1].to_owned());
    check("(String, usize)", &mut r, |r, i| (format!("{}", r.below(30)), i), |x| x.0.clone());
    check("Box", &mut r, |r, i| Box::new((r.below(9), i)), |x| x.0);
    check("Wide", &mut r, |r, i| Wide(r.below(9) as u8, [i as u64; 5]), |x| x.0);
    check("Odd", &mut r, |r, i| Odd([r.below(9) as u8, i as u8, 0, 1, 2, 3, 4]), |x| x.0[0]);
    let (mut m, mut want) = (HashMap::new(), std::collections::BTreeMap::new());
    for i in 0..200_000u64 {
        let k = format!("{}", r.below(60_000));
        if r.below(3) == 0 { assert_eq!(m.remove(&k), want.remove(&k)); } else { assert_eq!(m.insert(k.clone(), i), want.insert(k, i)); }
    }
    assert_eq!(m.len(), want.len());
    for (k, v) in &want { assert_eq!(m.get(k), Some(v)); }
    println!("map: ok");
    btree::all(&mut r);
    channels::all();
    // Speed.
    let t = |name: &str, f: &mut dyn FnMut()| { let mut best = f64::MAX; for _ in 0..9 { let s = std::time::Instant::now(); f(); best = best.min(s.elapsed().as_secs_f64() * 1e3); } println!("{name:34} {best:8.3} ms"); };
    let u: Vec<u64> = (0..200_000).map(|_| r.below(1 << 40)).collect();
    let f: Vec<f32> = (0..200_000).map(|_| r.below(1 << 20) as f32).collect();
    let s: Vec<(String, usize)> = (0..50_000).map(|i| (format!("{}", r.below(1 << 40)), i)).collect();
    let small: Vec<Vec<u64>> = (0..20_000).map(|_| (0..12).map(|_| r.below(1000)).collect()).collect();
    t("200000 u64", &mut || { let mut v = u.clone(); v.sort(); std::hint::black_box(&v); });
    t("200000 f32 by total_cmp", &mut || { let mut v = f.clone(); v.sort_by(f32::total_cmp); std::hint::black_box(&v); });
    t("50000 (String, usize)", &mut || { let mut v = s.clone(); v.sort_by(|a, b| a.0.cmp(&b.0)); std::hint::black_box(&v); });
    t("20000 lists of 12", &mut || { let mut v = small.clone(); for v in &mut v { v.sort(); } std::hint::black_box(&v); });
    let keys: Vec<u64> = (0..100_000).map(|_| r.below(1 << 40)).collect();
    t("BTreeMap: 100000 in, half out", &mut || { let mut m = std::collections::BTreeMap::new(); for &k in &keys { m.insert(k, k); } for k in keys.iter().step_by(2) { m.remove(k); } std::hint::black_box(&m); });
    t("BTreeMap: 100000 in order", &mut || { let mut m = std::collections::BTreeMap::new(); for k in 0..100_000u64 { m.insert(k, k); } std::hint::black_box(&m); });
    t("channel, 200000 u64", &mut || { let (tx, rx) = std::sync::mpsc::channel(); let h = std::thread::spawn(move || for i in 0..200_000u64 { tx.send(i).unwrap(); }); std::hint::black_box(rx.iter().sum::<u64>()); h.join().unwrap(); });
    t("200000 boxes and small lists", &mut || { let v: Vec<(Box<u64>, Vec<u8>)> = (0..200_000).map(|i| (Box::new(i), Vec::with_capacity(20))).collect(); std::hint::black_box(&v); });
    t("map of 300000", &mut || { let mut m = HashMap::new(); for i in 0..300_000u64 { m.insert(i, i); } std::hint::black_box(&m); });
}

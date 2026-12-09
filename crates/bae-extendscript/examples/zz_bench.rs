// Local only: CPU profile target (not committed).
fn main() {
    let src = std::env::args().nth(1).unwrap();
    if std::env::var("ZZ_DIS").is_ok() { println!("{}", bae_extendscript::zz_disassemble(&src)); return; }
    let reps: usize = std::env::args().nth(2).map_or(1, |s| s.parse().unwrap());
    let mut e = bae_extendscript::Engine::new();
    let mut best = std::time::Duration::MAX;
    for _ in 0..reps {
        let t = std::time::Instant::now();
        e.run(&src, "bench").unwrap();
        best = best.min(t.elapsed());
    }
    println!("{best:?} best of {reps}");
}

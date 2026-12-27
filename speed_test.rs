
/// Not a test: how long 20 objects take from Illustrator's own data to layers.
#[test]
fn how_long_twenty_objects_take() {
    use std::fmt::Write as _;
    let mut art = String::from("%!PS-Adobe-3.0\r%AI5_BeginLayer\r(L) Ln\r0 0 0 0 1 0 0 Xa\r");
    for i in 0..20 {
        write!(art, "u\r").unwrap();
        for k in 0..12 {
            let x = i * 20 + k;
            write!(art, "{x} 0 m\r{x} 9 L\r{} 9 L\rf\r", x + 1).unwrap();
        }
        write!(art, "U\r%_/XMLUID : (N{i}) ; (AI10_ArtUID) ,\r").unwrap();
    }
    art += "LB\r%AI5_EndLayer--\r";
    let mut all = Vec::new();
    let mut longest = Vec::new();
    for _ in 0..25 {
        let mut h = Harness::new();
        let (comp, ..) = h.comp_with_layers();
        let before = query::comp_layers(&h.stage, &comp).len();
        let session = h.session();
        let start = Instant::now();
        let copied = bae_interop_ai::read_native(art.as_bytes());
        let target = Target::of(&h.stage, &session).unwrap();
        let mut placement = None;
        Job::new(Default::default()).place(copied, target, |p| placement = Some(p));
        let mut placement = placement.unwrap();
        let mut most = Duration::ZERO;
        loop {
            let turn = Instant::now();
            let mut run = |i: &Invocation| Ok(h.run(&i.id, i.params.clone()));
            let (budget, frame) = (Duration::from_millis(8), Duration::from_millis(4));
            let more = placement.work(budget, frame, &session, &mut run);
            most = most.max(turn.elapsed());
            if !more {
                break;
            }
        }
        all.push(start.elapsed().as_secs_f64() * 1e3);
        longest.push(most.as_secs_f64() * 1e3);
        assert!(query::comp_layers(&h.stage, &comp).len() > before);
    }
    all.sort_by(f64::total_cmp);
    longest.sort_by(f64::total_cmp);
    println!("PASTE all {:.2} ms (from {:.2} to {:.2}), longest turn {:.2} ms", all[12], all[2], all[22], longest[12]);
}

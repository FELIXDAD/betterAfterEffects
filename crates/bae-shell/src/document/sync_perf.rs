//! Opt-in, headless desktop benchmark. Start a fresh test process per cell:
//! BAE_TEST_LAYERS=300 BAE_TEST_NAS_MS=15 BAE_TEST_NAS_SPIKE=251 cargo test
//! -p bae-shell --lib --features profile-sync shared_folder_matrix -- --ignored --nocapture
//! Cache probes use real evaluated dependencies with 60 populated frame
//! slots. Misses are not rendered; drops count only missed sync budgets.
use super::*;
use bae_model::{PrimPath, Time};
use bae_render::{AnimEvaluator, CompEvaluator, FrameCache, FrameKey};
use serde_json::{Value as Json, json};
use std::time::Duration;

const TICK: Duration = Duration::from_nanos(16_666_667);
fn run(d: &mut Document, id: &str, args: Json) -> Json {
    let (out, value) = d.run_with_output(&Invocation::with_params(id, args));
    assert!(
        matches!(out, Outcome::Changed | Outcome::Unchanged),
        "{id}: {out:?}"
    );
    value
}
fn doc() -> Document {
    let mut d = Document::new(None);
    bae_motion::register_commands(&mut d.commands);
    d
}
fn drag(d: &mut Document, path: &PrimPath, tick: usize, group: u64) {
    run(
        d,
        "attr.set",
        json!({"path":path,"attr":"transform:rotation","value":{"type":"float","value":tick as f64},"undo_group":group}),
    );
}
fn value(d: &Document, p: &PrimPath) -> usize {
    d.stage()
        .prim(p)
        .and_then(|v| v.value("transform:rotation"))
        .and_then(|v| v.as_f64())
        .unwrap_or_default() as usize
}
fn online(d: &Document) -> bool {
    d.sharing()
        .and_then(|s| s.connection())
        .is_some_and(|c| c.is_online())
}
fn rss() -> usize {
    std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &std::process::id().to_string()])
        .output()
        .ok()
        .and_then(|x| String::from_utf8(x.stdout).ok())
        .and_then(|s| s.trim().parse::<usize>().ok())
        .unwrap_or_default()
        / 1024
}
#[derive(Default)]
struct Samples {
    times: Vec<f64>,
    latencies: Vec<f64>,
    drops: usize,
    lost: usize,
}
fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.
}
impl Samples {
    fn frame(&mut self, d: &mut Document, cache: &mut FrameCache<()>) {
        let start = Instant::now();
        let got = d.pump_sync().unwrap();
        let elapsed = start.elapsed();
        self.times.push(elapsed.as_secs_f64() * 1000.);
        self.drops += (elapsed.as_nanos() / TICK.as_nanos()) as usize;
        for event in got.outcome.events {
            self.lost += cache.invalidate(&event);
        }
        assert!(got.outcome.errors.is_empty(), "{:?}", got.outcome.errors);
    }
    fn print(mut self, kind: &str) {
        self.times.sort_by(f64::total_cmp);
        self.latencies.sort_by(f64::total_cmp);
        let pct = |a: &[f64], p: usize| {
            a.get((a.len() * p).div_ceil(100).saturating_sub(1))
                .copied()
                .unwrap_or(0.)
        };
        eprintln!(
            "CELL {kind} {:.3} {:.3} {:.3} {} {} {:.0} {:.0} {} {}",
            pct(&self.times, 50),
            pct(&self.times, 95),
            pct(&self.times, 100),
            self.drops,
            self.lost,
            pct(&self.latencies, 95),
            pct(&self.latencies, 100),
            rss(),
            self.times.len()
        );
    }
}

fn cache(d: &Document, comp: &PrimPath) -> FrameCache<()> {
    let mut cache = FrameCache::new(1 << 20);
    let deps = AnimEvaluator::new(None)
        .evaluate(d.stage(), comp, Time::ZERO)
        .unwrap()
        .dependencies();
    for frame in 0..60 {
        let time = Time::from_seconds(frame as f64 / 60.);
        let mut at = deps.clone();
        for dep in &mut at {
            if dep.time != bae_render::Dependency::INACTIVE {
                dep.time = time;
            }
        }
        cache.insert(
            FrameKey {
                comp: comp.clone(),
                time,
                request: 0,
            },
            (),
            1,
            at,
            0,
        );
    }
    cache
}

fn pause(start: Instant) {
    std::thread::sleep(TICK.saturating_sub(start.elapsed()));
}

#[test]
#[ignore = "two desktop documents, delayed shared folder and a real minute offline"]
fn shared_folder_matrix() {
    let n: usize = std::env::var("BAE_TEST_LAYERS").unwrap().parse().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("Test.bae");
    let mut a = doc();
    let comp = run(
        &mut a,
        "comp.create",
        json!({"name":"Film","width":320,"height":180,"fps":60}),
    )["path"]
        .clone();
    let layers: Vec<_> = (0..n)
        .map(|i| json!({"name":format!("L{i}"),"comp":comp,"kind":"solid","size":[16,16]}))
        .collect();
    let paths: Vec<PrimPath> = serde_json::from_value(
        run(&mut a, "layer.create_many", json!({"layers":layers}))["paths"].clone(),
    )
    .unwrap();
    let comp: PrimPath = serde_json::from_value(comp).unwrap();
    if n == 300 {
        for path in paths.iter().skip(2).step_by(5) {
            run(
                &mut a,
                "attr.set_expression",
                json!({"path":path,"attr":"transform:opacity","source":"50 + 20 * Math.sin(time)"}),
            );
        }
    }
    let (x, y) = (&paths[0], &paths[1]);
    a.save_as(&file).unwrap();
    let mut b = doc();
    b.open(&file).unwrap();
    let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
    a.share(ClientId::new("one").unwrap(), wake.clone())
        .unwrap();
    b.share(ClientId::new("two").unwrap(), wake).unwrap();
    let limit = Instant::now() + Duration::from_secs(90);
    drag(&mut b, y, 1, 1);
    while !online(&a) || !online(&b) || value(&a, y) != 1 {
        assert!(Instant::now() < limit, "connection");
        let start = Instant::now();
        a.pump_sync();
        b.pump_sync();
        pause(start);
    }
    eprintln!("READY {n}");
    if let Ok(ms) = std::env::var("BAE_TEST_POINTER_MS") {
        return cadence(&mut a, &mut b, y, ms.parse().unwrap());
    }
    for (k, kind) in ["A", "B", "C"].into_iter().enumerate() {
        let mut measurements = Samples::default();
        let mut c = cache(&a, &comp);
        let base = 100 * (k + 1);
        let mut seen = 0;
        let mut sent = Vec::new();
        let start = Instant::now();
        let mut i = 0;
        loop {
            assert!(
                start.elapsed() < Duration::from_secs(90),
                "{kind} timed out {seen}"
            );
            let tick = Instant::now();
            if i < 60 {
                sent.push(tick);
                if k != 2 {
                    drag(&mut b, y, base + i, k as u64 + 10);
                }
                if k != 0 || i % 15 == 0 {
                    drag(&mut a, x, base + i, k as u64 + 20);
                }
                if k == 2 && i % 10 == 0 {
                    run(
                        &mut a,
                        "layer.reorder",
                        json!({"layers":[paths[2]],"index":i}),
                    );
                }
            }
            measurements.frame(&mut a, &mut c);
            b.pump_sync();
            let got = if k == 2 { value(&b, x) } else { value(&a, y) };
            if got >= base && got > seen {
                measurements.latencies.push(ms(sent[got - base]));
                seen = got;
            }
            let frame = if i % 20 == 0 { (i + 13) % 60 } else { i % 60 };
            std::hint::black_box(c.get(&FrameKey {
                comp: comp.clone(),
                time: Time::from_seconds(frame as f64 / 60.),
                request: 0,
            }));
            if seen == base + 59 && (k != 1 || value(&b, x) == base + 59) {
                break;
            }
            i += 1;
            pause(tick);
        }
        measurements.print(kind);
    }
    let mut c = cache(&a, &comp);
    let mut d = Samples::default();
    let copied: Vec<_> = paths.iter().cycle().take(200).cloned().collect();
    let clip = bae_motion::layer::copy_layers(b.stage(), &copied, Time::ZERO);
    for (id, params, expected) in [
        ("layer.paste", json!({"comp":comp,"layers":clip}), n + 200),
        (ids::UNDO, json!({}), n),
    ] {
        run(&mut b, id, params);
        let start = Instant::now();
        loop {
            assert!(start.elapsed() < Duration::from_secs(90), "paste or undo");
            let tick = Instant::now();
            b.pump_sync();
            d.frame(&mut a, &mut c);
            if bae_motion::query::comp_layers(a.stage(), &comp).len() == expected {
                break;
            }
            pause(tick);
        }
        d.latencies.push(ms(start));
    }
    d.print("D");
    a.work_offline();
    b.work_offline();
    let mut c = cache(&a, &comp);
    let mut e = Samples::default();
    let start = Instant::now();
    for i in 0..3600 {
        drag(&mut b, y, 1000 + i, 40);
        b.pump_sync();
        std::thread::sleep((TICK * (i as u32 + 1)).saturating_sub(start.elapsed()));
    }
    let start = Instant::now();
    a.work_online();
    b.work_online();
    while value(&a, y) != 4599 {
        assert!(start.elapsed() < Duration::from_secs(90), "reconnect");
        let tick = Instant::now();
        b.pump_sync();
        e.frame(&mut a, &mut c);
        pause(tick);
    }
    e.latencies.push(ms(start));
    e.print("E");
    a.stop_sharing();
    b.stop_sharing();
    let long = dir.path().join("Long.bae");
    for i in 0..20_000 {
        drag(&mut a, x, 5000 + i, i as u64 + 100);
    }
    a.save_as(&long).unwrap();
    let mut f = Samples::default();
    for _ in 0..5 {
        let mut fresh = doc();
        let start = Instant::now();
        fresh.open(&long).unwrap();
        let t = ms(start);
        f.times.push(t);
        assert_eq!(value(&fresh, x), 24999);
    }
    f.print("F");
}

fn cadence(a: &mut Document, b: &mut Document, path: &PrimPath, pointer_ms: u64) {
    let live = std::env::var_os("BAE_TEST_SCRUB").is_some();
    let session = bae_ui_motion::SharedSession::default();
    let mut sent = None;
    let mut times = Vec::new();
    let mut seen = 1;
    let mut latency = Vec::new();
    let mut pumps = Vec::new();
    let mut pointer = None;
    let mut delivered = 0;
    let mut last = None;
    let mut gap = Duration::ZERO;
    let start = Instant::now();
    let mut ops = 0;
    let seconds = 20;
    let frames = 120 + seconds * 60;
    for i in 0..frames {
        let now = Instant::now();
        if i == 120 {
            ops = bae_sync::test_file_operations();
        }
        times.push(now);
        if live {
            session.lock().scrub = Some(bae_ui_motion::session::Scrub {
                auto_key: false,
                path: path.clone(),
                attr: "transform:rotation".into(),
                time: Time::ZERO,
                value: bae_model::Value::Float((i + 2) as f64),
                peers: Vec::new(),
                committed: None,
            });
            let mut state = crate::collab::local_presence(
                b.author(),
                "test",
                egui::Color32::WHITE,
                Some(&*session.craft()),
                None,
                None,
                None,
                "motion",
            );
            state.pointer = Some(bae_sync::PointerPos {
                at: Some([i as f64, 0.]),
                ..Default::default()
            });
            if matches!(
                crate::collab::presence_step_with_pointer(
                    sent.as_ref(),
                    &state,
                    now,
                    Duration::from_millis(300),
                    Duration::from_millis(300)
                ),
                crate::collab::PresenceStep::Send
            ) {
                b.sharing_mut()
                    .unwrap()
                    .connection_mut()
                    .unwrap()
                    .set_presence(state.clone());
                sent = Some((state, now));
            }
        } else {
            drag(b, path, 2 + i, 9);
        }
        if !live
            && pointer.is_none_or(|p| now.duration_since(p) >= Duration::from_millis(pointer_ms))
        {
            let link = b.sharing_mut().unwrap().connection_mut().unwrap();
            let mut state = link.local_presence().cloned().unwrap_or_default();
            state.pointer = Some(bae_sync::PointerPos {
                at: Some([i as f64, 0.]),
                ..Default::default()
            });
            link.set_presence(state);
            pointer = Some(now);
        }
        b.pump_sync();
        let t = Instant::now();
        let outcome = a.pump_sync().unwrap().outcome;
        pumps.push(ms(t));
        assert!(outcome.errors.is_empty());
        let got = if live {
            a.sharing()
                .unwrap()
                .connection()
                .unwrap()
                .presence()
                .first()
                .and_then(|p| p.state.extra.get("preview")?[0]["value"]["value"].as_f64())
                .unwrap_or_default() as usize
        } else {
            value(a, path)
        };
        if got > seen {
            let received = Instant::now();
            if i >= 120 {
                gap = gap.max(received.duration_since(last.unwrap_or(times[120])));
                latency.push(ms(times[got - 2]));
                delivered += 1;
            }
            last = Some(received);
            seen = got;
        }
        std::thread::sleep(
            (start + TICK * (i + 1) as u32).saturating_duration_since(Instant::now()),
        );
    }
    gap = gap.max(last.unwrap_or(times[120]).elapsed());
    let ops = (bae_sync::test_file_operations() - ops) as f64 / seconds as f64;
    latency.sort_by(f64::total_cmp);
    pumps.sort_by(f64::total_cmp);
    let p95 = |v: &[f64]| {
        v.get((v.len() * 95).div_ceil(100).saturating_sub(1))
            .copied()
            .unwrap_or_default()
    };
    eprintln!(
        "CADENCE pointer={pointer_ms} delivered={delivered} rate={:.2} p95={:.2} max={:?} gap={gap:?} ops={ops:.1} pump={:.3}",
        delivered as f64 / seconds as f64,
        p95(&latency),
        latency.last(),
        p95(&pumps)
    );
    let end = Instant::now();
    if live {
        assert_eq!(value(a, path), 1);
        drag(b, path, frames + 1, 9);
        let mut release = sent.unwrap().0;
        release.extra.remove("preview");
        b.sharing_mut()
            .unwrap()
            .connection_mut()
            .unwrap()
            .set_presence(release);
    }
    while value(a, path) != frames + 1 {
        assert!(end.elapsed() < Duration::from_secs(60));
        a.pump_sync();
        b.pump_sync();
        std::thread::sleep(TICK);
    }
    eprintln!("RELEASE {:.2}", ms(end));
    b.stop_sharing();
    a.stop_sharing();
}

/// A comp of `n` layers: keyframes on every second one, an expression on every
/// seventh.
fn film(d: &mut Document, n: usize) -> Vec<PrimPath> {
    let comp = run(
        d,
        "comp.create",
        json!({"name":"Film","width":320,"height":180,"fps":60}),
    )["path"]
        .clone();
    let layers: Vec<_> = (0..n)
        .map(|i| json!({"name":format!("L{i}"),"comp":comp,"kind":"solid","size":[16,16]}))
        .collect();
    let paths: Vec<PrimPath> = serde_json::from_value(
        run(d, "layer.create_many", json!({"layers":layers}))["paths"].clone(),
    )
    .unwrap();
    for (i, path) in paths.iter().enumerate() {
        if i % 2 == 0 {
            for (at, value) in [(0., 0.), (1., 90.), (2., 45.)] {
                run(
                    d,
                    "key.set",
                    json!({"path":path,"attr":"transform:rotation",
                        "time":Time::from_seconds(at),
                        "keyframe":{"value":{"type":"float","value":value}}}),
                );
            }
        }
        if i % 7 == 0 {
            run(
                d,
                "attr.set_expression",
                json!({"path":path,"attr":"transform:opacity","source":"50 + 20 * Math.sin(time)"}),
            );
        }
    }
    paths
}

fn env(name: &str, or: &str) -> Vec<usize> {
    std::env::var(name)
        .unwrap_or_else(|_| or.into())
        .split(',')
        .map(|n| n.parse().unwrap())
        .collect()
}

/// How long taking in edits of one value each takes that arrive in one frame.
#[test]
#[ignore = "timing"]
fn edits_at_once() {
    let root = SublayerId::root();
    for n in env("BAE_TEST_LAYERS", "1000,3000") {
        for edits in env("BAE_TEST_EDITS", "1,2,10") {
            let mut a = doc();
            let paths = film(&mut a, n);
            let mut b = doc();
            let snapshot = a.stage().sublayer(&root).unwrap().export_snapshot();
            b.project
                .stage
                .import_updates(&root, &snapshot.unwrap())
                .unwrap();
            let times: Vec<f64> = (0..20)
                .map(|round| {
                    let updates: Vec<_> = (0..edits)
                        .map(|i| {
                            let since = a.stage().sublayer(&root).unwrap().version();
                            drag(&mut a, &paths[i], round * edits + i + 1, i as u64);
                            let layer = a.stage().sublayer(&root).unwrap();
                            layer.export_updates(&since).unwrap()
                        })
                        .collect();
                    let start = Instant::now();
                    let event = b.project.stage.import_updates_batch(&root, &updates);
                    let took = ms(start);
                    assert!(!event.unwrap().changes.is_empty());
                    took
                })
                .collect();
            let later = times[1..].iter().copied().fold(0., f64::max);
            eprintln!(
                "PASTE edits base={n} at_once={edits} first={:.2} later={later:.2}",
                times[0]
            );
        }
    }
}

/// How long the receiving side's UI thread is held by one paste, and by its
/// undo: the longest pump of the frames until it is there.
#[test]
#[ignore = "timing"]
fn paste_stalls() {
    for n in env("BAE_TEST_LAYERS", "300") {
        for pasted in env("BAE_TEST_PASTED", "50,300,1000") {
            for busy in env("BAE_TEST_BUSY", "0,1") {
                // Whether the user plays or does something.
                bae_gpu::warm_up::set_playing(busy == 1);
                let dir = tempfile::tempdir().unwrap();
                let file = dir.path().join("Test.bae");
                let mut a = doc();
                let paths = film(&mut a, n);
                let comp = paths[0].parent().unwrap().parent().unwrap();
                a.save_as(&file).unwrap();
                let mut b = doc();
                b.open(&file).unwrap();
                let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
                a.share(ClientId::new("one").unwrap(), wake.clone())
                    .unwrap();
                b.share(ClientId::new("two").unwrap(), wake).unwrap();
                drag(&mut b, &paths[1], 1, 1);
                let limit = Instant::now() + Duration::from_secs(90);
                while !online(&a) || !online(&b) || value(&a, &paths[1]) != 1 {
                    assert!(Instant::now() < limit, "connection");
                    a.pump_sync();
                    b.pump_sync();
                    std::thread::sleep(TICK);
                }
                let copied: Vec<_> = paths.iter().cycle().take(pasted).cloned().collect();
                let clip = bae_motion::layer::copy_layers(b.stage(), &copied, Time::ZERO);
                for (id, params, expected) in [
                    (
                        "layer.paste",
                        json!({"comp":comp,"layers":clip}),
                        n + pasted,
                    ),
                    (ids::UNDO, json!({}), n),
                    (ids::REDO, json!({}), n + pasted),
                ] {
                    let sent = Instant::now();
                    run(&mut b, id, params);
                    let own = ms(sent);
                    let mut worst = 0f64;
                    let mut send = 0f64;
                    // Over how many frames it came in.
                    let mut frames = 0;
                    let held =
                        |d: &Document| d.stage().sublayer(&SublayerId::root()).unwrap().version();
                    loop {
                        assert!(sent.elapsed() < Duration::from_secs(90), "{id}");
                        let before = held(&a);
                        let tick = Instant::now();
                        b.pump_sync();
                        send = send.max(ms(tick));
                        let tick = Instant::now();
                        a.pump_sync();
                        worst = worst.max(ms(tick));
                        frames += usize::from(held(&a) != before);
                        let layers = bae_motion::query::comp_layers(a.stage(), &comp).len();
                        if layers == expected && held(&a) == held(&b) {
                            break;
                        }
                        pause(tick);
                    }
                    eprintln!(
                        "PASTE base={n} pasted={pasted} busy={busy} {id} own={own:.1} send={send:.1} \
                     receive={worst:.1} frames={frames} arrived={:.0}",
                        ms(sent)
                    );
                }
                a.stop_sharing();
                b.stop_sharing();
            }
        }
    }
}

/// How long the UI thread is held while the project is saved, saved again,
/// written as an auto-save copy, left alone, while a named version is written
/// into it, and (shared) while the folder asks for a whole snapshot of it: the
/// longest of the frames meanwhile, one every millisecond, so that a short
/// wait for the document is met too. `BAE_TEST_PROJECT` (a `.bae` or `.aep`)
/// instead of made-up layers, saved as `BAE_TEST_FILE` (`Test.baez`).
#[test]
#[ignore = "timing"]
fn save_stalls() {
    let project = std::env::var_os("BAE_TEST_PROJECT").map(PathBuf::from);
    let sizes = match &project {
        Some(_) => vec![0],
        None => env("BAE_TEST_LAYERS", "100,500,2000"),
    };
    for n in sizes {
        let dir = tempfile::tempdir().unwrap();
        let name = std::env::var("BAE_TEST_FILE");
        let file = dir.path().join(name.as_deref().unwrap_or("Test.bae"));
        let mut a = doc();
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
        a.save_on_worker(wake.clone());
        let layer = match &project {
            Some(path) => {
                a.open(path).unwrap();
                let comps = bae_motion::query::comps(a.stage());
                comps
                    .iter()
                    .flat_map(|c| bae_motion::query::comp_layers(a.stage(), c))
                    .next()
                    .unwrap()
            }
            None => film(&mut a, n)[1].clone(),
        };
        let mut tick = 0;
        // One turn of the event loop: a drag's edit, then what
        // `about_to_wait` asks of the document. The parts, longest first.
        let mut frame = |a: &mut Document, edits: bool| {
            let start = Instant::now();
            let mut parts = Vec::new();
            let mut part = |name: &'static str, from: Instant| parts.push((ms(from), name));
            tick += 1;
            let t = Instant::now();
            if edits {
                drag(a, &layer, tick, 7);
            }
            part("edit", t);
            let t = Instant::now();
            a.pump_sync();
            part("pump", t);
            let t = Instant::now();
            let done = a.poll_save();
            part("poll_save", t);
            let t = Instant::now();
            a.tick_versions(t);
            a.prepare_versions();
            part("versions", t);
            let t = Instant::now();
            drop(a.crash_snapshot());
            part("crash", t);
            let t = Instant::now();
            a.is_dirty();
            part("dirty", t);
            let all = ms(start);
            parts.sort_by(|a, b| b.0.total_cmp(&a.0));
            (all, parts, done)
        };
        for shared in [false, true] {
            if shared {
                a.share(ClientId::new("one").unwrap(), wake.clone())
                    .unwrap();
                while !online(&a) {
                    a.pump_sync();
                    std::thread::sleep(TICK);
                }
            }
            for what in [
                "first", "again", "again", "again", "auto", "idle", "snapshot", "version",
            ] {
                if (what == "snapshot") != shared && ["snapshot", "version"].contains(&what) {
                    continue;
                }
                if what == "version" {
                    // Written alone only into a project that has no edits.
                    a.save_as(&file).unwrap();
                    while frame(&mut a, false).2.is_none() {}
                    a.create_version("Version", "").unwrap();
                }
                let mut worst = (0., Vec::new());
                let mut over = 0;
                let mut keep = |all: f64, parts: Vec<(f64, &'static str)>| {
                    over += (all > 1.) as usize;
                    if all > worst.0 {
                        worst = (all, parts);
                    }
                };
                let start = Instant::now();
                let mut copy = None;
                let mut log = None;
                match what {
                    "first" | "again" => a.save_as(&file).unwrap(),
                    "version" => a.save_versions(true).unwrap(),
                    "auto" => {
                        let job = a.copy_job();
                        let to = dir.path().join("Copy.bae");
                        copy = Some(std::thread::spawn(move || job.write(&to).unwrap()));
                    }
                    // Without its log the folder needs all of it again.
                    "snapshot" => {
                        let own = largest_log(dir.path());
                        std::fs::remove_file(&own).unwrap();
                        log = Some(own);
                    }
                    _ => {}
                }
                keep(ms(start), vec![(ms(start), "begin")]);
                loop {
                    let turn = Instant::now();
                    let (all, parts, done) = frame(&mut a, what != "version");
                    keep(all, parts);
                    if let Some(done) = done {
                        done.result.unwrap();
                        break;
                    }
                    if copy.as_ref().is_some_and(|c| c.is_finished())
                        || log.as_ref().is_some_and(|l| l.exists())
                        || what == "idle" && start.elapsed() > Duration::from_secs(1)
                        || what == "version" && !a.versions.lock().unsaved()
                    {
                        break;
                    }
                    assert!(start.elapsed() < Duration::from_secs(60), "{what}");
                    std::thread::sleep(Duration::from_millis(1).saturating_sub(turn.elapsed()));
                }
                eprintln!(
                    "SAVE layers={n} shared={shared} {what} took={:.0} worst={:.1} over1ms={over} {}",
                    ms(start),
                    worst.0,
                    (worst.1.iter().take(3))
                        .map(|(ms, name)| format!("{name}={ms:.1} "))
                        .collect::<String>()
                );
            }
        }
        let t = Instant::now();
        a.stop_sharing();
        let close = ms(t);
        let t = Instant::now();
        a.new_project();
        eprintln!("CLOSE layers={n} stop={close:.1} new_project={:.1}", ms(t));
    }
}

/// The largest `.log` anywhere in `dir`: the shared document's.
fn largest_log(dir: &Path) -> PathBuf {
    let mut stack = vec![dir.to_path_buf()];
    let mut best = (0, PathBuf::new());
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(dir).unwrap().map(Result::unwrap) {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|e| e == "log") {
                best = best.max((entry.metadata().unwrap().len(), path));
            }
        }
    }
    best.1
}

//! (Temporary.) How long a frame of the Project panel takes with 5000 items.

use super::*;

fn median(mut all: Vec<f64>) -> (f64, f64) {
    all.sort_by(f64::total_cmp);
    (all[all.len() / 2], all[all.len() * 95 / 100])
}

#[test]
fn five_thousand_items() {
    let mut h = Harness::new();
    let author = h.author.clone();
    h.stage
        .transact(&author, "Many", |tx| {
            for i in 0..5000 {
                let folder = i % 50 == 0;
                let parent = format!("/bin_{}", i / 50);
                let path = if folder { parent } else { format!("{parent}/item_{i}") };
                let path = PrimPath::new(&path).unwrap();
                let kind = if folder {
                    bae_model::PrimType::FOLDER
                } else {
                    bae_model::PrimType::ASSET
                };
                tx.apply(bae_model::Op::CreatePrim {
                    path: path.clone(),
                    specifier: Default::default(),
                    prim_type: Some(kind),
                    index: None,
                })?;
                let mut set = |attr: &str, value: Value| {
                    tx.apply(bae_model::Op::SetValue {
                        path: path.clone(),
                        attr: attr.into(),
                        value: Some(value),
                    })
                };
                set("name", Value::String(format!("Shot {i} take {}.mov", i % 7)))?;
                if !folder {
                    set("width", Value::Int(1920))?;
                    set("height", Value::Int(1080))?;
                    set("frame_rate", Value::Float(25.0))?;
                }
            }
            Ok::<_, bae_model::ModelError>(())
        })
        .unwrap();
    let mut project = ProjectPanel::default();
    let frame = |h: &Harness, project: &mut ProjectPanel, events: Vec<Event>| {
        let began = std::time::Instant::now();
        h.frame("project", project, events);
        began.elapsed().as_secs_f64() * 1e3
    };
    for _ in 0..5 {
        frame(&h, &mut project, Vec::new());
    }
    let still = (0..60).map(|_| frame(&h, &mut project, Vec::new())).collect();
    let mut scroll = Vec::new();
    for i in 0..200 {
        let mut events = Vec::new();
        pointer(&mut events, pos2(300.0, 400.0), None);
        events.push(Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(0.0, if i < 100 { -400.0 } else { 300.0 }),
            phase: egui::TouchPhase::Move,
            modifiers: Default::default(),
        });
        scroll.push(frame(&h, &mut project, events));
    }
    let mut search = Vec::new();
    for i in 0..60 {
        let text = ["s", "sh", "shot 1", "shot 12", "take 3", ""][i % 6].to_owned();
        h.session().lock().project_search = Some(text);
        search.push(frame(&h, &mut project, Vec::new()));
    }
    for (what, all) in [("still", still), ("scroll", scroll), ("search", search)] {
        let (half, most) = median(all);
        println!("SPEED {what}: median {half:.3} ms, 95 % under {most:.3} ms");
    }
}

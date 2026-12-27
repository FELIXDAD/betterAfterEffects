
/// Not a test: what Effect Controls draws of every effect, folded and open, in both languages,
/// what it asks for when its rows are clicked and dragged, and how long twenty effects take.
#[test]
fn what_every_effect_draws() {
    use std::fmt::Write as _;
    let mut fx = Fx::new();
    bae_ui::theme::apply(&fx.ctx);
    fx.resources.insert(crate::tracker::camera::Shared::default());
    fx.resources.insert(crate::tracker::stabilizer::Shared::default());
    let layer = fx.comp_with_layer();
    let all: std::collections::BTreeSet<String> = registries(&fx.resources)
        .unwrap()
        .defs
        .snapshot()
        .iter()
        .map(|e| e.item().match_name.clone())
        .collect();
    let mut drawn = String::new();
    let run = |fx: &Fx, panel: &mut crate::EffectControlsPanel, events: Vec<egui::Event>, time: f64| {
        let mut requests = PanelRequests::default();
        let id = PanelId::new("effect_controls");
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(420.0, 5000.0))),
            time: Some(time),
            events,
            ..Default::default()
        };
        let mut out = fx.ctx.run_ui(raw, |ui| {
            let mut cx = PanelContext::new(
                &id, "Effect Controls", &fx.stage, &fx.author, &fx.resources, &mut requests,
            );
            panel.ui(ui, &mut cx);
        });
        out.textures_delta.clear();
        (requests, out)
    };
    let mut now = 0.0;
    let mut tick = || {
        now += 0.4;
        now
    };
    let dump = |out: &egui::FullOutput| {
        let mut lines = Vec::new();
        for s in &out.shapes {
            let r = s.shape.visual_bounding_rect();
            if !r.is_positive() || !s.clip_rect.intersects(r) {
                continue;
            }
            let what = match &s.shape {
                egui::Shape::Text(t) => format!("“{}” {:?}", t.galley.text(), t.galley.job.sections.first().map(|s| s.format.color)),
                egui::Shape::Rect(r) => format!("rect {:?} {:?}", r.fill, r.stroke.color),
                egui::Shape::LineSegment { stroke, .. } => format!("line {:?}", stroke.color),
                other => format!("{:?}", std::mem::discriminant(other)),
            };
            lines.push(format!("{:.1} {:.1} {:.1} {:.1} {what}", r.min.y, r.min.x, r.max.x, r.max.y));
        }
        lines.join("\n")
    };
    let session = fx.resources.get::<SharedSession>().unwrap().clone();
    let mut count = 0;
    for name in &all {
        let one = std::panic::AssertUnwindSafe(|| {
            let effect = fx.apply(&layer, name);
            let Some(def) = definition(name) else { return };
            if !fx.stage.has_prim(&effect) {
                return;
            }
            count += 1;
            for lang in [bae_ui::i18n::Lang::En, bae_ui::i18n::Lang::Zh] {
                bae_ui::i18n::set_lang(lang);
                let mut panel = crate::EffectControlsPanel::default();
                for open in [None, Some(true), Some(false)] {
                    if let Some(open) = open {
                        panel.controls.twirl_all(&effect, &def, open);
                    }
                    run(&fx, &mut panel, Vec::new(), tick());
                    let (_, out) = run(&fx, &mut panel, Vec::new(), tick());
                    writeln!(drawn, "== {name} {lang:?} {open:?}\n{}", dump(&out)).unwrap();
                }
            }
            bae_ui::i18n::set_lang(bae_ui::i18n::Lang::En);
            // Its rows, clicked at the twirl, the stopwatch, the name and dragged at the value.
            let mut panel = crate::EffectControlsPanel::default();
            for row in 0..9 {
                let y = 12.0 + 17.0 * row as f32;
                for (x, by) in [(9.0, 0.0), (24.0, 0.0), (38.0, 0.0), (90.0, 0.0), (238.0, 0.0), (238.0, 30.0)] {
                    let at = egui::pos2(x, y);
                    let button = |pos, pressed| egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    };
                    let to = egui::pos2(x + by, y);
                    let mut asked = Vec::new();
                    for events in [
                        vec![egui::Event::PointerMoved(at)],
                        vec![button(at, true)],
                        vec![egui::Event::PointerMoved(to)],
                        vec![button(to, false)],
                        Vec::new(),
                    ] {
                        let (requests, _) = run(&fx, &mut panel, events, tick());
                        asked.extend(requests.invocations.iter().map(|i| format!("{} {}", i.id, i.params)));
                    }
                    let mut s = session.lock();
                    if let Some(scrub) = s.scrub.take() {
                        asked.push(format!("shows {} {} {:?}", scrub.path, scrub.attr, scrub.value));
                    }
                    if let Some(pick) = s.point_pick.take() {
                        asked.push(format!("places {pick:?}"));
                    }
                    drop(s);
                    if !asked.is_empty() {
                        writeln!(drawn, "at {x} {y} by {by}: {}", asked.join(" | ")).unwrap();
                    }
                }
            }
            fx.run("effect.remove", json!({"effects": [effect]}));
        });
        if std::panic::catch_unwind(one).is_err() {
            println!("ended: {name}");
            writeln!(drawn, "== {name} ended").unwrap();
            for effect in bae_motion::effect::effects_of(&fx.stage, &layer) {
                fx.run("effect.remove", json!({"effects": [effect]}));
            }
        }
    }
    println!("{count} effects of {}", all.len());
    std::fs::write(std::env::var("DRAWN").unwrap(), &drawn).unwrap();
    for name in all.iter().filter(|n| n.starts_with("ADBE")).step_by(9).take(20) {
        fx.apply(&layer, name);
    }
    let mut panel = crate::EffectControlsPanel::default();
    let mut times: Vec<_> = (0..80)
        .map(|_| {
            let (at, time) = (std::time::Instant::now(), tick());
            run(&fx, &mut panel, Vec::new(), time);
            at.elapsed().as_secs_f64() * 1e3
        })
        .collect();
    times.sort_by(f64::total_cmp);
    println!("FRAME twenty effects: {:.2} ms", times[40]);
}

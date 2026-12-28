use bae_aex::effect::dialog::{self, DialogAction};
use egui::{Event, Key, RawInput, vec2};

use super::header::{effect_menu, effect_menu_lines};
use super::rows::*;
use super::value::*;
use super::*;

/// A side of nothing: what a row is without one.
struct Nothing;

fn controls(prim: &str, def: Option<EffectDef>, match_name: &str) -> Controls {
    Controls {
        prim: PrimPath::new(prim).unwrap(),
        match_name: match_name.to_owned(),
        def: def.map(Arc::new),
        enabled: true,
        inside: Vec::new(),
    }
}

/// Rows as high as the craft wants, headers too, one under the other.
#[test]
fn rows_are_as_high_as_asked_for() {
    for (look, pitch) in [
        (Look::default(), 17.0),
        (
            Look {
                row: 21.0,
                line: 0.0,
                ..Look::default()
            },
            21.0,
        ),
    ] {
        let ctx = egui::Context::default();
        let mut tops = Vec::new();
        let mut output = ctx.run_ui(RawInput::default(), |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            tops.clear();
            for _ in 0..3 {
                tops.push(ui.cursor().top());
                ae_row(ui, &look, |ui, _| ui.label("Position"));
            }
        });
        output.textures_delta.clear();
        assert_eq!([tops[1] - tops[0], tops[2] - tops[1]], [pitch; 2]);
    }
}

/// What does not fit in a row makes none of those below it wider: their values start where the
/// others' do.
#[test]
fn a_row_too_wide_leaves_the_columns_where_they_are() {
    let ctx = egui::Context::default();
    let look = Look::default();
    let screen_rect = Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(320.0, 200.0)));
    let raw = RawInput {
        screen_rect,
        ..Default::default()
    };
    let mut starts = Vec::new();
    let mut output = ctx.run_ui(raw, |ui| {
        starts.clear();
        for wide in [10.0, 900.0, 10.0] {
            let row = ae_row(ui, &look, |ui, _| {
                starts.push(value_x(ui, &look));
                ui.allocate_space(vec2(wide, 10.0));
            });
            assert!(row.response.rect.width() >= wide);
        }
    });
    output.textures_delta.clear();
    assert_eq!(starts, [starts[0]; 3]);
}

/// What is fixed on a clip is one prim: each part opens and closes for itself, and its
/// parameters are the clip's attributes.
#[test]
fn what_is_fixed_on_a_clip_is_kept_apart() {
    let mut motion = bae_effects::get("ADBE Grid").unwrap().def().clone();
    motion.category = FIXED.into();
    motion.params.truncate(1);
    motion.params[0].match_name = Some("transform:position".into());
    let id = motion.params[0].id;
    assert_eq!(attr_of(&motion, id), "transform:position");
    let clip = "/sequence/tracks/v1/clip";
    let motion = controls(clip, Some(motion), "motion");
    let mut opacity = motion.clone();
    opacity.match_name = "opacity".into();
    let mut state = ControlsState::default();
    state.set_key_open(motion.key(), false);
    assert!(state.collapsed.contains(&motion.key()));
    assert!(!state.collapsed.contains(&opacity.key()));
    // An effect is what its path says, for the keys of BAE's timeline too.
    let effect = controls("/comp/layers/a/effects/fx", None, "ADBE Grid");
    state.set_open(&effect.prim, false);
    assert!(state.collapsed.contains(&effect.key()));
}

impl ControlsSide for Nothing {
    fn value(&mut self, _: &Stage, _: &PrimPath, _: &str, _: Time) -> Option<Value> {
        None
    }
    fn preview(&self, _: &PrimPath, _: &str) -> Option<Value> {
        None
    }
    fn edit(&mut self, _: &mut PanelContext<'_>, _: &PrimPath, _: &str, _: Time, _: Edit) {}
    fn let_go(&mut self) {}
    fn is_selected(&self, _: &Controls) -> bool {
        false
    }
    fn click(&mut self, _: &mut PanelContext<'_>, _: &Controls, _: Modifiers) {}
}

#[test]
fn supervised_button_click_dispatches_once_with_disk_id_and_time() {
    let stage = Stage::new();
    let author = bae_model::AuthorId::new("user:test").unwrap();
    let resources = bae_app::Resources::new();
    let id = bae_ui::PanelId::new("effect_controls");
    let effect = PrimPath::new("/comp/layers/solid/effects/fx").unwrap();
    let def = bae_effects::get("ADBE Grid").unwrap().def().clone();
    let mut param = def.param(4).unwrap().clone();
    param.id = 239;
    param.kind = ParamKind::Button;
    let time = Time::from_seconds(3.5);
    for (supervise, disabled, caption, clicks) in [
        (true, false, Some("Edit"), 1),
        (true, true, Some("Edit"), 0),
        (false, false, Some("Edit"), 0),
        (true, false, None, 0),
    ] {
        param.flags.supervise = supervise;
        param.flags.disabled = disabled;
        let ctx = egui::Context::default();
        let mut requests = bae_ui::PanelRequests::default();
        let pos = pos2(8., 8.);
        for events in [
            vec![],
            vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: Modifiers::NONE,
                },
            ],
            vec![Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            }],
        ] {
            let mut output = ctx.run_ui(
                RawInput {
                    events,
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(500., 200.))),
                    ..Default::default()
                },
                |ui| {
                    let mut cx = PanelContext::new(
                        &id,
                        "Effect Controls",
                        &stage,
                        &author,
                        &resources,
                        &mut requests,
                    );
                    let of = controls(effect.as_str(), None, "ADBE Grid");
                    let row = OwnRow {
                        of: &of,
                        def: &def,
                        param: &param,
                        depth: 1,
                        now: time,
                    };
                    value_control(
                        ui,
                        &mut cx,
                        &mut Nothing,
                        row,
                        None,
                        "Edit",
                        false,
                        caption,
                        None,
                    );
                },
            );
            output.textures_delta.clear();
        }
        assert_eq!(requests.invocations.len(), clicks);
        if let Some(inv) = requests.invocations.first() {
            assert_eq!(inv.id, dialog::ACTION);
            let request: dialog::Request = serde_json::from_value(inv.params.clone()).unwrap();
            assert_eq!(request.effect, effect);
            assert_eq!(request.action, DialogAction::Button(239));
            assert_eq!(request.time, time);
        }
    }
}

/// An effect name's right-click menu lists its system menu lines by hand:
/// they are the drawn ones (titles, order, greying).
#[test]
fn effect_menu_system_lines_are_the_drawn_ones() {
    let stage = Stage::new();
    let author = bae_model::AuthorId::new("user:test").unwrap();
    let resources = bae_app::Resources::new();
    let id = bae_ui::PanelId::new("effect_controls");
    let mut requests = bae_ui::PanelRequests::default();
    let mut cx = PanelContext::new(
        &id,
        "Effect Controls",
        &stage,
        &author,
        &resources,
        &mut requests,
    );
    let effect = PrimPath::new("/comp/layers/solid/effects/fx").unwrap();
    for match_name in ["ADBE Fractal Noise", "ADBE Gaussian Blur 2"] {
        let def = bae_effects::get(match_name).map(|e| e.def().clone());
        let ctx = bae_ui::testing::ctx_with_fonts();
        let drawn = bae_ui::testing::drawn_menu_lines(&ctx, |ui| {
            let of = controls(effect.as_str(), def.clone(), match_name);
            effect_menu(ui, &mut cx, &mut Nothing, &of, Time::ZERO);
        });
        let lines = bae_ui::native_menu::top_lines(&effect_menu_lines(match_name, def.as_ref()));
        assert_eq!(lines.len(), 4);
        assert_eq!(lines, drawn, "{match_name}");
    }
}

/// AE 26.2's Roto Brush shows Quality only for Version 2.0 (4.0 by
/// default) and never its Strokes.
#[test]
fn roto_brush_hides_quality_but_for_version_2() {
    let roto = bae_effects::get(bae_vision::ROTO).unwrap().def().clone();
    let quality = roto.param(2).unwrap();
    for (version, hidden) in [
        (None, true),
        (Some(1), true),
        (Some(2), false),
        (Some(4), true),
    ] {
        let mut read = |id: u32| {
            (id == 1)
                .then(|| version.map(Value::Int))
                .flatten()
                .or_else(|| roto.param(id).and_then(|p| p.default.clone()))
        };
        assert_eq!(hidden_by(&roto, quality, &mut read), hidden, "{version:?}");
    }
    assert!(hidden_by(&roto, roto.param(44).unwrap(), &mut |_| None));
    assert_eq!(roto.param(1).unwrap().default, Some(Value::Int(4)));
}

/// AE 26.2's Exposure greys the groups Channels does not use.
#[test]
fn exposure_channels_grey_the_unused_groups() {
    let exposure = bae_effects::get("ADBE Exposure2").unwrap().def().clone();
    for (channels, greyed) in [(1, 7..=21), (2, 2..=6)] {
        for p in exposure.params.iter().filter(|p| (2..=21).contains(&p.id)) {
            let mut read = |id: u32| (id == 1).then_some(Value::Int(channels));
            assert_eq!(
                greyed_by(&exposure, p, &mut read),
                greyed.contains(&p.id),
                "{channels} {}",
                p.id
            );
        }
    }
}

/// AE 26.2 greys Hue/Saturation's Colorize rows while Colorize is off,
/// and Channel Control and the range values while it is on.
#[test]
fn colorize_greys_the_rows_it_switches_off() {
    let hue = bae_effects::get("ADBE HUE SATURATION")
        .unwrap()
        .def()
        .clone();
    for (colorize, greyed) in [(false, &[8, 9, 10][..]), (true, &[2, 4, 5, 6][..])] {
        for p in &hue.params {
            let mut read = |id: u32| (id == 7).then_some(Value::Bool(colorize));
            assert_eq!(
                greyed_by(&hue, p, &mut read),
                greyed.contains(&p.id),
                "{colorize} {}",
                p.id
            );
        }
    }
}

/// AE 26.2 shows a fixed slider with the percent flag as its share of the
/// valid range: Change to Color's Hue tolerance 0.1 of 0–2 as 5.0 %,
/// Glow's A & B Midpoint 0.5 of 0.01–0.99 as 50 %.
#[test]
fn fixed_percent_sliders_show_their_share_of_the_range() {
    let stage = Stage::new();
    for (name, id, stored, shown) in [
        ("ADBE Change To Color", 5, 0.1, "5.0"),
        ("ADBE Glo2", 11, 0.5, "50"),
        ("ADBE Fill", 5, 1.0, "100.0"),
    ] {
        let def = bae_effects::get(name).unwrap().registered_def();
        let param = def.param(id).unwrap();
        let (scale, decimals, offset) = display_scale(&stage, &def, param).unwrap();
        assert_eq!(
            format!("{:.decimals$}", (stored - offset) * scale),
            shown,
            "{name}"
        );
    }
}

/// AE 26.2 shows Levels' levels in the project's units.
#[test]
fn levels_levels_show_in_the_projects_units() {
    let levels = bae_effects::get("ADBE Easy Levels2").unwrap().def().clone();
    let mut stage = Stage::new();
    let mut reg = bae_model::CommandRegistry::with_builtins();
    bae_motion::register_commands(&mut reg);
    let author = bae_model::AuthorId::new("user:test").unwrap();
    for (depth, shown) in [
        ("8", (255.0, 1, 0.0)),
        ("16", (32768.0, 1, 0.0)),
        ("32", (1.0, 4, 0.0)),
    ] {
        reg.execute(
            &mut stage,
            &author,
            "project.set_settings",
            json!({ "bit_depth": depth }),
        )
        .unwrap();
        for id in [3, 4, 6, 7] {
            let param = levels.param(id).unwrap();
            assert_eq!(
                display_scale(&stage, &levels, param),
                Some(shown),
                "{depth} {id}"
            );
        }
        // Gamma is shown as it is.
        assert_eq!(
            display_scale(&stage, &levels, levels.param(5).unwrap()),
            None
        );
        // Levels (Individual Controls): every channel's group.
        let pro = bae_effects::get("ADBE Pro Levels2").unwrap().def().clone();
        for channel in 0..5 {
            let [black, white, gamma, out_black, out_white] = levels_ids(&pro, channel);
            for id in [black, white, out_black, out_white] {
                assert_eq!(
                    display_scale(&stage, &pro, pro.param(id).unwrap()),
                    Some(shown)
                );
            }
            assert_eq!(display_scale(&stage, &pro, pro.param(gamma).unwrap()), None);
        }
    }
}

/// AE 26.2's value column at panel widths it was measured at.
#[test]
fn the_value_column_is_half_the_panel_plus_15() {
    for (width, x) in [(320.0, 175.0), (520.0, 275.0), (1918.0, 974.0)] {
        let ctx = egui::Context::default();
        let mut got = 0.0;
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(2000., 200.))),
            ..Default::default()
        };
        let mut output = ctx.run_ui(raw, |ui| {
            ui.allocate_ui(vec2(width, ROW_H), |ui| got = value_x(ui, &Look::default()));
        });
        output.textures_delta.clear();
        assert_eq!(got, x, "{width}");
    }
}

/// AE 26.2 dims a greyed row's twirled-open slider, and dragging it does
/// nothing.
#[test]
fn a_greyed_rows_open_slider_ignores_drags() {
    let grid = bae_effects::get("ADBE Grid").unwrap().def().clone();
    let width = grid.param(4).unwrap().clone();
    for enabled in [true, false] {
        let ctx = egui::Context::default();
        let top = std::cell::Cell::new(0.0);
        let edits = std::cell::Cell::new(0);
        let frame = |events: Vec<Event>| {
            let raw = RawInput {
                events,
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(600., 200.))),
                ..Default::default()
            };
            let mut output = ctx.run_ui(raw, |ui| {
                ui.add_enabled_ui(enabled, |ui| {
                    top.set(ui.cursor().top());
                    let value = Value::Float(32.0);
                    if slider_area(ui, None, &width, "Width", [0.0, 100.0], Some(&value), 0.0)
                        .is_some()
                    {
                        edits.set(edits.get() + 1);
                    }
                });
            });
            output.textures_delta.clear();
        };
        frame(vec![]);
        let y = top.get() + ROW_H + (SLIDER_AREA_H - ROW_H) / 2.0;
        let button = |x: f32, pressed| Event::PointerButton {
            pos: egui::pos2(x, y),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(vec![
            Event::PointerMoved(egui::pos2(200.0, y)),
            button(200.0, true),
        ]);
        frame(vec![Event::PointerMoved(egui::pos2(400.0, y))]);
        frame(vec![button(400.0, false)]);
        assert_eq!(edits.get() > 0, enabled, "enabled {enabled}");
    }
}

/// The steps AE 26.2 takes per pixel dragged (slider ranges of Warp
/// Amount, S_WarpChroma's Steps, Gaussian Blur's Blurriness, Glow Width).
#[test]
fn drag_steps_follow_the_slider_range_as_in_ae() {
    for (span, step) in [
        (2.0, 0.01),
        (17.0, 0.1),
        (50.0, 0.1),
        (960.0, 1.0),
        (100.0, 1.0),
        (1000.0, 10.0),
        (0.0, 0.01),
    ] {
        assert!(
            (drag_step(span) - step).abs() < 1e-12,
            "{span}: {}",
            drag_step(span)
        );
    }
}

/// Dragging a parameter whose valid range is far wider than its slider
/// (Warp Amount: valid 0–32767, slider 0–2) moves by the slider's step:
/// 20 px from 0.5 is 0.7, as in AE (it was 20.5); Shift is 10 times,
/// Command a tenth. The values are exact, without float noise.
#[test]
fn dragging_moves_by_the_slider_step() {
    for (modifiers, want) in [
        (Modifiers::NONE, 0.7),
        (Modifiers::SHIFT, 2.5),
        (Modifiers::COMMAND, 0.52),
    ] {
        let ctx = egui::Context::default();
        let id = egui::Id::new("drag step test");
        let rect = std::cell::Cell::new(Rect::NOTHING);
        let frame = |events: Vec<Event>| {
            let raw = RawInput {
                events,
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(400., 100.))),
                ..Default::default()
            };
            let mut num = Num::None;
            let mut output = ctx.run_ui(raw, |ui| {
                num = hot_number(
                    ui,
                    id,
                    0.5,
                    3,
                    0.0..=32767.0,
                    drag_step(2.0),
                    "",
                    "Warp Amount",
                    false,
                );
                rect.set(ui.min_rect());
            });
            output.textures_delta.clear();
            num
        };
        frame(vec![]);
        let at = rect.get().left_center() + vec2(4.0, 0.0);
        let button = |x: f32, pressed| Event::PointerButton {
            pos: egui::pos2(x, at.y),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers,
        };
        frame(vec![
            Event::ModifiersChanged(modifiers),
            Event::PointerMoved(at),
            button(at.x, true),
        ]);
        for dx in 1..=20 {
            frame(vec![Event::PointerMoved(egui::pos2(
                at.x + dx as f32,
                at.y,
            ))]);
        }
        let end = frame(vec![button(at.x + 20.0, false)]);
        let Num::Commit(v) = end else {
            panic!("no commit with {modifiers:?}");
        };
        assert_eq!(v, want, "{modifiers:?}");
    }
}

#[test]
fn effect_text_previews_while_typing_and_commits_once_on_enter() {
    let ctx = egui::Context::default();
    let id = egui::Id::new("fx text test");
    let frame = |events: Vec<Event>| {
        let raw = RawInput {
            events,
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(400., 200.))),
            ..Default::default()
        };
        let mut edit = Edit::None;
        let mut output = ctx.run_ui(raw, |ui| edit = text_field(ui, id, "Text"));
        output.textures_delta.clear();
        edit
    };
    let enter = |modifiers| Event::Key {
        key: Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    };
    frame(vec![]);
    ctx.memory_mut(|m| m.request_focus(id));
    frame(vec![]);
    // Typing (Shift+Enter breaks the line) only previews...
    let typed = vec![Event::Text("ab".into()), enter(Modifiers::SHIFT)];
    assert!(matches!(frame(typed), Edit::Live(_)), "preview, no command");
    assert!(matches!(frame(vec![]), Edit::None));
    // ...Enter commits it all at once.
    let Edit::Commit(Value::String(text)) = frame(vec![enter(Modifiers::NONE)]) else {
        panic!("no commit on Enter");
    };
    assert_eq!(text, "ab\nText");
    assert!(matches!(frame(vec![]), Edit::None), "committed once");
}

/// A side laid out as Premiere's panel is, that writes down what it is asked.
#[derive(Default)]
struct Premiere {
    did: Vec<String>,
    beside: Vec<Rect>,
}

impl ControlsSide for Premiere {
    fn look(&self) -> Look {
        Look {
            row: 21.0,
            line: 0.0,
            value_x: |_| 150.0,
            beside: 200.0,
            key_buttons: true,
            reset_buttons: true,
            starts_closed: true,
        }
    }
    fn value(&mut self, _: &Stage, _: &PrimPath, _: &str, _: Time) -> Option<Value> {
        None
    }
    fn preview(&self, _: &PrimPath, _: &str) -> Option<Value> {
        None
    }
    fn edit(&mut self, _: &mut PanelContext<'_>, _: &PrimPath, _: &str, _: Time, _: Edit) {}
    fn let_go(&mut self) {}
    fn act(&mut self, _: &mut PanelContext<'_>, act: Do<'_>) {
        self.did.push(match act {
            Do::Reset { of, .. } => format!("all of {}", of.match_name),
            Do::ResetValue { at, .. } => at.attr.to_owned(),
            act => format!("{act:?}"),
        });
    }
    fn is_selected(&self, _: &Controls) -> bool {
        false
    }
    fn click(&mut self, _: &mut PanelContext<'_>, _: &Controls, _: Modifiers) {}
    fn row(&mut self, _: &mut Ui, _: &mut PanelContext<'_>, _: At<'_>, _: &Response, beside: Rect) {
        self.beside.push(beside);
    }
    fn header(&mut self, _: &mut Ui, _: &mut PanelContext<'_>, _: &Controls, beside: Rect) {
        self.beside.push(beside);
    }
}

/// Premiere's Effect Controls: a title that closes what is under it, closed sliders, values that
/// all start at the same place, and one column of buttons that reset, headers' too.
#[test]
fn premieres_rows_keep_their_columns() {
    bae_ui::i18n::set_lang(bae_ui::Lang::En);
    let ctx = bae_ui::testing::ctx_with_fonts();
    ctx.enable_accesskit();
    let stage = Stage::new();
    let author = bae_model::AuthorId::new("user:test").unwrap();
    let resources = bae_app::Resources::new();
    let id = bae_ui::PanelId::new("effect_controls");
    // Two of the same kind of thing on one clip.
    let fixed = |name: &str, first: u32, attrs: &[&str]| {
        let mut def = bae_effects::get("ADBE Gaussian Blur 2")
            .unwrap()
            .def()
            .clone();
        def.category = FIXED.into();
        def.name = name.into();
        def.params
            .retain(|p| matches!(p.kind, ParamKind::Slider { .. }));
        let slider = def.params[0].clone();
        def.params = attrs
            .iter()
            .enumerate()
            .map(|(k, attr)| {
                let mut p = slider.clone();
                p.id = first + k as u32;
                p.name = format!("{name} {k}");
                p.match_name = Some((*attr).to_owned());
                p.flags = Default::default();
                p
            })
            .collect();
        controls("/sequence/tracks/v1/clip", Some(def), name)
    };
    let shown = Shown {
        owner: PrimPath::new("/sequence/tracks/v1/clip").unwrap(),
        now: Time::ZERO,
        parts: vec![Part {
            title: Some("Video".into()),
            all: vec![
                // (The first and the last are two rows of one attribute.)
                fixed(
                    "Motion",
                    1,
                    &["transform:scale", "transform:turn", "transform:scale"],
                ),
                fixed("Opacity", 11, &["opacity", "blend"]),
            ],
        }],
    };
    let mut state = ControlsState::default();
    let mut side = Premiere::default();
    let mut frame = |side: &mut Premiere, events: Vec<Event>| {
        side.beside.clear();
        let mut requests = bae_ui::PanelRequests::default();
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(600.0, 500.0))),
            events,
            ..Default::default()
        };
        let mut left = 0.0;
        let mut out = ctx.run_ui(raw, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            left = ui.max_rect().left();
            let mut cx = PanelContext::new(
                &id,
                "Effect Controls",
                &stage,
                &author,
                &resources,
                &mut requests,
            );
            assert!(show(ui, &mut cx, side, &mut state, &shown));
        });
        out.textures_delta.clear();
        // (egui writes over the picture where two things have the same id.)
        fn texts(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
            match shape {
                egui::Shape::Text(t) => {
                    out.push((t.galley.text().to_owned(), t.visual_bounding_rect()));
                }
                egui::Shape::Vec(all) => all.iter().for_each(|s| texts(s, out)),
                _ => {}
            }
        }
        let mut written = Vec::new();
        for s in &out.shapes {
            texts(&s.shape, &mut written);
        }
        let nodes = out.platform_output.accesskit_update.unwrap().nodes;
        let named: Vec<(String, Rect)> = nodes
            .iter()
            .filter_map(|(_, n)| {
                let b = n.bounds()?;
                let [min, max] =
                    [(b.x0, b.y0), (b.x1, b.y1)].map(|(x, y)| pos2(x as f32, y as f32));
                Some((n.label()?.to_owned(), Rect::from_min_max(min, max)))
            })
            .collect();
        (left, written, named)
    };
    let of = |named: &[(String, Rect)], name: &str| {
        let found: Vec<_> = named.iter().filter(|(n, _)| n == name).collect();
        assert_eq!(found.len(), 1, "{name} in {named:?}");
        found[0].1
    };
    frame(&mut side, vec![]);
    let (left, written, named) = frame(&mut side, vec![]);
    assert!(
        !written.iter().any(|(t, _)| t.contains("use of")),
        "{written:?}"
    );
    assert!(!written.iter().any(|(t, _)| t == "Reset"), "{written:?}");
    let title = of(&written, "Video");
    assert!((title.left() - left - 26.0).abs() < 2.0, "{title:?}");
    // The title, two headers and five rows: nothing is open.
    assert_eq!(side.beside.len(), 7);
    for (k, place) in side.beside.iter().enumerate() {
        assert_eq!(place.x_range(), side.beside[0].x_range());
        assert_eq!(place.width(), 200.0);
        assert!((place.top() - side.beside[0].top() - 21.0 * k as f32).abs() < 0.01);
        assert_eq!(place.height(), 21.0);
    }
    assert!((side.beside[0].top() - 21.0 - title.center().y).abs() < 15.0);
    let ends = side.beside[0].left() - GUTTER;
    for name in [
        "Motion",
        "Motion 0",
        "Motion 1",
        "Motion 2",
        "Opacity",
        "Opacity 0",
        "Opacity 1",
    ] {
        let reset = of(&named, &format!("{name} · Reset"));
        assert_eq!((reset.left(), reset.right()), (ends - 16.0, ends), "{name}");
    }
    for name in ["Motion 0", "Motion 1", "Motion 2", "Opacity 0", "Opacity 1"] {
        let value = of(&named, name);
        assert!(
            (value.left() - left - 150.0).abs() < 2.0,
            "{name} {value:?}"
        );
        assert!(value.right() <= ends - 16.0 - 40.0, "{name} {value:?}");
    }
    let mut click = |side: &mut Premiere, at: egui::Pos2| {
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(side, vec![Event::PointerMoved(at), button(true)]);
        frame(side, vec![button(false)]);
        frame(side, vec![])
    };
    for (name, does) in [
        ("Opacity", "all of Opacity"),
        ("Motion 1", "transform:turn"),
        ("Motion 2", "transform:scale"),
        ("Opacity 1", "blend"),
    ] {
        let at = of(&named, &format!("{name} · Reset")).center();
        click(&mut side, at);
        assert_eq!(std::mem::take(&mut side.did), [does]);
    }
    // The twirl before the title closes it all, and opens it again.
    let twirl = pos2(left + 20.0, title.center().y);
    let (_, written, _) = click(&mut side, twirl);
    assert!(side.beside.is_empty() && !written.iter().any(|(t, _)| t == "Motion"));
    click(&mut side, twirl);
    assert_eq!(side.beside.len(), 7);
    // A slider opens by hand.
    let row = side.beside[1];
    let (_, written, _) = click(&mut side, pos2(left + 24.0, row.center().y));
    assert!(written.len() > 1 && side.beside[2].top() > row.bottom() + 20.0);
}

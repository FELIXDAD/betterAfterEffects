//! A command that is stopped because something is missing (`why::missing`) is one that would have
//! done nothing.

use super::*;
use crate::actions;
use crate::session::Session;
use crate::why;

/// A comp with a solid (an effect, a mask, a keyed Opacity and an expression), a shape layer and
/// a text layer with an animator.
struct Scene {
    h: Harness,
    comp: PrimPath,
    solid: PrimPath,
    shape: PrimPath,
    text: PrimPath,
}

type Select = Box<dyn Fn(&mut Session)>;

fn at(out: &serde_json::Value, key: &str) -> PrimPath {
    let path = out[key].as_str().or_else(|| out[key][0].as_str());
    PrimPath::new(path.unwrap_or_else(|| panic!("no {key} in {out}"))).unwrap()
}

impl Scene {
    fn new() -> Self {
        let mut h = Harness::new();
        let mut app = AppBuilder::new();
        app.add_module(bae_effects::EffectsModule);
        let mut app = app.build();
        let defs = app.registry::<bae_model::EffectDef>();
        bae_motion::effect::register_effect_commands(&mut h.reg, defs);
        let (comp, solid, shape) = h.comp_with_layers();
        let text = json!({"comp": comp, "kind": "text", "text": "Hello"});
        let text = at(&h.run("layer.create", text), "path");
        let fill = json!({"layers": [solid], "match_name": "ADBE Fill"});
        h.run("effect.apply", fill);
        h.run(
            "mask.create",
            json!({"layer": solid, "kind": "rect", "position": [320.0, 180.0], "size": [64.0, 36.0]}),
        );
        let opacity =
            json!({"path": solid, "attr": "transform:opacity", "animated": true, "time": 0});
        h.run("attr.set_animated", opacity);
        let spin = json!({"path": solid, "attr": "transform:rotation", "source": "time"});
        h.run("attr.set_expression", spin);
        h.run(
            "text.animate",
            json!({"layers": [text], "property": "position"}),
        );
        Scene {
            h,
            comp,
            solid,
            shape,
            text,
        }
    }

    fn first(&self, layer: &PrimPath, folder: &str) -> PrimPath {
        let folder = layer.child(folder).unwrap();
        let all = self.h.stage.children(&folder);
        all.first()
            .unwrap_or_else(|| panic!("nothing in {folder}"))
            .clone()
    }

    /// What is selected, and nothing else, by name.
    fn states(&self) -> Vec<(&'static str, Select)> {
        let group = |p: PrimPath| {
            let id = crate::session::group_id(&p).unwrap_or_else(|| panic!("no row of {p}"));
            move |s: &mut Session| s.selected_groups = vec![id.clone()]
        };
        let prop = |p: &PrimPath, a: &'static str| {
            let p = p.clone();
            move |s: &mut Session| s.selected_props = vec![(p.clone(), a.to_owned())]
        };
        let layers = |l: Vec<PrimPath>| move |s: &mut Session| s.selected_layers = l.clone();
        let effect = bae_motion::effect::effects_of(&self.h.stage, &self.solid)[0].clone();
        let mask = crate::props::masks_of(&self.h.stage, &self.solid)[0].clone();
        let content = self.first(&self.shape, "contents");
        let animator =
            bae_motion::text_animators::animators_of(&self.h.stage, &self.text)[0].clone();
        let key = bae_motion::KeyRef::new(self.solid.clone(), "transform:opacity", Time::ZERO);
        let item = bae_motion::items::items(&self.h.stage);
        let (one_effect, comp) = (effect.clone(), self.comp.clone());
        vec![
            ("nothing", Box::new(|_: &mut Session| ())),
            ("only an effect", Box::new(group(effect))),
            (
                "only an effect, in Effect Controls",
                Box::new(move |s| s.select_effects(vec![one_effect.clone()])),
            ),
            ("only a mask", Box::new(group(mask.clone()))),
            ("only a mask's path", Box::new(prop(&mask, "path"))),
            ("only a shape", Box::new(group(content))),
            ("only a text animator", Box::new(group(animator))),
            (
                "only a property",
                Box::new(prop(&self.shape, "transform:opacity")),
            ),
            (
                "only a keyed property",
                Box::new(prop(&self.solid, "transform:opacity")),
            ),
            (
                "only an expression",
                Box::new(prop(&self.solid, "transform:rotation")),
            ),
            (
                "only a keyframe",
                Box::new(move |s| s.selected_keys = vec![key.clone()]),
            ),
            (
                "only project items",
                Box::new(move |s| s.selected_items = item.clone()),
            ),
            (
                "no comp, project items",
                Box::new(move |s| {
                    s.active_comp = None;
                    s.selected_items = vec![comp.clone()];
                }),
            ),
            ("no comp", Box::new(|s| s.active_comp = None)),
            ("a solid", Box::new(layers(vec![self.solid.clone()]))),
            (
                "two layers",
                Box::new(layers(vec![self.shape.clone(), self.text.clone()])),
            ),
        ]
    }
}

/// Every command, with every set of parameters it has in the menus and on keys.
fn commands() -> Vec<Invocation> {
    let mut all: Vec<Invocation> = Vec::new();
    let mut add = |i: Invocation| {
        if !all.contains(&i) {
            all.push(i);
        }
    };
    for (id, _) in actions::ACTIONS {
        add(Invocation::new(*id));
    }
    for (_, v) in actions::variants() {
        add(Invocation::with_params(v.command, v.params));
    }
    for (_, item) in crate::menus::items() {
        add(item.invocation());
    }
    let ours = |i: &Invocation| actions::ACTIONS.iter().any(|(id, _)| *id == i.id);
    all.retain(ours);
    all
}

#[test]
fn nothing_is_stopped_that_would_have_done_something() {
    let mut scene = Scene::new();
    let commands = commands();
    assert!(commands.len() > 300, "{}", commands.len());
    let (mut wrong, mut stopped) = (Vec::new(), 0);
    for locked in [false, true] {
        if locked {
            let layers = [&scene.solid, &scene.shape, &scene.text];
            let lock = json!({"layers": layers, "attr": "locked", "value": {"type": "bool", "value": true}});
            scene.h.run("layer.set_attr", lock);
        }
        let h = &scene.h;
        for (state, select) in scene.states() {
            let shared = h.session();
            {
                let mut s = shared.lock();
                s.open_comp(&scene.comp);
                s.selected_layers.clear();
                s.selected_keys.clear();
                s.selected_props.clear();
                s.selected_groups.clear();
                s.selected_effects.clear();
                s.selected_items.clear();
                select(&mut s);
            }
            let before = format!("{:?}", *shared.lock());
            for inv in &commands {
                let (id, mut requests) = (PanelId::new("timeline"), PanelRequests::default());
                let mut cx =
                    PanelContext::new(&id, "", &h.stage, &h.author, &h.resources, &mut requests);
                if why::missing(&cx, &shared, inv).is_none() {
                    continue;
                }
                stopped += 1;
                actions::act(inv, &mut cx, &shared);
                let after = format!("{:?}", *shared.lock());
                let does = !requests.is_empty() || h.dialogs().is_open() || after != before;
                if does {
                    let what = format!("{state}, locked {locked}: {} {}", inv.id, inv.params);
                    wrong.push(format!("{what} -> {requests:?}"));
                    h.dialogs().lock().open = None;
                    let mut s = shared.lock();
                    s.open_comp(&scene.comp);
                    select(&mut s);
                    if format!("{:?}", *s) != before {
                        wrong.push(format!("{state}: not as before"));
                        break;
                    }
                }
            }
        }
    }
    assert!(stopped > 1000, "{stopped}");
    for what in &wrong {
        println!("DBG stopped wrongly: {what}");
    }
    assert_eq!(wrong.len(), 0);
}

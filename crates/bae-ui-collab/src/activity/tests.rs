use bae_model::{AuthorId, Op, PrimPath, PrimType, Specifier, Stage, Value};
use bae_sync::activity::Activity;

use super::{ActivityLog, Show, sentence, target_of};

fn p(path: &str) -> PrimPath {
    path.parse().unwrap()
}

fn create(path: &str, kind: Option<&'static str>) -> Op {
    Op::CreatePrim {
        path: p(path),
        specifier: Specifier::Def,
        prim_type: kind.map(PrimType::new),
        index: None,
    }
}

fn edit(stage: &mut Stage, author: &str, ops: Vec<Op>) {
    stage
        .transact(&AuthorId::new(author).unwrap(), "edit", |tx| {
            for op in ops {
                tx.apply(op)?;
            }
            Ok::<_, bae_model::ModelError>(())
        })
        .unwrap();
}

fn stage() -> Stage {
    let mut stage = Stage::new();
    edit(
        &mut stage,
        "user:alice",
        vec![
            create("/Intro", Some("Comp")),
            create("/Intro/layers", None),
            create("/Intro/layers/Title", Some("Layer")),
            create("/Intro/layers/Background", Some("Layer")),
        ],
    );
    edit(
        &mut stage,
        "user:bob",
        vec![Op::SetValue {
            path: p("/Intro/layers/Title"),
            attr: "opacity".into(),
            value: Some(Value::Float(50.0)),
        }],
    );
    edit(
        &mut stage,
        "agent:claude",
        vec![Op::DeletePrim {
            path: p("/Intro/layers/Background"),
        }],
    );
    stage
}

/// Each entry in a sentence: a property changed on `Comp ▸ Layer`, a layer
/// deleted (by the name it had), a comp made. Clicking the property's entry
/// shows that layer and property; a deleted layer's goes nowhere.
#[test]
fn entries_say_what_was_done_where() {
    let stage = stage();
    let mut activity = Activity::new();
    activity.update(&stage);
    let entries = activity.entries();
    let said: Vec<String> = entries.iter().map(|e| sentence(&stage, e)).collect();
    assert_eq!(
        said,
        [
            "Deleted layer Background",
            "Changed Opacity on Intro ▸ Title",
            "Created composition Intro",
        ]
    );
    assert_eq!(target_of(&stage, &entries[0]), None);
    assert_eq!(
        target_of(&stage, &entries[1]),
        Some((p("/Intro/layers/Title"), Some("opacity".into())))
    );
}

/// Show: one person's entries, or the agents'.
#[test]
fn the_list_shows_one_person_or_the_agents() {
    let stage = stage();
    let mut log = ActivityLog::new();
    log.refresh(&stage);
    assert_eq!(log.shown().len(), 3);
    log.show = Show::Person(AuthorId::new("user:bob").unwrap());
    let bob: Vec<String> = log.shown().iter().map(|e| sentence(&stage, e)).collect();
    assert_eq!(bob, ["Changed Opacity on Intro ▸ Title"]);
    log.show = Show::Agents;
    let agents: Vec<String> = log.shown().iter().map(|e| sentence(&stage, e)).collect();
    assert_eq!(agents, ["Deleted layer Background"]);
}

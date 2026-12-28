//! A project with a drawing in it, for tests: what is asked for is done as the shell does it.

use bae_draw::{NewArt, NewKind, build};
use bae_model::{AuthorId, CommandRegistry, PrimPath, Stage, Transaction, Value};
use bae_ui::action::ids::{NOTICE, REVERT_PREVIEW};
use bae_ui::{PanelContext, PanelId, PanelRequests};

use crate::state::SharedDraw;

pub struct Desk {
    pub stage: Stage,
    commands: CommandRegistry,
    pub resources: bae_app::Resources,
    pub state: SharedDraw,
    pub drawing: PrimPath,
    /// What it was made with, topmost first.
    pub objects: Vec<PrimPath>,
}

pub fn me() -> AuthorId {
    AuthorId::new("user:me").unwrap()
}

/// A rectangle by its left top corner and its size.
pub fn rectangle([x, y, w, h]: [f64; 4], set: &[(&str, Value)]) -> NewArt {
    let set = set.iter().map(|(attr, v)| ((*attr).to_owned(), v.clone()));
    NewArt {
        kind: NewKind::Shape {
            shape: "rectangle".into(),
            at: [x + w / 2.0, y + h / 2.0],
            size: [w, h],
        },
        name: None,
        set: set.collect(),
        mask: None,
        effects: Vec::new(),
    }
}

impl Desk {
    pub fn new(art: Vec<NewArt>) -> Self {
        let mut stage = Stage::new();
        let make = |tx: &mut Transaction<'_>| {
            let made = build::drawing(tx, build::NewDrawing::default())?;
            let objects = build::artwork(tx, &made.layer, art)?;
            Ok::<_, bae_model::CommandError>((made.path, objects))
        };
        let ((drawing, objects), _) = stage.transact(&me(), "New", make).unwrap();
        let mut commands = CommandRegistry::with_builtins();
        bae_draw::register_commands(&mut commands).unwrap();
        commands.register(bae_interop_ai::place::PlaceArt).unwrap();
        commands.register(bae_interop_ai::trace::TraceArt).unwrap();
        commands.register(bae_interop_ai::place::RelinkArt).unwrap();
        let state = SharedDraw::default();
        let mut resources = bae_app::Resources::new();
        resources.insert(state.clone());
        Desk {
            stage,
            commands,
            resources,
            state,
            drawing,
            objects,
        }
    }

    /// Does `work` in a panel that has the keyboard, and then what it asked for.
    pub fn go<T>(&mut self, work: impl FnOnce(&mut PanelContext<'_>) -> T) -> T {
        let mut requests = PanelRequests::default();
        let id = PanelId::new("test");
        let author = me();
        let resources = &self.resources;
        let mut cx = PanelContext::new(&id, "Test", &self.stage, &author, resources, &mut requests);
        cx.focused = true;
        let out = work(&mut cx);
        for mut does in requests.invocations {
            if does.id == NOTICE {
                // (The shell says it.)
            } else if does.id == REVERT_PREVIEW {
                self.stage.end_preview();
            } else if bae_model::take_preview(&mut does.params) {
                let command = self.commands.get(&does.id).unwrap().clone();
                let run = |tx: &mut Transaction<'_>| command.run_json(tx, does.params);
                self.stage.preview(&author, &|_| true, run).unwrap();
            } else {
                let stage = &mut self.stage;
                let run = self.commands.execute(stage, &author, &does.id, does.params);
                run.unwrap_or_else(|e| panic!("{}: {e}", does.id));
            }
        }
        out
    }

    pub fn undo(&mut self) {
        self.stage.undo(&me()).unwrap();
    }
}

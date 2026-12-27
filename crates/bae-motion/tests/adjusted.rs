//! A command that is given a number that cannot be writes the nearest one that can,
//! and says so: the same words whichever command it is.

use bae_model::{AuthorId, CommandRegistry, Stage};
use serde_json::{Value as Json, json};

struct Project {
    stage: Stage,
    reg: CommandRegistry,
}

impl Project {
    /// The output, and what the step says without where.
    fn run(&mut self, id: &str, params: Json) -> (Json, Vec<String>) {
        let who = AuthorId::new("agent:a").unwrap();
        let out = self.reg.execute(&mut self.stage, &who, id, params);
        let out = out.unwrap_or_else(|e| panic!("{id}: {e}"));
        let said = out.event.notes.iter().filter_map(|n| n.adjusted());
        let said = said.map(|s| s.rsplit_once(" (").unwrap().0.to_owned());
        (out.output, said.collect())
    }
}

#[test]
fn what_was_given_and_what_was_used_is_said() {
    let mut reg = CommandRegistry::with_builtins();
    bae_motion::register_commands(&mut reg);
    let stage = Stage::new();
    let mut p = Project { stage, reg };
    let (comp, said) = p.run(
        "comp.create",
        json!({"width": 640, "height": 360, "fps": 30, "duration": 705_600_000_i64 * 4}),
    );
    assert!(said.is_empty(), "{said:?}");
    let comp = comp["path"].clone();
    let above = |what: &str, given: &str, limit: &str| {
        format!("{what} {given} is above the limit of {limit}: {limit} was used")
    };

    let text = json!({"comp": comp, "text": "a", "font_size": 1556, "position": [9, 9]});
    let (text, said) = p.run("text.create", text);
    assert_eq!(said, [above("font_size", "1556", "1296")]);
    let text = text["path"].clone();
    let style = json!({"font_size": 2000, "tsume": 300});
    let (_, said) = p.run("text.set_style", json!({"layers": [text], "style": style}));
    assert_eq!(
        said,
        [
            above("font_size", "2000", "1296"),
            above("tsume", "300", "100")
        ]
    );

    let settings = json!({"comp": comp, "shutter_angle": 900, "samples_per_frame": 99});
    let (_, said) = p.run("comp.set_settings", settings);
    let samples = above("motion_blur_samples", "99", "64");
    assert_eq!(said, [above("shutter_angle", "900", "720"), samples]);

    let area = json!({"comp": comp, "end": 705_600_000_i64 * 9});
    let (_, said) = p.run("comp.set_work_area", area);
    assert_eq!(said, [above("end (seconds)", "9", "4")]);

    let (_, said) = p.run(
        "layer.time_stretch",
        json!({"layers": [text], "stretch": 99999}),
    );
    assert_eq!(said, [above("stretch", "99999", "9900")]);

    let star = json!({"comp": comp, "kind": "star", "points": 1, "outer_radius": 50});
    let (_, said) = p.run("shape.add", star);
    assert_eq!(said, ["points 1 is below the limit of 3: 3 was used"]);

    let (_, said) = p.run(
        "layer.create",
        json!({"comp": comp, "kind": "null", "index": 99}),
    );
    assert_eq!(said, [above("index", "99", "2")]);
}

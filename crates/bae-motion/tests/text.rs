//! `text.create` (point and paragraph text in one step) and `text.set_text`
//! (characters replaced, style kept, keyframed when animated).

use bae_model::{AuthorId, CommandRegistry, PrimPath, Stage, TextDocument, Time, Value};
use bae_motion::query;
use serde_json::{Value as Json, json};

struct Fx {
    stage: Stage,
    reg: CommandRegistry,
    author: AuthorId,
}

fn p(v: &Json) -> PrimPath {
    PrimPath::new(v.as_str().unwrap()).unwrap()
}

impl Fx {
    fn new() -> Self {
        let mut reg = CommandRegistry::with_builtins();
        bae_motion::register_commands(&mut reg);
        Fx {
            stage: Stage::new(),
            reg,
            author: AuthorId::new("user:test").unwrap(),
        }
    }

    fn run(&mut self, id: &str, params: Json) -> Json {
        self.reg
            .execute(&mut self.stage, &self.author, id, params)
            .unwrap_or_else(|e| panic!("{id}: {e}"))
            .output
    }

    fn try_run(&mut self, id: &str, params: Json) -> Result<Json, String> {
        self.reg
            .execute(&mut self.stage, &self.author, id, params)
            .map(|o| o.output)
            .map_err(|e| e.to_string())
    }

    fn comp(&mut self) -> PrimPath {
        p(&self.run("comp.create", json!({"width": 640, "height": 360}))["path"])
    }

    fn doc(&self, layer: &PrimPath) -> TextDocument {
        match query::static_value(&self.stage.prim(layer).unwrap(), "text:source") {
            Some(Value::TextDocument(d)) => *d,
            other => panic!("{other:?}"),
        }
    }

    fn v3(&self, layer: &PrimPath, attr: &str) -> Option<Value> {
        query::static_value(&self.stage.prim(layer).unwrap(), attr)
    }
}

#[test]
fn point_and_paragraph_text_in_one_step() {
    let mut fx = Fx::new();
    let comp = fx.comp();
    let out = fx.run(
        "text.create",
        json!({"comp": comp, "text": "Hello\nWorld", "position": [100.0, 200.0]}),
    );
    let layer = p(&out["path"]);
    // Named after its first line.
    assert_eq!(query::display_name_of(&fx.stage, &layer), "Hello");
    let d = fx.doc(&layer);
    assert_eq!(d.text, "Hello\nWorld");
    assert_eq!(d.style.font_size, bae_motion::text::DEFAULT_SIZE);
    assert_eq!(d.box_size, None);
    assert_eq!(
        fx.v3(&layer, "transform:position"),
        Some(Value::Vec3([100.0, 200.0, 0.0]))
    );
    assert_eq!(
        fx.v3(&layer, "transform:anchor_point"),
        Some(Value::Vec3([0.0, 0.0, 0.0]))
    );
    fx.stage.undo(&fx.author).unwrap();
    assert!(
        query::comp_layers(&fx.stage, &comp).is_empty(),
        "one undo step"
    );
    let out = fx.run(
        "text.create",
        json!({"comp": comp, "text": "Box", "position": [50.0, 60.0], "box_size": [200.0, -80.0],
               "font_size": 24.0, "name": "Title", "fill_color": [1.0, 0.0, 0.0, 1.0]}),
    );
    let layer = p(&out["path"]);
    assert_eq!(query::display_name_of(&fx.stage, &layer), "Title");
    let d = fx.doc(&layer);
    assert_eq!(d.box_size, Some([200.0, 80.0]));
    // AE 26: the layer sits at the box's center, the box offset by half.
    assert_eq!(d.box_position, Some([-100.0, -40.0]));
    assert_eq!(
        fx.v3(&layer, "transform:position"),
        Some(Value::Vec3([150.0, 100.0, 0.0]))
    );
    assert_eq!(d.style.font_size, 24.0);
    assert_eq!(d.style.fill_color, [1.0, 0.0, 0.0, 1.0]);
    // Empty text makes an empty text layer (AE keeps those).
    let out = fx.run(
        "text.create",
        json!({"comp": comp, "text": "", "position": [0.0, 0.0]}),
    );
    let empty = p(&out["path"]);
    assert_eq!(
        query::display_name_of(&fx.stage, &empty),
        "<empty text layer>"
    );
    assert_eq!(fx.doc(&empty).text, "");
}

/// `style` takes any of the style's fields: the font and size need not be
/// repeated there (the promo team's MCP calls sent `font` and `font_size`
/// beside `style: {"tracking": 40}` and were refused). Left out, they are
/// the defaults; given beside `style`, they win.
#[test]
fn a_style_needs_no_font_or_size() {
    let mut fx = Fx::new();
    let comp = fx.comp();
    let layer = p(&fx.run(
        "text.create",
        json!({"comp": comp, "text": "Wide", "position": [0.0, 100.0],
               "font": "Helvetica", "font_size": 48.0, "style": {"tracking": 40.0}}),
    )["path"]);
    let d = fx.doc(&layer);
    assert_eq!(
        (d.style.font.as_str(), d.style.font_size, d.style.tracking),
        ("Helvetica", 48.0, 40.0)
    );
    let layer = p(&fx.run(
        "text.create",
        json!({"comp": comp, "text": "Plain", "position": [0.0, 200.0],
               "style": {"tracking": 25.0, "fill_color": [1.0, 0.0, 0.0, 1.0]}}),
    )["path"]);
    let d = fx.doc(&layer);
    assert_eq!(d.style.font, bae_motion::text::DEFAULT_FONT);
    // A family's name is stored as its PostScript name, where it is installed.
    fx.run(
        "text.set_style",
        json!({"layers": [layer], "style": {"font": "Arial"}}),
    );
    assert!(["ArialMT", "Arial"].contains(&fx.doc(&layer).style.font.as_str()));
    if bae_text::FontSystem::new()
        .postscript_name("Arial")
        .is_some()
    {
        assert_eq!(fx.doc(&layer).style.font, "ArialMT");
    }
    let d = fx.doc(&layer);
    assert_eq!(d.style.font_size, bae_motion::text::DEFAULT_SIZE);
    assert_eq!(
        (d.style.tracking, d.style.fill_color),
        (25.0, [1.0, 0.0, 0.0, 1.0])
    );
    // A style that sets them is used when nothing beside it does.
    let layer = p(&fx.run(
        "text.create",
        json!({"comp": comp, "text": "Set", "position": [0.0, 300.0],
               "style": {"font": "Courier", "font_size": 20.0}}),
    )["path"]);
    let d = fx.doc(&layer);
    assert_eq!(
        (d.style.font.as_str(), d.style.font_size),
        ("Courier", 20.0)
    );
    // A field of the wrong type is still refused.
    let err = fx
        .try_run(
            "text.create",
            json!({"comp": comp, "text": "Bad", "position": [0.0, 0.0],
                   "style": {"tracking": "wide"}}),
        )
        .unwrap_err();
    assert!(err.contains("style"), "{err}");
    // The tool's schema says so: nothing in `style` is required.
    let info = fx.reg.infos().find(|i| i.id == "text.create").unwrap();
    let schema = info.params_schema.to_string();
    assert!(schema.contains("tracking"), "{schema}");
    let style = &info.params_schema["properties"]["style"];
    let resolved = style
        .get("$ref")
        .or_else(|| {
            style["anyOf"]
                .as_array()
                .and_then(|a| a.iter().find_map(|s| s.get("$ref")))
        })
        .and_then(|r| r.as_str())
        .and_then(|r| r.rsplit('/').next())
        .map(|name| &info.params_schema["$defs"][name])
        .unwrap_or(style);
    assert!(resolved.get("required").is_none(), "{resolved}");
}

#[test]
fn set_text_keeps_the_style_and_keys_animated_text() {
    let mut fx = Fx::new();
    let comp = fx.comp();
    let layer = p(&fx.run(
        "text.create",
        json!({"comp": comp, "text": "One", "position": [0.0, 100.0], "font_size": 30.0}),
    )["path"]);
    let out = fx.run("text.set_text", json!({"layer": layer, "text": "Two"}));
    assert_eq!(out["changed"], true);
    let d = fx.doc(&layer);
    assert_eq!((d.text.as_str(), d.style.font_size), ("Two", 30.0));
    // Unchanged text is a no-op.
    assert_eq!(
        fx.run("text.set_text", json!({"layer": layer, "text": "Two"}))["changed"],
        false
    );
    fx.stage.undo(&fx.author).unwrap();
    assert_eq!(fx.doc(&layer).text, "One");
    // Animated Source Text: a keyframe at the time, the earlier one kept.
    fx.run(
        "attr.set_animated",
        json!({"path": layer, "attr": "text:source", "animated": true, "time": 0}),
    );
    let t = Time::from_seconds(1.0);
    fx.run(
        "text.set_text",
        json!({"layer": layer, "text": "Later", "time": t}),
    );
    let spec = query::attr_spec(&fx.stage, &layer, "text:source").unwrap();
    let texts: Vec<String> = spec
        .keyframes
        .values()
        .map(|k| match &k.value {
            Value::TextDocument(d) => d.text.clone(),
            _ => String::new(),
        })
        .collect();
    assert_eq!(texts, ["One", "Later"]);
    // Only text layers.
    let solid = p(&fx.run("layer.create", json!({"comp": comp, "kind": "solid"}))["path"]);
    assert!(
        fx.try_run("text.set_text", json!({"layer": solid, "text": "x"}))
            .is_err()
    );
}

#[test]
fn text_follows_a_mask_path() {
    let mut fx = Fx::new();
    let comp = fx.comp();
    let layer = p(&fx.run(
        "text.create",
        json!({"comp": comp, "text": "Hi", "position": [10.0, 10.0]}),
    )["path"]);
    let mask = fx.run(
        "mask.create",
        json!({"layer": layer, "kind": "ellipse", "position": [0.0, 0.0], "size": [100.0, 100.0]}),
    )["mask"]
        .clone();
    fx.run("text.set_path", json!({"layer": layer, "mask": mask}));
    assert_eq!(fx.v3(&layer, "text:path"), Some(Value::PrimRef(p(&mask))));
    // Another mask keeps the other Path Options; off its path the text has none
    // (AE 26.2.1).
    let margin = json!({"path": layer, "attr": "text:first_margin", "value": Value::Float(9.0)});
    fx.run("attr.set", margin);
    fx.run("text.set_path", json!({"layer": layer, "mask": mask}));
    assert_eq!(fx.v3(&layer, "text:first_margin"), Some(Value::Float(9.0)));
    fx.run("text.set_path", json!({"layer": layer, "mask": null}));
    assert_eq!(fx.v3(&layer, "text:path"), None);
    let left = query::attr_spec(&fx.stage, &layer, "text:first_margin");
    assert!(left.is_none());
    // Only the layer's own masks.
    let other = p(&fx.run(
        "text.create",
        json!({"comp": comp, "text": "x", "position": [0.0, 0.0]}),
    )["path"]);
    assert!(
        fx.try_run("text.set_path", json!({"layer": other, "mask": mask}))
            .is_err()
    );
}

#[test]
fn convert_orientation_preserves_source_text_keys_and_undo() {
    let mut fx = Fx::new();
    let comp = fx.comp();
    let layer = p(&fx.run(
        "text.create",
        json!({"comp":comp,"text":"中12","position":[0,0]}),
    )["path"]);
    fx.run(
        "attr.set_animated",
        json!({"path":layer,"attr":"text:source","animated":true,"time":0}),
    );
    fx.run(
        "text.set_text",
        json!({"layer":layer,"text":"日12","time":100}),
    );
    fx.run("text.set_style",json!({"layers":[layer],"time":100,"range":{"start":1,"end":3},"style":{"baseline_direction":"tate_chu_yoko"}}));
    let before = query::attr_spec(&fx.stage, &layer, "text:source")
        .unwrap()
        .clone();
    fx.run(
        "text.convert_orientation",
        json!({"layers":[layer],"orientation":"vertical"}),
    );
    let after = query::attr_spec(&fx.stage, &layer, "text:source").unwrap();
    assert_eq!(before.keyframes.len(), 2);
    for (time, key) in &before.keyframes {
        let Value::TextDocument(mut expected) = key.value.clone() else {
            panic!("text key")
        };
        expected.line_orientation = bae_model::LineOrientation::Vertical;
        assert_eq!(after.keyframes[time].value, Value::TextDocument(expected));
    }
    fx.stage.undo(&fx.author).unwrap();
    assert_eq!(
        query::attr_spec(&fx.stage, &layer, "text:source"),
        Some(&before)
    );
}

/// New text takes the Character and Paragraph panels' settings; Reset
/// Character keeps the paragraph settings (AE).
#[test]
fn new_text_takes_the_panel_settings_and_reset_character_keeps_paragraphs() {
    let mut fx = Fx::new();
    let comp = fx.comp();
    let mut defaults = TextDocument::new("", "Arial", 48.0);
    defaults.style.hindi_digits = true;
    defaults.style.baseline_direction = bae_model::BaselineDirection::TateChuYoko;
    defaults.paragraph.every_line = true;
    defaults.paragraph.justification = "right".into();
    let layer = p(&fx.run(
        "text.create",
        json!({"comp":comp,"text":"12","position":[0.,0.],
            "style":defaults.style,"paragraph":defaults.paragraph}),
    )["path"]);
    let doc = fx.doc(&layer);
    assert!(doc.style.hindi_digits && doc.paragraph.every_line);
    assert_eq!(
        doc.style.baseline_direction,
        bae_model::BaselineDirection::TateChuYoko
    );
    assert_eq!((doc.text.as_str(), doc.style.font_size), ("12", 48.));
    fx.run(
        "text.set_style",
        json!({"layers":[layer],"style":{"reset_character":true}}),
    );
    let doc = fx.doc(&layer);
    assert!(!doc.style.hindi_digits);
    assert!(doc.paragraph.every_line);
    assert_eq!(doc.paragraph.justification, "right");
    assert_eq!(doc.text, "12");
}

/// AE's Convert to Point Text / Convert to Paragraph Text: one step each;
/// to point text the box goes, the replacements apply and the Anchor Point
/// moves; to paragraph text the box comes back, nothing else changes.
#[test]
fn converting_between_point_and_paragraph_text() {
    let mut fx = Fx::new();
    let comp = fx.comp();
    let out = fx.run(
        "text.create",
        json!({"comp": comp, "text": "aa bb cc", "position": [100.0, 100.0], "box_size": [200.0, 100.0]}),
    );
    let layer = p(&out["path"]);
    fx.run(
        "text.convert_kind",
        json!({"layer": layer, "anchor_point": [100.0, 40.0, 0.0],
               "edits": [{"range": {"start": 5, "end": 8}, "text": "\r"}, {"range": {"start": 2, "end": 3}, "text": "\r"}]}),
    );
    let d = fx.doc(&layer);
    assert_eq!(d.text, "aa\rbb\r");
    assert_eq!((d.box_position, d.box_size), (None, None));
    assert_eq!(
        fx.v3(&layer, "transform:anchor_point"),
        Some(Value::Vec3([100.0, 40.0, 0.0]))
    );
    fx.run(
        "text.convert_kind",
        json!({"layer": layer, "text_box": [[0.0, -50.0], [120.0, 140.0]]}),
    );
    let d = fx.doc(&layer);
    assert_eq!(d.text, "aa\rbb\r");
    assert_eq!(
        (d.box_position, d.box_size),
        (Some([0.0, -50.0]), Some([120.0, 140.0]))
    );
    fx.stage.undo(&fx.author).unwrap();
    fx.stage.undo(&fx.author).unwrap();
    assert_eq!(fx.doc(&layer).text, "aa bb cc");
    assert_eq!(fx.doc(&layer).box_size, Some([200.0, 100.0]));
}

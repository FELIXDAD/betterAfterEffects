use std::sync::{Arc, Mutex};

use bae_app::Resources;
use bae_model::{AuthorId, PREVIEW, Stage};
use bae_ui::dialog::DialogHost as _;
use bae_ui::i18n::{Lang, set_lang};
use bae_ui::{Invocation, PanelId, PanelRequests};
use egui::{Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect};

use super::*;

/// One of each.
const EVERYTHING: &str = r##"
# A panel, and what it can have.
panel test.all "All" "全部"
  menu
    item reset "Reset" "复位"
    item thumbs "Thumbnails" "缩览图"
    line
    menu more "More" "更多"
      item nobody "Nobody" "没人"
  number size "Size:" "大小：" 0..1296 in=length by=0.5 decimals=3 is=12
    - 6 "6 pt"
    - 12
    line
    - 72
  number much "Opacity:" "不透明度：" 0..100 in=percent slider is=100
  row "Position:" "位置："
    number x "X" in=length decimals=3
    number y "Y" in=length decimals=3
    toggle linked "Linked" "链接" icon=Pickwhip
  choice joins "Joins:" "连接：" is=round
    - miter "Miter" "斜接"
    - round "Round" "圆角"
    line
    - bevel "Bevel" "斜角"
  number limit "Limit:" "限制：" 1..500 is=10 when=joins:miter
  check seldom "Seldom" "很少" shown=joins:miter|bevel
  check often "Often" "常常" shown=!joins:miter|bevel
  icons align "Align:" "对齐："
    - left "Left" "左" icon=Rectangle
    - right "Right" "右"
  radio order "Order:" "次序："
    - over "Over" "上面"
    - under "Under" "下面"
  check dashed "Dashed Line" "虚线" is=on
  line
  group "Colors" "颜色"
    color fill "Fill:" "填色："
    text name "Name:" "名称：" is=Untitled
  fold "Even More" "还有"
    note "It is explained here." "这里有说明。"
    button apply "Apply" "应用"
  tabs pages
    tab "One" "一"
      own list "List" "列表" high=80
    tab "Two" "二"
      space
      column wide=100
        check a "A"
      column
        check b "B"

panel test.columns "Columns" "分栏"
  row
    column wide=120
      check a "First" "一"
      check b "Below" "下"
    column
      check c "Second" "二"
  row
    group "Left" "左"
      check d "In Left" "左内"
    group "Right" "右"
      check e "In Right" "右内"

dialog test.offset "Offset Path" "偏移路径" runs=art.offset_path preview wide=300
  number offset "Offset:" "位移：" -1000..1000 in=length decimals=4 is=10
  choice joins "Joins:" "连接："
    - miter "Miter" "斜接"
    - round "Round" "圆角"
  number miter_limit "Miter limit:" "斜接限制：" 1..500 is=4 when=joins:miter
  button copy "Copy" "复制" ends

bar test.bar "Options" "选项"
  number size "Size:" "大小：" 1..100
  choice joins "Joins:" "连接："
    - miter "Miter" "斜接"
"##;

fn tables() -> &'static Tables {
    let read = Tables::read(&[("all.txt", EVERYTHING)]);
    Box::leak(Box::new(read.unwrap()))
}

fn wrong(text: &'static str) -> String {
    Tables::read(&[("a.txt", text)]).unwrap_err()
}

#[test]
fn a_table_is_read_as_it_is_written() {
    let tables = tables();
    let ids: Vec<_> = tables.all().iter().map(|w| (w.id, w.place)).collect();
    assert_eq!(
        ids,
        [
            ("test.all", Place::Panel),
            ("test.columns", Place::Panel),
            ("test.offset", Place::Dialog),
            ("test.bar", Place::Bar)
        ]
    );
    let all = tables.get("test.all").unwrap();
    let size = all.part("size").unwrap();
    let Kind::Number(n) = size.kind else { panic!() };
    assert_eq!((n.from, n.to, n.decimals, n.by), (0.0, 1296.0, 3, 0.5));
    assert_eq!(size.is, Some(Value::Number(12.0)));
    assert_eq!(size.parts.len(), 4);
    let is = |id| all.part(id).unwrap().is.clone().unwrap();
    assert_eq!(is("joins"), Value::Text("round".into()));
    assert_eq!(is("order"), Value::Text("over".into()));
    assert_eq!(is("dashed"), Value::On(true));
    assert_eq!(is("much"), Value::Number(100.0));
    assert_eq!(is("limit"), Value::Number(10.0));
    let limit = all.part("limit").unwrap().when.unwrap();
    assert_eq!((limit.id, limit.is, limit.not), ("joins", "miter", false));
    assert_eq!(all.part("x").unwrap().name.zh, "X");
    let offset = tables.get("test.offset").unwrap();
    assert_eq!(
        (offset.runs, offset.preview),
        (Some("art.offset_path"), true)
    );
}

#[test]
fn what_is_wrong_in_a_table_is_said_with_its_line() {
    for (text, says) in [
        ("panel a \"A\"\n  nummer x", "a.txt:2: there is no `nummer`"),
        ("panel a", "a.txt:1: a window has an id and a title"),
        (
            "panel a \"A\"\n\n  number \"X\"",
            "a.txt:3: `number` needs an id",
        ),
        (
            "panel a \"A\"\n  check x tall",
            "a.txt:2: `check` has no `tall`",
        ),
        (
            "panel a \"A\"\n  number x 1..9 is=12",
            "a.txt:2: 12 is out of its range",
        ),
        (
            "panel a \"A\"\n  choice x is=c\n    - b",
            "a.txt:2: `c` is none of its choices",
        ),
        (
            "panel a \"A\"\n  check x when=y",
            "a.txt:1: `x` waits for `y`, which is not there",
        ),
        (
            "panel a \"A\"\n  choice y\n    - a\n  check x when=y:b",
            "a.txt:1: `y` is never `b`",
        ),
        (
            "panel a \"A\"\n  toggle x icon=Nose",
            "a.txt:2: there is no icon `Nose`",
        ),
        (
            "drawing a \"\" \"M0 0L9 0L3 3L0 9Z\"",
            "a.txt:1: an outline that is filled may have no dent",
        ),
        (
            "drawing a \"M0 0Q9 0 3 3\"",
            "a.txt:1: `Q9 0 3 3` is no part of an outline",
        ),
        (
            "panel a \"A\"\n  check x \"never ends",
            "a.txt:2: a quote does not end",
        ),
        (
            "panel a \"A\"\npanel a \"A\"",
            "a.txt: there are two windows `a`",
        ),
        (
            "panel a \"A\"\n  check x\n  text x",
            "a.txt:1: there are two `x`",
        ),
    ] {
        assert_eq!(wrong(text), says);
    }
}

#[test]
fn a_length_can_be_typed_in_any_unit() {
    let typed = |text| draw::typed_for_tests(text, 1.0).map(|v| (v * 1000.0).round() / 1000.0);
    assert_eq!(typed("10 mm"), Some(28.346));
    assert_eq!(typed("1in"), Some(72.0));
    assert_eq!(typed("2*3 pt"), Some(6.0));
    assert_eq!(typed("12"), Some(12.0));
    assert_eq!(typed("mm"), None);
    // Shown in millimeters: a number alone is one of these.
    let millimeters = 25.4 / 72.0;
    let typed = |text| draw::typed_for_tests(text, millimeters).unwrap();
    assert_eq!(typed("5"), 5.0);
    assert!((typed("72 pt") - 25.4).abs() < 1e-9);
}

/// A window, with a pointer and a keyboard.
struct Seen {
    ctx: egui::Context,
    stage: Stage,
    author: AuthorId,
    resources: Resources,
    time: f64,
    named: Vec<(String, Rect, bool)>,
}

type Drawn<'d> = &'d mut dyn FnMut(&mut Ui, &mut PanelContext<'_>);

impl Seen {
    fn new() -> Self {
        set_lang(Lang::En);
        let ctx = bae_ui::testing::ctx_with_fonts();
        ctx.enable_accesskit();
        Seen {
            ctx,
            stage: Stage::new(),
            author: AuthorId::new("user:test").unwrap(),
            resources: Resources::new(),
            time: 0.0,
            named: Vec::new(),
        }
    }

    fn frame(&mut self, events: Vec<Event>, draw: Drawn<'_>) -> Vec<Invocation> {
        let mut requests = PanelRequests::default();
        let id = PanelId::new("test");
        self.time += 0.05;
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(700.0, 900.0))),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let mut out = self.ctx.run_ui(raw, |ui| {
            let (stage, author) = (&self.stage, &self.author);
            let mut cx =
                PanelContext::new(&id, "Test", stage, author, &self.resources, &mut requests);
            draw(ui, &mut cx);
        });
        out.textures_delta.clear();
        let nodes = out.platform_output.accesskit_update.unwrap().nodes;
        let named = nodes.iter().filter_map(|(_, n)| {
            let b = n.bounds()?;
            let [min, max] =
                [(b.x0, b.y0), (b.x1, b.y1)].map(|(x, y)| Pos2::new(x as f32, y as f32));
            Some((
                n.label()?.to_owned(),
                Rect::from_min_max(min, max),
                !n.is_disabled(),
            ))
        });
        self.named = named.collect();
        requests.invocations
    }

    /// The last of this name: a control is after its name.
    fn of(&self, name: &str) -> (Rect, bool) {
        let found = self.named.iter().rev().find(|(n, ..)| n == name);
        let (_, rect, on) = found.unwrap_or_else(|| panic!("no {name} in {:?}", self.named));
        (*rect, *on)
    }

    fn click(&mut self, name: &str, draw: Drawn<'_>) -> Vec<Invocation> {
        let at = self.of(name).0.center();
        let mut all = self.frame(vec![Event::PointerMoved(at), button(at, true)], draw);
        all.extend(self.frame(vec![button(at, false)], draw));
        all.extend(self.frame(vec![], draw));
        all
    }

    fn typed(&mut self, text: &str, draw: Drawn<'_>) -> Vec<Invocation> {
        self.typed_and(text, Key::Enter, draw)
    }

    fn typed_and(&mut self, text: &str, then: Key, draw: Drawn<'_>) -> Vec<Invocation> {
        let mut all = self.frame(vec![Event::Text(text.into())], draw);
        all.extend(self.frame(vec![key(then)], draw));
        all.extend(self.frame(vec![], draw));
        all
    }
}

fn button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

fn key(key: Key) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }
}

/// What a panel's side was asked, with some controls that work.
#[test]
fn a_row_can_have_columns_and_groups() {
    let window = tables().get("test.columns").unwrap();
    let mut seen = Seen::new();
    let mut side = Works::default();
    let mut draw = |ui: &mut Ui, cx: &mut PanelContext<'_>| show(ui, cx, window, &mut side);
    for _ in 0..3 {
        seen.frame(vec![], &mut draw);
    }
    let at = |name: &str| seen.of(name).0;
    assert!(at("Below").top() >= at("First").bottom());
    for (left, right) in [("First", "Second"), ("In Left", "In Right")] {
        assert!(at(right).left() > at(left).right(), "{left}");
        assert!((at(right).top() - at(left).top()).abs() < 1.0, "{left}");
    }
    assert!(at("In Left").top() > at("Below").bottom());
}

#[derive(Default)]
struct Works {
    did: Vec<(&'static str, Value, Step)>,
    pressed: Vec<&'static str>,
}

impl Side for Works {
    fn is(&self, _: &PanelContext<'_>, control: &Part) -> Is {
        match control.id {
            "size" => Is::Now(Value::Number(12.0)),
            "dashed" => Is::Now(Value::On(true)),
            "joins" => Is::Now(Value::Text("round".into())),
            "limit" => Is::Now(Value::Number(4.0)),
            "order" => Is::Mixed,
            "x" => Is::Idle(None),
            "apply" => Is::Now(Value::On(false)),
            _ => Is::NotDone,
        }
    }

    fn set(&mut self, _: &mut PanelContext<'_>, control: &Part, value: Value, step: Step) {
        self.did.push((control.id, value, step));
    }

    fn press(&mut self, _: &mut PanelContext<'_>, control: &Part) {
        self.pressed.push(control.id);
    }
}

#[test]
fn a_panel_shows_all_and_changes_what_works() {
    let window = tables().get("test.all").unwrap();
    let mut seen = Seen::new();
    let mut side = Works::default();
    let mut draw = |ui: &mut Ui, cx: &mut PanelContext<'_>| show(ui, cx, window, &mut side);
    for _ in 0..3 {
        seen.frame(vec![], &mut draw);
    }
    // All of it is there; what nobody made and what has nothing to change is grey.
    for (name, works) in [
        ("Size:", true),
        ("Opacity:", false),
        ("X", false),
        ("Linked", false),
        ("Joins:", true),
        // (It waits for the miter.)
        ("Limit:", false),
        ("Dashed Line", true),
        ("Fill:", false),
        ("Name:", false),
        ("Apply", true),
        ("Over", true),
    ] {
        assert_eq!(seen.of(name).1, works, "{name}");
    }
    let is_there = |seen: &Seen, name| seen.named.iter().any(|(n, ..)| n == name);
    assert!(is_there(&seen, "Often") && !is_there(&seen, "Seldom"));
    seen.click("Dashed Line", &mut draw);
    seen.click("Apply", &mut draw);
    seen.click("Under", &mut draw);
    seen.click("Linked", &mut draw);
    seen.click("Size:", &mut draw);
    seen.typed("1 in", &mut draw);
    // Dragged: seen on the way, and stays at the end.
    let at = seen.of("Size:").0.center();
    let to = |x: f32| Pos2::new(at.x + x, at.y);
    seen.frame(vec![Event::PointerMoved(at), button(at, true)], &mut draw);
    for x in [10.0, 20.0, 40.0] {
        seen.frame(vec![Event::PointerMoved(to(x))], &mut draw);
    }
    seen.frame(vec![button(to(40.0), false)], &mut draw);
    seen.frame(vec![], &mut draw);
    assert_eq!(side.pressed, ["apply"]);
    let did = std::mem::take(&mut side.did);
    assert_eq!(
        did[..3],
        [
            ("dashed", Value::On(false), Step::Done),
            ("order", Value::Text("under".into()), Step::Done),
            ("size", Value::Number(72.0), Step::Done),
        ]
    );
    let drags = &did[3..];
    let (last, going) = drags.split_last().unwrap();
    assert!(
        !going.is_empty() && going.iter().all(|d| d.2 == Step::Going),
        "{drags:?}"
    );
    assert_eq!(last.2, Step::Done);
    assert!(last.1.number().unwrap() > 12.0, "{drags:?}");
}

#[derive(Default)]
struct Knows(Arc<Mutex<bool>>);

impl DialogSide for Knows {
    fn knows(&self, command: &str) -> bool {
        command == "art.offset_path" && *self.0.lock().unwrap()
    }

    fn runs(
        &self,
        _: &PanelContext<'_>,
        _: &Window,
        command: &str,
        mut values: serde_json::Map<String, serde_json::Value>,
    ) -> Option<Invocation> {
        values.insert("objects".into(), json!(["/d/a"]));
        Some(Invocation::with_params(command, values.into()))
    }
}

#[test]
fn a_dialog_runs_one_command_with_its_values() {
    let knows = Arc::new(Mutex::new(false));
    let dialogs = TableDialogs::new(tables(), Knows(knows.clone()));
    assert!(!dialogs.open("test.nothing"));
    let mut seen = Seen::new();
    let mut draw = |ui: &mut Ui, cx: &mut PanelContext<'_>| dialogs.ui(&ui.ctx().clone(), cx);
    let start = |seen: &mut Seen, draw: Drawn<'_>| {
        assert!(dialogs.open("test.offset"));
        for _ in 0..3 {
            seen.frame(vec![], draw);
        }
    };
    // Nobody has made the command yet: it is all there, and grey.
    start(&mut seen, &mut draw);
    for name in ["Offset:", "Joins:", "Miter limit:", "Preview", "OK"] {
        assert!(!seen.of(name).1, "{name}");
    }
    assert!(seen.click("OK", &mut draw).is_empty());
    seen.click("Cancel", &mut draw);
    assert!(!dialogs.is_open(&seen.resources));

    *knows.lock().unwrap() = true;
    start(&mut seen, &mut draw);
    seen.click("Offset:", &mut draw);
    // (Enter in a field is OK, with what was typed.)
    let done = seen.typed("2.5", &mut draw);
    let params = json!({
        "objects": ["/d/a"], "offset": 2.5, "joins": "miter", "miter_limit": 4,
    });
    assert_eq!(
        done,
        [Invocation::with_params("art.offset_path", params.clone())]
    );
    assert!(!dialogs.is_open(&seen.resources));

    // The next time with these values. The preview is taken back before another is shown, and at
    // the end.
    start(&mut seen, &mut draw);
    let shown = |offset: f64| {
        let mut params = params.clone();
        params["offset"] = json!(offset);
        params[PREVIEW] = json!(true);
        Invocation::with_params("art.offset_path", params)
    };
    let back = || Invocation::new(bae_ui::action::ids::REVERT_PREVIEW);
    assert_eq!(seen.click("Preview", &mut draw), [shown(2.5)]);
    seen.click("Offset:", &mut draw);
    let next = seen.typed_and("3.5", Key::Tab, &mut draw);
    assert_eq!(next, [back(), shown(3.5)]);
    assert_eq!(seen.click("Cancel", &mut draw), [back()]);

    // Another button that ends it, too.
    start(&mut seen, &mut draw);
    let all = seen.click("Copy", &mut draw);
    let mut copies = params.clone();
    copies["copy"] = json!(true);
    // (The checkbox is still on.)
    let copies = Invocation::with_params("art.offset_path", copies);
    assert_eq!(all.last(), Some(&copies));
    assert!(!dialogs.is_open(&seen.resources));
}

#[test]
fn a_bar_is_one_line() {
    let window = tables().get("test.bar").unwrap();
    let mut seen = Seen::new();
    let mut side = Works::default();
    let mut draw = |ui: &mut Ui, cx: &mut PanelContext<'_>| show(ui, cx, window, &mut side);
    seen.frame(vec![], &mut draw);
    seen.frame(vec![], &mut draw);
    let [a, b] = ["Size:", "Joins:"].map(|n| seen.of(n).0);
    assert!((a.center().y - b.center().y).abs() < 2.0 && a.right() < b.left());
}

const MENUS: &str = r#"
menubar test.menus "Menus" "菜单"
  menu file "File" "文件"
    item new "New..." "新建..." key=Cmd+N opens=test.offset
    menu recent "Open Recent" "最近打开的文件"
    line
    item save "Save" "存储" key=Cmd+S runs=file.save
  menu object "Object" "对象"
    note "Shapes" "形状"
    menu arrange "Arrange" "排列"
      item front "Bring to Front" "置于顶层" key=Cmd+Shift+]
      line
      item back "Send to Back" "置于底层"
    item group "Group" "编组" key=Cmd+G
  menu window "Window" "窗口" sorted
    item history "History" "历史记录" opens=panel:history
    item panel "All" "全部" opens=test.all
    item nowhere "Nowhere" "哪都没有" on=nowhere
"#;

#[test]
fn a_menu_bar_has_all_its_lines_and_those_nobody_handles_are_grey() {
    use bae_ui::menu::{MenuContext, MenuEntry, MenuItemSpec, build_menus_localized};
    let read = Tables::read(&[("all.txt", EVERYTHING), ("menus.txt", MENUS)]).unwrap();
    let menus = Menus {
        tables: Box::leak(Box::new(read)),
        id: "test.menus",
        workspace: "test",
        prefix: "test.",
    };
    assert_eq!(menus.check(), Vec::<String>::new());
    let mut app = bae_app::AppBuilder::new();
    menus.register(&mut app, &|_, item| item);
    let mut app = app.build();
    let items = app.registry::<MenuItemSpec>().snapshot();
    let tree = build_menus_localized(&items, "test", &|t| t.to_owned());
    fn texts(entries: &[MenuEntry]) -> String {
        let one = |e: &MenuEntry| match e {
            MenuEntry::Item { spec, .. } => spec.title.clone(),
            MenuEntry::Separator => "|".to_owned(),
            MenuEntry::Submenu { title, entries } => format!("{title}({})", texts(entries)),
        };
        entries.iter().map(one).collect::<Vec<_>>().join(" ")
    }
    let all: Vec<_> = tree.menus.iter().map(|(t, e)| (&**t, texts(e))).collect();
    let is = [
        ("File", "New... Open Recent() | Save"),
        (
            "Object",
            "Shapes Arrange(Bring to Front | Send to Back) Group",
        ),
        ("Window", "All History"),
    ];
    assert_eq!(all, is.map(|(t, e)| (t, e.to_owned())));
    // What each runs, and with which key.
    let (stage, resources) = (Stage::new(), Resources::new());
    let handled = std::collections::HashSet::from(["test.group".to_owned()]);
    let context = MenuContext::new(&stage, &resources, "test").with_actions(&handled);
    let on = |id: &str| items.get(id).unwrap().is_enabled(&context);
    assert!(on("test.group") && !on("test.front") && !on("test.save"));
    let does = |id: &str| items.get(id).unwrap().invocation();
    assert_eq!(does("test.new"), Invocation::new("test.offset"));
    assert_eq!(does("test.save"), Invocation::new("file.save"));
    let panel = json!({"id": "test.all"});
    let panel = Invocation::with_params(bae_ui::action::ids::OPEN_PANEL, panel);
    assert_eq!(does("test.panel"), panel);
    assert_eq!(does("test.history").params, json!({"id": "history"}));
    let keys = menus.bindings();
    let of = |id: &str| keys.iter().find(|b| b.action == id).map(|b| b.chord);
    assert_eq!(of("test.group"), bae_ui::Chord::parse("Cmd+G").ok());
    assert_eq!((keys.len(), of("test.back")), (4, None));

    let wrong = MENUS
        .replace("Cmd+S ", "Cmd+G ")
        .replace("=test.all", "=test.no");
    let wrong = Tables::read(&[("menus.txt", Box::leak(wrong.into_boxed_str()))]).unwrap();
    let menus = Menus {
        tables: Box::leak(Box::new(wrong)),
        ..menus
    };
    assert_eq!(
        menus.check(),
        [
            "`new` opens `test.offset`, which is not there",
            "`group` has the key of `save`: Cmd+G",
            "`panel` opens `test.no`, which is not there",
        ]
    );
}

const TOOLS: &str = r#"
drawing nib "M4 4L30 30" "M5 5L15 5C15 11 11 15 5 15Z"
drawing add_pen "M29 25L29 34" on=Pen
panel test.tools "Tools" "工具"
  slot
    tool pen "Pen Tool" "钢笔工具" key=P icon=nib
    tool add "Add Tool" "添加工具" key=+ icon=add_pen
  slot
    tool cut "Cut Tool" "剪切工具" opens=test.cut
"#;

/// The tool that is in use.
struct Uses(&'static str);

impl Side for Uses {
    fn is(&self, _: &PanelContext<'_>, control: &Part) -> Is {
        match control.id {
            "cut" => Is::NotDone,
            id => Is::Now(Value::On(id == self.0)),
        }
    }

    fn set(&mut self, _: &mut PanelContext<'_>, _: &Part, _: Value, _: Step) {}

    fn press(&mut self, _: &mut PanelContext<'_>, control: &Part) {
        self.0 = control.id;
    }
}

#[test]
fn tools_of_a_slot_are_behind_each_other() {
    let read = Tables::read(&[("tools.txt", TOOLS)]).unwrap();
    let window = &read.all()[0];
    let keys = tool_keys(window, "test.tool");
    let keys = keys.iter().map(|k| (k.action.as_str(), &k.params["id"]));
    assert_eq!(
        keys.collect::<Vec<_>>(),
        [("test.tool", &json!("pen")), ("test.tool", &json!("add"))]
    );
    let mut seen = Seen::new();
    let mut side = Uses("pen");
    let mut go = |seen: &mut Seen, events: Vec<Event>| {
        let mut draw = |ui: &mut Ui, cx: &mut PanelContext<'_>| show(ui, cx, window, &mut side);
        let did = seen.frame(events, &mut draw);
        (side.0, did)
    };
    for _ in 0..3 {
        go(&mut seen, vec![]);
    }
    let (pen, cut) = (seen.of("Pen Tool").0, seen.of("Cut Tool").0);
    assert_eq!((pen.top(), pen.left() < cut.left()), (cut.top(), true));
    // One that nobody made is not chosen, but its options can be looked at.
    let at = cut.center();
    let mut opened = Vec::new();
    go(&mut seen, vec![Event::PointerMoved(at)]);
    for pressed in [true, false, true, false] {
        let (uses, did) = go(&mut seen, vec![button(at, pressed)]);
        assert_eq!(uses, "pen");
        opened.extend(did);
    }
    assert_eq!(opened, [Invocation::new("test.cut")]);
    // Held, a slot shows what is behind it; let go there, that is chosen.
    let at = pen.center();
    go(&mut seen, vec![Event::PointerMoved(at), button(at, true)]);
    for _ in 0..10 {
        go(&mut seen, vec![]);
    }
    let add = seen.of("Add Tool").0.center();
    go(&mut seen, vec![Event::PointerMoved(add)]);
    assert_eq!(go(&mut seen, vec![button(add, false)]).0, "add");
    go(&mut seen, vec![]);
    go(&mut seen, vec![]);
    // It is the one that is seen now, and the list is gone.
    assert!(seen.named.iter().all(|(name, ..)| name != "Pen Tool"));
    assert_eq!(seen.of("Add Tool").0, pen);
}

#[test]
fn a_tool_needs_a_slot() {
    assert_eq!(
        wrong("panel a \"A\"\n  group\n    tool x \"X\""),
        "a.txt:2: tools are in a slot, and nothing else is"
    );
}

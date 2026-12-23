use super::{Desktop, Result};
use bae_app::Registry;
use bae_script::{ScriptWindow, ScriptWindows};
use bae_ui::files::{OpenRequest, SharedFilePicker};
use bae_ui::{
    ActionHandler, ActionInfo, Invocation, MenuContext, MenuItemSpec, PanelContext, PanelKind, tr,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const APPLY: &str = "motion.file.jsx_application";

/// What Cancel does at a question that came of the project script `window`
/// asked for: the script goes on with the open one.
pub fn keep_project(window: u64) -> Invocation {
    Invocation::with_params(APPLY, json!({"id": window, "kept": true}))
}
enum Phase {
    Issued,
    Save(Option<PathBuf>),
    Rendering(Vec<u64>),
    /// The project the script opens is being read.
    Reading,
    Ready(Result<Value>),
}
#[derive(Default, Clone)]
pub struct Requests(Arc<Mutex<BTreeMap<u64, Phase>>>);

impl Requests {
    pub fn take_save(&self, id: u64) -> Option<Option<PathBuf>> {
        let mut map = self.0.lock().unwrap();
        if matches!(map.get(&id), Some(Phase::Save(_)))
            && let Some(Phase::Save(path)) = map.insert(id, Phase::Issued)
        {
            return Some(path);
        }
        None
    }
    pub fn finish(&self, id: u64, result: Result<Value>) {
        self.0.lock().unwrap().insert(id, Phase::Ready(result));
    }
    /// The script `id` waits for the project it opens to be read.
    pub fn reading(&self, id: u64) {
        self.0.lock().unwrap().insert(id, Phase::Reading);
    }
    /// The project was read, and is the open one or did not open. Whether a
    /// script waited for it.
    pub fn read(&self, result: Result<()>) -> bool {
        let mut waited = false;
        for phase in self.0.lock().unwrap().values_mut() {
            if matches!(phase, Phase::Reading) {
                *phase = Phase::Ready(result.clone().map(|()| json!(true)));
                waited = true;
            }
        }
        waited
    }
    /// [`Self::finish`] for `w`'s request with what `work` gives, on a thread
    /// of its own. The windows go on meanwhile.
    fn finish_later(
        &self,
        id: u64,
        work: impl FnOnce() -> Result<Value> + Send + 'static,
    ) -> Result<()> {
        let requests = self.clone();
        std::thread::Builder::new()
            .name("bae-script-wait".into())
            .spawn(move || {
                let result = work();
                requests.finish(id, result);
                bae_gpu::warm_up::request_redraw();
            })
            .map(drop)
            .map_err(|e| e.to_string())
    }
    /// Moves `w`'s request on; returns whether it still waits for a render.
    pub(crate) fn draw(&self, cx: &mut PanelContext<'_>, w: &ScriptWindow) -> bool {
        use std::collections::btree_map::Entry;
        let mut pending = self.0.lock().unwrap();
        match pending.entry(w.id) {
            Entry::Vacant(slot) => {
                slot.insert(Phase::Issued);
                cx.invoke_with(APPLY, json!({"id":w.id}));
            }
            Entry::Occupied(slot) if matches!(slot.get(), Phase::Ready(_)) => {
                let Phase::Ready(result) = slot.remove() else {
                    unreachable!()
                };
                let reply = match result {
                    Ok(value) => json!({"value":value}),
                    Err(error) => json!({"error":error}),
                };
                cx.invoke_with(bae_script::RUN_SCRIPT, json!({"window":w.id,"event":reply}));
                cx.invoke(crate::scripts::REPORT);
            }
            Entry::Occupied(mut slot) if matches!(slot.get(), Phase::Rendering(_)) => {
                if let Some(queue) = cx.resources.get::<crate::SharedRenderQueue>() {
                    let queue = queue.lock();
                    if !queue.is_running() {
                        let Phase::Rendering(batch) = slot.get() else {
                            unreachable!()
                        };
                        let error = queue
                            .items()
                            .iter()
                            .filter(|i| batch.contains(&i.id))
                            .find_map(|i| match &i.status {
                                crate::render_queue::ItemStatus::Failed(e) => Some(e.clone()),
                                crate::render_queue::ItemStatus::Stopped { .. } => {
                                    Some("render stopped".into())
                                }
                                _ => None,
                            });
                        slot.insert(Phase::Ready(error.map_or(Ok(Value::Null), Err)));
                    }
                }
            }
            _ => {}
        }
        matches!(pending.get(&w.id), Some(Phase::Rendering(_)))
    }
}

pub(crate) fn install(app: &mut bae_app::AppBuilder, desktop: Desktop) {
    let reqs = Requests::default();
    app.insert_resource(reqs.clone());
    let menus = Menus {
        items: app.registry::<MenuItemSpec>(),
        handlers: Arc::downgrade(&app.registry::<dyn ActionHandler>()),
        infos: app.registry::<ActionInfo>(),
        panels: app.registry::<PanelKind>(),
    };
    let actions: Arc<dyn ActionHandler> = Arc::new(Actions {
        desktop,
        reqs,
        menus,
    });
    let _ = app.register_arc("bae.script.application", actions);
}

struct Actions {
    desktop: Desktop,
    reqs: Requests,
    menus: Menus,
}
/// What the menu bar looks at to grey items, so `executeCommand` runs only what
/// the user could click.
struct Menus {
    items: Arc<Registry<MenuItemSpec>>,
    /// Weak: this handler is in that registry (a strong one would keep the
    /// app's handlers, the script desktop and the session alive for ever).
    handlers: std::sync::Weak<Registry<dyn ActionHandler>>,
    infos: Arc<Registry<ActionInfo>>,
    panels: Arc<Registry<PanelKind>>,
}
impl Menus {
    fn enabled(&self, cx: &PanelContext<'_>, item: &crate::catalog::Item, params: &Value) -> bool {
        let Some(handlers) = self.handlers.upgrade() else {
            return false;
        };
        let actions = bae_ui::menu::handled_actions(
            &handlers.snapshot(),
            &self.infos.snapshot(),
            &self.panels.snapshot(),
        );
        let mcx = MenuContext::new(cx.stage, cx.resources, crate::menus::WORKSPACE)
            .with_actions(&actions);
        self.items.snapshot().iter().any(|e| {
            let spec = e.item();
            spec.title == item.title
                && spec.action == item.action
                && spec.params == *params
                && spec.is_enabled(&mcx)
        })
    }
}
impl Actions {
    fn perform(&self, cx: &mut PanelContext<'_>, w: &ScriptWindow) -> Result<Option<Value>> {
        let args = &w.tree["args"];
        match w.tree["op"].as_str() {
            // What it could not do at once (`sockets::Clients::call`).
            Some(op @ ("socketOpen" | "socketRead" | "socketWrite")) => {
                let (sockets, op) = (self.desktop.0.sockets.clone(), op.to_owned());
                let args = args.clone();
                self.reqs
                    .finish_later(w.id, move || sockets.call(None, &op, &args))?;
                Ok(None)
            }
            Some("folder") => {
                let picker = cx
                    .resources
                    .get::<SharedFilePicker>()
                    .ok_or("file picker unavailable")?;
                let title = args["title"].as_str().unwrap_or(tr("Select a folder"));
                Ok(Some(json!(picker.0.pick_folder(title))))
            }
            Some("pickFile") => {
                let request = OpenRequest {
                    title: args["title"].as_str().unwrap_or(tr("Open")).into(),
                    ..Default::default()
                };
                Ok(Some(json!(
                    SharedFilePicker::open(cx.resources, &request)
                        .into_iter()
                        .next()
                )))
            }
            Some("menu") => {
                let id = args["id"].as_u64().ok_or("expected menu command id")?;
                let item = super::menu_command(id).ok_or("unknown menu command")?;
                let params = if item.params.is_empty() {
                    Value::Null
                } else {
                    serde_json::from_str(item.params).map_err(|e| e.to_string())?
                };
                // Like AE: a greyed command does nothing.
                if self.menus.enabled(cx, &item, &params) {
                    cx.invoke_with(item.action, params);
                }
                Ok(Some(Value::Null))
            }
            Some("save") => {
                let path = args["path"]
                    .as_str()
                    .map(|s| self.desktop.output(Path::new(s)));
                if let Some(p) = &path
                    && !p.extension().and_then(|x| x.to_str()).is_some_and(|s| {
                        s.eq_ignore_ascii_case("bae") || s.eq_ignore_ascii_case("baez")
                    })
                {
                    return Err("save a BAE project with a .bae or .baez extension".into());
                }
                self.reqs.0.lock().unwrap().insert(w.id, Phase::Save(path));
                cx.invoke_with(bae_ui::action::ids::SAVE, json!({"script_window":w.id}));
                Ok(None)
            }
            // Another project in the open one's place: the script goes on in
            // it (`view_state::run_file_command` tells).
            Some("replaceProject") => {
                let (action, mut params) = match args["how"].as_str() {
                    Some("new") => (bae_ui::action::ids::NEW_PROJECT, json!({})),
                    Some("close") => (
                        bae_ui::action::ids::CLOSE_PROJECT,
                        json!({"changes": args["changes"]}),
                    ),
                    Some("open") => (
                        bae_ui::action::ids::OPEN_PROJECT,
                        match args["path"].as_str() {
                            Some(path) => json!({"path": path}),
                            None => json!({}),
                        },
                    ),
                    _ => return Err("unknown project request".into()),
                };
                params["script_window"] = json!(w.id);
                cx.invoke_with(action, params);
                Ok(None)
            }
            Some("render") => {
                let queue = &self.desktop.0.queue;
                let mut batch = Vec::new();
                {
                    let queue = queue.lock();
                    if queue.is_running() {
                        return Err("render queue is running".into());
                    }
                    batch.extend(
                        queue
                            .items()
                            .iter()
                            .filter(|i| {
                                i.render && i.status == crate::render_queue::ItemStatus::Queued
                            })
                            .map(|i| i.id),
                    );
                }
                if batch.is_empty() {
                    return Ok(Some(Value::Null));
                }
                crate::render_queue::start(queue, cx.stage, cx.resources)?;
                self.reqs
                    .0
                    .lock()
                    .unwrap()
                    .insert(w.id, Phase::Rendering(batch));
                Ok(None)
            }
            _ => Err("unknown application request".into()),
        }
    }
}

impl ActionHandler for Actions {
    fn actions(&self) -> Vec<String> {
        vec![APPLY.into()]
    }
    fn workspace(&self) -> Option<&str> {
        Some(crate::menus::WORKSPACE)
    }
    fn handle(&self, inv: &Invocation, cx: &mut PanelContext<'_>) -> bool {
        if inv.id != APPLY {
            return false;
        }
        let Some(id) = inv.params["id"].as_u64() else {
            return true;
        };
        if inv.params["kept"] == true {
            self.reqs.finish(id, Ok(json!(false)));
            return true;
        }
        let Some(w) = cx.resources.get::<ScriptWindows>().and_then(|s| {
            s.windows()
                .into_iter()
                .find(|w| w.id == id && w.tree["type"] == "application")
        }) else {
            return true;
        };
        match self.perform(cx, &w) {
            Ok(None) => {}
            Ok(Some(value)) => self.reqs.finish(id, Ok(value)),
            Err(e) => self.reqs.finish(id, Err(e)),
        }
        true
    }
}

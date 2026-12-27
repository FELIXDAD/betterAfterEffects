//! New versions of BAE: when it looks for one, the box at the lower right that says so, and
//! what the user answers. How it is downloaded and put in place is in `bae-update`.
//!
//! The box takes no focus and nothing waits for it. It does not come up while something
//! plays or the pointer drags, and with Preferences ▸ Updates ▸ Check automatically off BAE
//! asks nobody anything until Help ▸ Check for Updates… is chosen.

use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use bae_platform::AppDirs;
use bae_ui::theme::{self, color};
use bae_ui::{Invocation, dialog, tr, widgets};
use bae_update::{Place, Problem, Product, Start, Status, Then, Updater, Version};

/// Help ▸ Check for Updates….
pub const CHECK: &str = "app.check_updates";
/// Preferences ▸ Updates ▸ Check Now.
pub const CHECK_NOW: &str = "updates.check_now";
pub const AUTOMATICALLY: &str = "updates.check_automatically";
pub const IN_BACKGROUND: &str = "updates.download_in_background";
pub const WITHOUT_ASKING: &str = "updates.install_automatically";
/// Quit, and start again as the new version ([`bae_ui::action::ids::QUIT`]).
pub const RESTART: &str = "update";

/// The first look, once BAE has settled.
const FIRST_LOOK: Duration = Duration::from_secs(40);
const BETWEEN_LOOKS: Duration = Duration::from_secs(6 * 60 * 60);

/// What this start has to tell.
#[derive(Clone, Debug, PartialEq, Eq)]
enum News {
    Updated,
    WentBack {
        version: String,
        why: Option<Problem>,
    },
    /// Neither version is there as a whole.
    Incomplete,
    /// It could not be put in place when BAE was closed the last time.
    NotYet {
        version: Version,
        why: Problem,
    },
}

pub struct Updates {
    updater: Arc<Updater>,
    prefs: Arc<bae_prefs::PrefsStore>,
    /// Whether this copy can be brought up to date ([`Place::of`]).
    place: Result<Place, Problem>,
    news: Option<News>,
    /// This version is new, and nobody knows yet that it works.
    first: bool,
    /// The window was drawn.
    shown_at: Option<Instant>,
    next_look: Option<Instant>,
    /// The user asked for what is going on now: they hear of it whatever comes.
    asked: bool,
    /// What the user closed the box on.
    closed: Option<Status>,
    /// The box is up.
    open: bool,
    /// How high it was the last time.
    height: f32,
}

/// BAE ends at once: the old version is being put back and starts then.
pub struct GoesBack;

impl Updates {
    /// Asked first, by the one BAE that will have a window. `changed` is called from other
    /// threads when there is something new to show.
    pub fn start(
        product: Product,
        dirs: &AppDirs,
        prefs: Arc<bae_prefs::PrefsStore>,
        changed: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, GoesBack> {
        let exe = std::env::current_exe().unwrap_or_default();
        let arguments: Vec<OsString> = std::env::args_os().skip(1).collect();
        let start = bae_update::at_start(&product, &exe, &arguments);
        let place = Place::of(&product, &exe);
        let updater = Updater::new(product, exe, dirs, changed);
        let mut news = None;
        match start {
            Start::End => return Err(GoesBack),
            Start::Nothing => {}
            Start::First => news = Some(News::Updated),
            // (It is put in place when BAE is closed, or now.)
            Start::Waiting { version, why } => {
                updater.set(Status::Ready(version));
                // (BAE was closed: nobody heard of it then.)
                news = why.map(|why| News::NotYet { version, why });
            }
            Start::Incomplete => news = Some(News::Incomplete),
            Start::WentBack { version, why } => {
                // (What only could not be put in place is offered again.)
                if why.as_ref().is_none_or(Problem::of_the_version)
                    && let Some(version) = Version::parse(&version)
                {
                    updater.skip(version);
                }
                news = Some(News::WentBack { version, why });
            }
        }
        Ok(Updates {
            updater,
            prefs,
            place,
            first: news == Some(News::Updated),
            news,
            shown_at: None,
            next_look: None,
            asked: false,
            closed: None,
            open: false,
            height: 0.0,
        })
    }

    /// The window is there: a new version works, and the looks begin.
    pub fn window_shown(&mut self, now: Instant) {
        if self.shown_at.is_some() {
            return;
        }
        self.shown_at = Some(now);
        self.next_look = Some(now + FIRST_LOOK);
        if std::mem::take(&mut self.first) {
            let updater = self.updater.clone();
            // (It writes a file.)
            std::thread::spawn(move || {
                if let Ok(exe) = std::env::current_exe() {
                    bae_update::good(&updater.product, &exe);
                }
            });
        }
    }

    /// Whether BAE may look by itself: a copy from a package, whose maker signs.
    fn by_itself(&self) -> bool {
        self.prefs.current().bool(AUTOMATICALLY)
            && self.place != Err(Problem::NotAPackage)
            && !self.updater.product.keys.is_empty()
    }

    /// Looks when it is time; when to be asked again.
    pub fn tick(&mut self, now: Instant) -> Option<Instant> {
        let due = self.next_look?;
        if now < due {
            return Some(due);
        }
        if self.by_itself() {
            self.asked = false;
            self.updater.look(false, self.downloads_first());
        }
        self.next_look = Some(now + BETWEEN_LOOKS);
        self.next_look
    }

    /// The user wants to know.
    pub fn check(&mut self) {
        self.asked = true;
        self.closed = None;
        self.news = None;
        self.updater.look(true, self.downloads_first());
    }

    /// A new version is downloaded, checked and unpacked before anybody hears of it: then it is
    /// one click and a few seconds away.
    fn downloads_first(&self) -> bool {
        let prefs = self.prefs.current();
        self.place.is_ok() && (prefs.bool(IN_BACKGROUND) || prefs.bool(WITHOUT_ASKING))
    }

    /// While `hold` nothing of that goes on: BAE plays, renders or saves.
    pub fn hold(&self, hold: bool) {
        self.updater.hold(hold);
    }

    /// Preferences ▸ Updates: what stands for `<Version>` and the others.
    pub fn infos(&self) -> [(&'static str, String); 3] {
        let last = self.updater.remembered();
        let looked = last.looked.map(|at| {
            let at = SystemTime::UNIX_EPOCH + Duration::from_secs(at);
            let at = chrono::DateTime::<chrono::Local>::from(at);
            let at = at.format("%Y-%m-%d %H:%M").to_string();
            match last.from {
                Some(from) => tr("{time}, from {place}")
                    .replace("{time}", &at)
                    .replace("{place}", &from),
                None => at,
            }
        });
        let status = match self.updater.status() {
            Status::Idle => String::new(),
            status => self.words(&status, None).0,
        };
        [
            ("<Version>", self.updater.product.version.to_string()),
            (
                "<LastChecked>",
                looked.unwrap_or_else(|| tr("Never").to_owned()),
            ),
            ("<UpdateStatus>", status),
        ]
    }

    /// The new version takes the place of this one when BAE has ended, `project` open again
    /// where it was restarted for it.
    pub fn finish(&self, restart: bool, project: Option<PathBuf>) -> Result<(), Problem> {
        let then = match restart {
            true => Then::Start(project.into_iter().map(OsString::from).collect()),
            false => Then::Nothing,
        };
        self.updater.install(&then)
    }

    /// Whether a version waits to be put in place.
    pub fn waits(&self) -> bool {
        matches!(self.updater.status(), Status::Ready(_))
    }

    /// The title and the text of the box. `busy`: why BAE cannot be restarted now.
    fn words(&self, status: &Status, busy: Option<&str>) -> (String, String) {
        let named = |text: &str, version: &dyn std::fmt::Display| {
            tr(text).replace("{version}", &version.to_string())
        };
        let mine = self.updater.product.version;
        match status {
            Status::Idle => Default::default(),
            Status::Looking => (tr("Checking for updates…").to_owned(), String::new()),
            Status::Newest => (
                tr("BAE is up to date").to_owned(),
                named("{version} is the newest version.", &mine),
            ),
            Status::Found(version) => (
                named("BAE {version} is available", version),
                match &self.place {
                    Ok(_) => named("You have {version}.", &mine),
                    Err(problem) => problem.sentence(),
                },
            ),
            Status::Downloading { version, done, size } => (
                named("Downloading BAE {version}", version),
                match size {
                    0 => String::new(),
                    size => format!("{} / {} MB", done / 1_000_000, size.div_ceil(1_000_000)),
                },
            ),
            Status::Checking(version) => (
                named("Downloading BAE {version}", version),
                tr("Checking the package…").to_owned(),
            ),
            Status::Ready(version) => (
                named("BAE {version} is ready", version),
                busy.map_or_else(
                    || tr("BAE restarts with the new version and opens the project again. Otherwise it is installed when you quit.").to_owned(),
                    str::to_owned,
                ),
            ),
            Status::Failed { version, problem } => (
                match version {
                    Some(version) => named("BAE {version} was not installed", version),
                    None => tr("Could not check for updates").to_owned(),
                },
                problem.sentence(),
            ),
        }
    }

    /// Whether the user has to hear of `status`.
    fn to_tell(&self, status: &Status) -> bool {
        if self.closed.as_ref() == Some(status) {
            return false;
        }
        match status {
            Status::Idle => false,
            Status::Looking | Status::Newest => self.asked,
            // Without asking: it is there when BAE is closed.
            Status::Ready(_) => self.asked || !self.prefs.current().bool(WITHOUT_ASKING),
            // (What goes wrong in the background is tried again with the next look.)
            _ => self.asked || !self.downloads_first(),
        }
    }

    /// Whether the box is up, or comes up with the next frame.
    pub fn shows(&self) -> bool {
        self.open || self.news.is_some() || self.to_tell(&self.updater.status())
    }

    /// Draws the box over `ctx`, once it is `calm`; what its buttons run.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        busy: Option<&str>,
        calm: bool,
    ) -> Option<Invocation> {
        let status = self.updater.status();
        let tell = self.news.is_some() || self.to_tell(&status);
        self.open = tell && (self.open || calm);
        if !self.open {
            return None;
        }
        let mut answer = None;
        let area = egui::Area::new(egui::Id::new("bae-updates"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-14.0, -34.0));
        let shown = area.show(ctx, |ui| {
            egui::Frame::new()
                .fill(color::PANEL)
                .stroke(egui::Stroke::new(1.0, color::FLOATING_EDGE))
                .corner_radius(6.0)
                .shadow(egui::Shadow {
                    offset: [0, 4],
                    blur: 16,
                    spread: 0,
                    color: color::FLOATING_SHADOW,
                })
                .inner_margin(egui::Margin::symmetric(14, 12))
                .show(ui, |ui| {
                    ui.set_width(WIDTH);
                    answer = match self.news.clone() {
                        Some(news) => self.tell_news(ui, &news),
                        None => self.tell(ui, &status, busy),
                    };
                });
        });
        // Its place comes of the height it had: another one hangs over the edge, and jumps away
        // under the pointer with the next frame. That is now.
        let height = shown.response.rect.height();
        if self.height != height {
            self.height = height;
            ctx.request_repaint();
        }
        answer
    }

    fn tell_news(&mut self, ui: &mut egui::Ui, news: &News) -> Option<Invocation> {
        let mine = self.updater.product.version;
        let (title, text, by_hand_version) = match news {
            News::Updated => (
                tr("BAE was updated to {version}").replace("{version}", &mine.to_string()),
                String::new(),
                None,
            ),
            News::NotYet { version, why } => (
                tr("BAE {version} was not installed").replace("{version}", &version.to_string()),
                why.sentence(),
                None,
            ),
            News::Incomplete => (
                tr("BAE was not updated completely").to_owned(),
                tr("Some of its files could not be replaced. Please download BAE and put it in place by hand.").to_owned(),
                None,
            ),
            News::WentBack { version, why } => (
                tr(match why.as_ref().is_none_or(Problem::of_the_version) {
                    true => "BAE {version} did not start. This is {old} again.",
                    false => "BAE {version} was not installed",
                })
                .replace("{version}", version)
                .replace("{old}", &mine.to_string()),
                why.as_ref().map(Problem::sentence).unwrap_or_default(),
                Version::parse(version),
            ),
        };
        heading(ui, &title, &text);
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if dialog::pill(ui, tr("OK"), true, true).clicked() {
                self.news = None;
            }
            if matches!(news, News::Updated) {
                ui.add_space(8.0);
                self.whats_new(ui, mine);
            }
        });
        if matches!(news, News::WentBack { .. } | News::Incomplete) {
            by_hand(ui, by_hand_version);
        }
        None
    }

    fn whats_new(&self, ui: &mut egui::Ui, version: Version) {
        if widgets::link(ui, tr("What’s New")).clicked() {
            let page = self.updater.product.page_of(Some(version));
            bae_platform::open(std::path::Path::new(&page));
        }
    }

    fn tell(
        &mut self,
        ui: &mut egui::Ui,
        status: &Status,
        busy: Option<&str>,
    ) -> Option<Invocation> {
        let (title, text) = self.words(status, busy);
        heading(ui, &title, &text);
        if let Status::Downloading { done, size, .. } = status {
            ui.add_space(6.0);
            let part = *done as f32 / (*size).max(1) as f32;
            progress(ui, part.clamp(0.0, 1.0), &title);
        }
        let mut answer = None;
        ui.add_space(8.0);
        ui.horizontal(|ui| match status {
            Status::Idle | Status::Looking | Status::Checking(_) => {}
            Status::Newest => {
                if dialog::pill(ui, tr("OK"), true, true).clicked() {
                    self.close(status);
                }
            }
            Status::Found(version) => {
                let mine = self.place.is_ok();
                if mine && dialog::pill(ui, tr("Update"), true, true).clicked() {
                    self.asked = true;
                    self.updater.download(*version);
                }
                if dialog::pill(ui, tr("Later"), false, true).clicked() {
                    self.close(status);
                }
                ui.add_space(4.0);
                self.whats_new(ui, *version);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let more = widgets::menu_button(ui, "⋯", |ui| {
                        ui.button(tr("Skip This Version")).clicked()
                    });
                    if more.inner == Some(true) {
                        self.updater.skip(*version);
                    }
                });
            }
            Status::Downloading { .. } => {
                if dialog::pill(ui, tr("Cancel"), false, true).clicked() {
                    self.updater.stop();
                }
            }
            Status::Ready(version) => {
                if dialog::pill(ui, tr("Restart and Update"), true, busy.is_none()).clicked() {
                    answer = Some(Invocation::with_params(
                        bae_ui::action::ids::QUIT,
                        serde_json::json!({ RESTART: true }),
                    ));
                }
                if dialog::pill(ui, tr("Later"), false, true).clicked() {
                    self.close(status);
                }
                ui.add_space(4.0);
                self.whats_new(ui, *version);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let more = widgets::menu_button(ui, "⋯", |ui| {
                        ui.button(tr("Skip This Version")).clicked()
                    });
                    if more.inner == Some(true) {
                        self.updater.skip(*version);
                    }
                });
            }
            Status::Failed { version, .. } => {
                if dialog::pill(ui, tr("Try Again"), true, true).clicked() {
                    match version {
                        Some(version) => self.updater.download(*version),
                        None => self.check(),
                    }
                }
                if dialog::pill(ui, tr("Close"), false, true).clicked() {
                    self.close(status);
                }
            }
        });
        match status {
            Status::Found(version) | Status::Ready(version) => by_hand(ui, Some(*version)),
            Status::Failed { version, problem } if problem.by_hand() || version.is_none() => {
                by_hand(ui, *version);
            }
            _ => {}
        }
        answer
    }

    fn close(&mut self, status: &Status) {
        self.closed = Some(status.clone());
        self.open = false;
    }
}

const WIDTH: f32 = 330.0;

fn heading(ui: &mut egui::Ui, title: &str, text: &str) {
    let font = theme::bold(ui.ctx(), theme::metrics::FONT_SIZE + 1.0).unwrap_or_else(theme::body);
    ui.label(
        egui::RichText::new(title)
            .font(font)
            .color(color::TEXT_STRONG),
    );
    if !text.is_empty() {
        ui.add_space(3.0);
        ui.add(egui::Label::new(egui::RichText::new(text).color(color::TEXT)).wrap());
    }
}

/// Where `version`, or the newest one, is to be had with a browser.
fn by_hand(ui: &mut egui::Ui, version: Option<Version>) {
    ui.add_space(7.0);
    crate::ui::downloads::links(ui, version.map(|v| v.to_string()).as_deref());
}

fn progress(ui: &mut egui::Ui, part: f32, name: &str) {
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 4.0), egui::Sense::hover());
    response.widget_info(|| {
        let mut info = egui::WidgetInfo::labeled(egui::WidgetType::ProgressIndicator, true, name);
        info.value = Some(f64::from(part));
        info
    });
    ui.painter().rect_filled(rect, 2.0, color::FIELD);
    let done = egui::Rect::from_min_size(rect.min, egui::vec2(rect.width() * part, rect.height()));
    ui.painter().rect_filled(done, 2.0, color::ACCENT);
}

pub const ZH: &[(&str, &str)] = &[
    ("{time}, from {place}", "{time}，来自 {place}"),
    ("Check for Updates...", "检查更新..."),
    ("Checking for updates…", "正在检查更新…"),
    ("BAE is up to date", "BAE 已经是最新版"),
    (
        "{version} is the newest version.",
        "{version} 是最新的一版。",
    ),
    ("BAE {version} is available", "发现新版 BAE {version}"),
    ("You have {version}.", "你现在用的是 {version}。"),
    ("Downloading BAE {version}", "正在下载 BAE {version}"),
    ("Checking the package…", "正在核对安装包…"),
    ("BAE {version} is ready", "BAE {version} 已经准备好"),
    (
        "BAE restarts with the new version and opens the project again. Otherwise it is installed when you quit.",
        "重启后就是新版，现在的工程会重新打开。不重启的话，退出 BAE 时会自动换好。",
    ),
    ("BAE {version} was not installed", "BAE {version} 没有装上"),
    ("Could not check for updates", "没能检查更新"),
    ("BAE was updated to {version}", "BAE 已更新到 {version}"),
    (
        "BAE {version} did not start. This is {old} again.",
        "BAE {version} 没能启动，已经退回 {old}。",
    ),
    ("BAE was not updated completely", "BAE 没有更新完整"),
    (
        "Some of its files could not be replaced. Please download BAE and put it in place by hand.",
        "有些文件没能换成功。请下载 BAE，手动覆盖一次。",
    ),
    ("What’s New", "看看更新了什么"),
    ("Update", "更新"),
    ("Later", "稍后"),
    ("Skip This Version", "跳过这一版"),
    ("Restart and Update", "重启并更新"),
    ("Try Again", "再试一次"),
    ("Never", "从未"),
    (
        "BAE is rendering. It can be restarted when that is done.",
        "正在渲染，等它完成再重启。",
    ),
    (
        "BAE is saving. It can be restarted when that is done.",
        "正在存盘，等它完成再重启。",
    ),
    (
        "BAE is analyzing footage. It can be restarted when that is done.",
        "正在分析画面，等它完成再重启。",
    ),
];

#[cfg(test)]
mod tests {
    use egui_kittest::Harness;
    use egui_kittest::kittest::{NodeT as _, Queryable as _};

    use super::*;

    const NEW: Version = Version(0, 2, 7);

    struct Shown {
        updates: Updates,
        busy: Option<&'static str>,
        calm: bool,
        answer: Option<Invocation>,
    }

    /// The box in a window, of a BAE 0.2.6 that is installed (`place`).
    fn harness(
        place: Result<Place, Problem>,
        folder: &tempfile::TempDir,
    ) -> Harness<'static, Shown> {
        let mut product = Product::bae("0.2.6");
        // (Nobody is there: no test asks anything of the real page.)
        product.releases = vec!["http://127.0.0.1:9/releases".into()];
        product.keys = vec![[1; 32]];
        let dirs = AppDirs::under_root(folder.path());
        dirs.create_all().unwrap();
        let updates = Updates {
            updater: Updater::new(product, folder.path().join("bae"), &dirs, || {}),
            prefs: Arc::default(),
            place,
            news: None,
            first: false,
            shown_at: None,
            next_look: None,
            asked: false,
            closed: None,
            open: false,
            height: 0.0,
        };
        let shown = Shown {
            updates,
            busy: None,
            calm: true,
            answer: None,
        };
        Harness::builder()
            .with_size(egui::vec2(900.0, 600.0))
            .build_ui_state(
                |ui, shown: &mut Shown| {
                    let answer = shown.updates.show(ui.ctx(), shown.busy, shown.calm);
                    shown.answer = answer.or(shown.answer.take());
                },
                shown,
            )
    }

    fn place(folder: &tempfile::TempDir) -> Result<Place, Problem> {
        Ok(Place {
            kind: bae_update::Kind::Folder,
            root: folder.path().to_owned(),
            waiting: folder.path().join(".update"),
        })
    }

    fn texts(h: &Harness<'_, Shown>) -> Vec<String> {
        let nodes = h.root().children_recursive();
        let text = |n: egui_kittest::Node<'_>| {
            let node = n.accesskit_node();
            node.label().or_else(|| node.value())
        };
        nodes.filter_map(text).filter(|t| !t.is_empty()).collect()
    }

    fn says(h: &Harness<'_, Shown>, text: &str) -> bool {
        texts(h).iter().any(|t| t.contains(text))
    }

    fn click(h: &mut Harness<'_, Shown>, label: &str) {
        h.get_by_label(tr(label)).click();
        h.run_steps(4);
    }

    fn choose(h: &Harness<'_, Shown>, key: &str, on: bool) {
        let prefs = h.state().updates.prefs.clone();
        let mut changed = (*prefs.current()).clone();
        changed.set(key, on);
        prefs.set(changed).unwrap();
    }

    /// From “there is one” to the restart, and what each button does, for those who want to be
    /// asked before anything is downloaded.
    #[test]
    fn a_new_version_is_offered_downloaded_and_installed() {
        let folder = tempfile::tempdir().unwrap();
        let mut h = harness(place(&folder), &folder);
        h.run_steps(2);
        assert!(texts(&h).is_empty(), "nothing to say: {:?}", texts(&h));
        choose(&h, IN_BACKGROUND, false);
        let set = |h: &mut Harness<'_, Shown>, status| {
            h.state().updates.updater.set(status);
            h.run_steps(3);
        };
        // Something plays: it waits.
        h.state_mut().calm = false;
        set(&mut h, Status::Found(NEW));
        assert!(!says(&h, "0.2.7"));
        h.state_mut().calm = true;
        h.run_steps(3);
        assert!(says(&h, "0.2.7") && says(&h, "0.2.6"), "{:?}", texts(&h));
        // Then it stays, whatever goes on.
        h.state_mut().calm = false;
        h.run_steps(3);
        assert!(says(&h, "0.2.7"));
        // It is in the corner, above the status bar.
        let button = h.get_by_label(tr("Update")).rect();
        assert!(
            button.left() > 500.0 && button.bottom() > 480.0 && button.bottom() < 570.0,
            "{button:?}"
        );
        // (The focus is where it was: nothing of the box has it.)
        assert!(h.ctx.memory(|m| m.focused().is_none()));
        // Later: not again for this one.
        click(&mut h, "Later");
        assert!(!says(&h, "0.2.7"));
        h.state_mut().calm = true;
        h.run_steps(3);
        assert!(!says(&h, "0.2.7"));

        set(
            &mut h,
            Status::Downloading {
                version: NEW,
                done: 12_000_000,
                size: 28_000_000,
            },
        );
        assert!(says(&h, "12 / 28 MB"), "{:?}", texts(&h));
        click(&mut h, "Cancel");
        set(&mut h, Status::Ready(NEW));
        // Not while something is rendered.
        let reason = "BAE is rendering. It can be restarted when that is done.";
        h.state_mut().busy = Some(reason);
        h.run_steps(3);
        assert!(says(&h, reason));
        click(&mut h, "Restart and Update");
        assert!(h.state().answer.is_none());
        h.state_mut().busy = None;
        h.run_steps(3);
        click(&mut h, "Restart and Update");
        let quit = h.state_mut().answer.take().unwrap();
        assert_eq!(quit.id, bae_ui::action::ids::QUIT);
        assert_eq!(quit.params, serde_json::json!({ "update": true }));
        assert!(h.state().updates.waits());
    }

    /// Whatever it says next, its buttons are where they stay: drawn no more often than it asks
    /// for, as in the window (nothing else moves, the pointer neither).
    #[test]
    fn the_box_stays_in_its_corner() {
        let folder = tempfile::tempdir().unwrap();
        let mut h = harness(place(&folder), &folder);
        choose(&h, IN_BACKGROUND, false);
        h.run_steps(3);
        let (version, done, size) = (NEW, 1_000_000, 28_000_000);
        for status in [
            Status::Found(NEW),
            Status::Downloading {
                version,
                done,
                size,
            },
            Status::Checking(NEW),
            Status::Ready(NEW),
            Status::Checking(NEW),
        ] {
            h.state().updates.updater.set(status.clone());
            h.step();
            for _ in 0..5 {
                if !h.ctx.has_requested_repaint() {
                    break;
                }
                h.step();
            }
            let area = h.ctx.memory(|m| m.area_rect("bae-updates"));
            let bottom = area.unwrap().bottom();
            assert!((bottom - 566.0).abs() < 1.0, "{status:?}: {bottom}");
        }
    }

    /// What nobody asked for is not told when it goes wrong before there was anything to see.
    #[test]
    fn only_who_asks_hears_that_there_is_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let mut h = harness(place(&folder), &folder);
        let wait = |h: &mut Harness<'_, Shown>| {
            let began = Instant::now();
            while h.state().updates.updater.status() == Status::Looking {
                assert!(began.elapsed() < Duration::from_secs(60));
                std::thread::sleep(Duration::from_millis(20));
            }
            h.run_steps(3);
        };
        let now = Instant::now();
        let updates = &mut h.state_mut().updates;
        assert_eq!(updates.tick(now), None, "not before there is a window");
        updates.window_shown(now);
        assert_eq!(updates.tick(now), Some(now + FIRST_LOOK));
        assert_eq!(updates.updater.status(), Status::Idle);
        let next = updates.tick(now + FIRST_LOOK).unwrap();
        assert_eq!(next, now + FIRST_LOOK + BETWEEN_LOOKS);
        assert!(!h.state().updates.shows(), "looking draws nothing");
        wait(&mut h);
        assert!(!h.state().updates.shows());
        assert!(texts(&h).is_empty(), "{:?}", texts(&h));
        // Downloaded in the background: nobody hears of it before it is there, unless they
        // want to be asked first.
        let (done, size) = (1, 2);
        let version = NEW;
        for (status, tells) in [
            (Status::Found(NEW), [false, true]),
            (
                Status::Downloading {
                    version,
                    done,
                    size,
                },
                [false, true],
            ),
            (Status::Ready(NEW), [true, true]),
        ] {
            h.state().updates.updater.set(status.clone());
            for (first, tells) in [true, false].into_iter().zip(tells) {
                choose(&h, IN_BACKGROUND, first);
                assert_eq!(h.state().updates.shows(), tells, "{status:?} {first}");
            }
        }
        h.state().updates.updater.set(Status::Idle);
        choose(&h, IN_BACKGROUND, true);
        // Asked for.
        h.state_mut().updates.check();
        wait(&mut h);
        assert!(
            says(&h, tr("Could not check for updates")),
            "{:?}",
            texts(&h)
        );
        click(&mut h, "Close");
        assert!(texts(&h).is_empty(), "{:?}", texts(&h));
        // Switched off: nothing is asked of anybody.
        choose(&h, AUTOMATICALLY, false);
        h.state().updates.updater.set(Status::Idle);
        h.state_mut().updates.tick(next).unwrap();
        assert_eq!(h.state().updates.updater.status(), Status::Idle);
    }

    #[test]
    fn a_copy_that_cannot_change_itself_says_where_to_get_it() {
        let folder = tempfile::tempdir().unwrap();
        let mut h = harness(Err(Problem::NotInstalled), &folder);
        h.state().updates.updater.set(Status::Found(NEW));
        h.run_steps(3);
        assert!(says(&h, &Problem::NotInstalled.sentence()));
        assert!(h.query_by_label(tr("Update")).is_none());
        for place in ["GitHub Downloads", "rimlight.studio Downloads"] {
            h.get_by_label(tr(place));
        }
    }

    #[test]
    fn the_first_start_and_the_way_back_are_told() {
        let folder = tempfile::tempdir().unwrap();
        let mut h = harness(place(&folder), &folder);
        h.state_mut().updates.news = Some(News::Updated);
        h.run_steps(3);
        assert!(says(&h, "0.2.6"));
        h.get_by_label(tr("What’s New"));
        click(&mut h, "OK");
        assert!(texts(&h).is_empty(), "{:?}", texts(&h));
        let why = Problem::Ended("exit code 3".into());
        h.state_mut().updates.news = Some(News::WentBack {
            version: "0.2.7".into(),
            why: Some(why),
        });
        h.run_steps(3);
        assert!(
            says(&h, "0.2.7") && says(&h, "exit code 3"),
            "{:?}",
            texts(&h)
        );
        // Not the version's fault: it is not said to have failed.
        h.state_mut().updates.news = Some(News::WentBack {
            version: "0.2.7".into(),
            why: Some(Problem::Interrupted),
        });
        h.run_steps(3);
        assert!(says(
            &h,
            &tr("BAE {version} was not installed").replace("{version}", "0.2.7")
        ));
        let why = Problem::InUse("bae-aex-runner.exe".into());
        let version = Version::parse("0.2.7").unwrap();
        h.state_mut().updates.news = Some(News::NotYet { version, why });
        h.run_steps(3);
        assert!(says(&h, "0.2.7") && says(&h, "bae-aex-runner.exe"));
        assert!(h.query_by_label(tr("GitHub Downloads")).is_none());
        h.state_mut().updates.news = Some(News::Incomplete);
        h.run_steps(3);
        assert!(says(&h, tr("BAE was not updated completely")));
        for place in ["GitHub Downloads", "rimlight.studio Downloads"] {
            h.get_by_label(tr(place));
        }
    }
}

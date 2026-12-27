//! The menus a right click opens, and that of the wrench: what is in them is the habits'
//! ([`crate::habits::Habits::menus`]), whether a line can be chosen now is said here.

use bae_ui::{Invocation, tr};
use egui::{Response, Ui};
use serde_json::Value;

use crate::habits::{Habits, params};

/// A line of a menu.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Line<'a> {
    Between,
    /// Its title and the lines inside.
    Menu(&'a str, &'a [&'static str]),
    /// Its title, and what it does.
    Item(&'static str, Option<(&'static str, &'static str)>),
}

/// How a line is now.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct State {
    pub off: bool,
    /// It is a switch, and stands so.
    pub on: Option<bool>,
    /// What it is called now, where that is something else.
    pub title: Option<&'static str>,
}

/// These do something of the timeline's own, not one of the habits' actions.
#[cfg(test)]
const OF_THE_TIMELINE: [&str; 4] = ["edit.head", "edit.show", "edit.clip_set", "edit.reveal"];

fn lines(table: &'static str) -> impl Iterator<Item = &'static str> {
    table
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
}

/// The lines of the menu `name`.
fn menu(table: &'static str, name: &str) -> Vec<&'static str> {
    let is = |l: &&str| l.strip_prefix('[').and_then(|l| l.strip_suffix(']')) == Some(name);
    let own = lines(table).skip_while(|l| !is(l)).skip(1);
    own.take_while(|l| !l.starts_with('[')).collect()
}

/// The first line of `of`, and how many it takes.
fn next<'a>(of: &'a [&'static str]) -> Option<(Line<'a>, usize)> {
    let first = of.first()?.trim_start();
    if first == "-" {
        return Some((Line::Between, 1));
    }
    let mut parts = first.splitn(3, '|');
    let (title, _, does) = (parts.next()?, parts.next(), parts.next());
    let deep = |l: &str| l.len() - l.trim_start().len();
    if does == Some(">") {
        let own = deep(of[0]);
        let inside = of[1..].iter().take_while(|l| deep(l) > own).count();
        return Some((Line::Menu(title, &of[1..=inside]), 1 + inside));
    }
    let does = does.map(|d| d.split_once(' ').unwrap_or((d, "")));
    Some((Line::Item(title, does), 1))
}

/// What the lines are called in Chinese, for all menus.
pub(crate) fn names(habits: &Habits) -> Vec<(&'static str, &'static str)> {
    let named = lines(habits.menus).filter_map(|l| l.trim_start().split_once('|'));
    named
        .map(|(en, rest)| (en, rest.split('|').next().unwrap_or(rest)))
        .collect()
}

/// Draws the menu; what was chosen in it.
pub(crate) fn show(
    ui: &mut Ui,
    habits: &Habits,
    name: &str,
    state: &dyn Fn(&str, &Value) -> State,
) -> Option<Invocation> {
    let mut chosen = None;
    let all = menu(habits.menus, name);
    let most = ui.ctx().content_rect().height() - 24.0;
    egui::ScrollArea::vertical()
        .max_height(most)
        .show(ui, |ui| inside(ui, &all, state, &mut chosen));
    chosen
}

fn inside(
    ui: &mut Ui,
    mut rest: &[&'static str],
    state: &dyn Fn(&str, &Value) -> State,
    chosen: &mut Option<Invocation>,
) {
    while let Some((line, long)) = next(rest) {
        match line {
            Line::Between => {
                ui.separator();
            }
            Line::Menu(title, own) => {
                ui.menu_button(tr(title), |ui| inside(ui, own, state, chosen));
            }
            Line::Item(title, None) => {
                let r = ui.add_enabled(false, egui::Button::new(tr(title)));
                r.on_disabled_hover_text(tr("Not made yet"));
            }
            Line::Item(title, Some((id, json))) => {
                let what = params(json);
                let now = state(id, &what);
                let title = now.title.unwrap_or(title);
                let pressed = |r: Response| r.clicked();
                let done = ui.add_enabled_ui(!now.off, |ui| match now.on {
                    Some(mut on) => pressed(bae_ui::widgets::checkbox(ui, &mut on, tr(title))),
                    None => pressed(ui.button(tr(title))),
                });
                if done.inner {
                    *chosen = Some(Invocation::with_params(id, what));
                    ui.close();
                }
            }
        }
        rest = &rest[long..];
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::habits::PREMIERE;

    #[test]
    fn every_line_can_be_read() {
        let known: Vec<&str> = PREMIERE.actions.iter().map(|(id, _)| *id).collect();
        for name in [
            "clip", "point", "fade", "ruler", "head", "patch", "target", "settings",
        ] {
            let all = menu(PREMIERE.menus, name);
            assert!(all.len() > 1, "{name}");
            let mut rest = &all[..];
            let mut items = 0;
            while let Some((line, long)) = next(rest) {
                let inner = match line {
                    Line::Menu(_, own) => own.to_vec(),
                    _ => vec![rest[0]],
                };
                for l in inner {
                    if let Some((Line::Item(title, does), _)) = next(&[l]) {
                        assert!(!title.is_empty());
                        items += 1;
                        if let Some((id, json)) = does {
                            let own = OF_THE_TIMELINE.contains(&id);
                            assert!(own || known.contains(&id), "{id}");
                            params(json);
                        }
                    }
                }
                rest = &rest[long..];
            }
            assert!(items > 1, "{name}");
        }
        assert!(names(&PREMIERE).contains(&("Optical Flow", "光流法")));
        assert!(
            names(&PREMIERE)
                .iter()
                .all(|(en, zh)| !en.is_empty() && !zh.is_empty())
        );
    }
}

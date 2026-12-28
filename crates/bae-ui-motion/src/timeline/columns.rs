//! Timeline columns, in AE's menu order. Headers, rows and drag handles use the same bounds.
use super::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
pub(crate) enum Column {
    Av,
    Label,
    Index,
    Name,
    Comment,
    Switches,
    Modes,
    Parent,
    Keys,
    RenderTime,
    In,
    Out,
    Duration,
    Stretch,
}

impl Column {
    pub(crate) const ALL: [Self; 14] = [
        Self::Av,
        Self::Label,
        Self::Index,
        Self::Name,
        Self::Comment,
        Self::Switches,
        Self::Modes,
        Self::Parent,
        Self::Keys,
        Self::RenderTime,
        Self::In,
        Self::Out,
        Self::Duration,
        Self::Stretch,
    ];
    fn spec(self) -> (&'static str, f32, f32) {
        match self {
            // AE 26's default widths (measured: edges at 68, 100, 133, 266,
            // 403 and 520 pt with the disclosure cell before Label).
            Self::Av => ("A/V Features", 63.0, 63.0),
            Self::Label => ("Label", 17.0, 17.0),
            Self::Index => ("#", 33.0, 22.0),
            Self::Name => ("Source Name", 133.0, 65.0),
            Self::Comment => ("Comment", 120.0, 46.0),
            Self::Switches => ("Switches", 8.0 * SW + 17.0, 8.0 * SW),
            Self::Modes => ("Modes", modes::MODES_W, modes::MODES_W),
            Self::Parent => ("Parent & Link", 117.0, 84.0),
            Self::Keys => ("Keys", 55.0, 45.0),
            Self::RenderTime => ("Render Time", 88.0, 55.0),
            Self::In => ("In", 84.0, 38.0),
            Self::Out => ("Out", 84.0, 38.0),
            Self::Duration => ("Duration", 84.0, 38.0),
            Self::Stretch => ("Stretch", 65.0, 40.0),
        }
    }
    pub(crate) fn title(self) -> &'static str {
        self.spec().0
    }
}

#[derive(Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Columns {
    pub(super) layer_names: bool,
    shown: [bool; Column::ALL.len()],
    widths: [f32; Column::ALL.len()],
    split: Option<f32>,
    offset: f32,
}

impl Default for Columns {
    fn default() -> Self {
        Self {
            layer_names: false,
            shown: Column::ALL.map(|c| {
                matches!(
                    c,
                    Column::Av
                        | Column::Label
                        | Column::Index
                        | Column::Name
                        | Column::Switches
                        | Column::Parent
                )
            }),
            widths: Column::ALL.map(|c| c.spec().1),
            split: None,
            offset: 0.0,
        }
    }
}

impl Columns {
    pub(super) fn load(state: &serde_json::Value) -> Self {
        if let Some(columns) = state.get("columns") {
            return serde_json::from_value(columns.clone()).unwrap_or_default();
        }
        let mut columns = Self::default();
        for (key, column) in [
            ("switches", Column::Switches),
            ("modes", Column::Modes),
            ("parent", Column::Parent),
        ] {
            if let Some(visible) = state[key].as_bool() {
                columns.shown[column as usize] = visible;
            }
        }
        columns
    }

    pub(crate) fn visible(&self, c: Column) -> bool {
        c == Column::Name || self.shown[c as usize]
    }
    pub(super) fn toggle(&mut self, c: Column) {
        if c != Column::Name {
            self.shown[c as usize] = !self.visible(c);
        }
    }
    /// A pane of the bottom-left buttons: all of `cols` shown, or all hidden
    /// when any of them is.
    pub(super) fn toggle_pane(&mut self, cols: &[Column]) {
        let show = !cols.iter().any(|c| self.visible(*c));
        for c in cols {
            if *c != Column::Name {
                self.shown[*c as usize] = show;
            }
        }
    }
    pub(super) fn toggle_switches_modes(&mut self) {
        let switches = self.visible(Column::Switches);
        let modes = self.visible(Column::Modes);
        self.shown[Column::Switches as usize] = !switches || modes;
        self.shown[Column::Modes as usize] = switches && !modes;
    }
    pub(super) fn layout(&mut self, ui: &Ui, full: Rect) -> Cols {
        let mut edges = [(0.0, 0.0); 14];
        let mut x = 5.0;
        for c in Column::ALL {
            if c == Column::Label {
                x += 15.0;
            } // The disclosure triangle always has its own cell.
            let width = if self.visible(c) {
                self.widths[c as usize].clamp(c.spec().2, 640.0)
            } else {
                0.0
            };
            edges[c as usize] = (x, width);
            x += width;
        }
        // AE leaves the outline 15 pt wider than its columns.
        x += 15.0;
        let bounds = (full.width() - 200.0).max(full.width() * 0.4);
        let min = 120.0_f32.min(bounds);
        let mut width = self.split.unwrap_or(x).clamp(min, bounds);
        let divider = Rect::from_min_max(
            pos2(full.left() + width, full.top()),
            pos2(full.left() + width + 4.0, full.bottom()),
        );
        let handle = ui
            .interact(divider, ui.id().with("outline_split"), Sense::drag())
            .labeled_value(
                egui::WidgetType::Slider,
                tr("Timeline Layer Pane Width"),
                &format!("{width:.0}"),
            )
            .on_hover_cursor(CursorIcon::ResizeHorizontal);
        if handle.dragged_by(egui::PointerButton::Primary) {
            width = (width + handle.drag_delta().x).clamp(min, bounds);
            self.split = Some(width);
        }
        let left = Rect::from_min_max(full.min, pos2(full.left() + width, full.bottom()));
        if ui.rect_contains_pointer(left) {
            self.offset -= ui.input(|i| i.smooth_scroll_delta.x);
        }
        self.offset = self.offset.clamp(0.0, (x - width).max(0.0));
        for edge in &mut edges {
            edge.0 -= self.offset;
        }
        Cols {
            edges,
            end: x - self.offset,
            viewport: width,
            content: x,
        }
    }

    pub(super) fn scrollbar(&mut self, ui: &Ui, foot: Rect, cols: &Cols) {
        if cols.content <= cols.viewport {
            return;
        }
        let track = Rect::from_min_max(
            pos2(foot.left() + 4.0, foot.bottom() - 7.0),
            pos2(foot.left() + cols.viewport - 4.0, foot.bottom() - 1.0),
        );
        let thumb_width = (track.width() * cols.viewport / cols.content)
            .max(16.0)
            .min(track.width());
        let travel = track.width() - thumb_width;
        if travel <= 0.0 {
            return;
        }
        let max_offset = cols.content - cols.viewport;
        let x = track.left() + travel * self.offset / max_offset;
        let thumb = Rect::from_min_size(pos2(x, track.top()), vec2(thumb_width, track.height()));
        let drag = ui
            .interact(
                thumb.expand2(vec2(0.0, 1.0)),
                ui.id().with("outline_scrollbar"),
                Sense::drag(),
            )
            .labeled_value(
                egui::WidgetType::ScrollBar,
                tr("Scroll Timeline Columns"),
                &format!("{:.0}", self.offset),
            );
        if drag.dragged_by(egui::PointerButton::Primary) {
            self.offset =
                (self.offset + drag.drag_delta().x * max_offset / travel).clamp(0.0, max_offset);
        }
        ui.painter().rect_filled(track, 2.0, color::SEPARATOR);
        ui.painter().rect_filled(thumb, 2.0, color::ICON_DIM);
    }

    pub(super) fn menu(&mut self, ui: &mut Ui) {
        crate::common::submenu(ui, tr("Columns"), &mut |ui| self.columns_list(ui));
    }

    /// The Columns submenu's lines, drawn: a checkbox per column.
    pub(super) fn columns_list(&mut self, ui: &mut Ui) {
        for c in Column::ALL {
            let mut on = self.visible(c);
            let response = ui.add_enabled(
                c != Column::Name,
                egui::Checkbox::new(&mut on, tr(c.title())),
            );
            if response.changed() {
                self.toggle(c);
                ui.close();
            }
        }
    }

    /// The Columns submenu as system menu lines (tagged with the column).
    pub(super) fn columns_lines(&self) -> Vec<bae_ui::native_menu::Item> {
        use bae_ui::native_menu::Item;
        Column::ALL
            .into_iter()
            .map(|c| {
                Item::tagged(tr(c.title()), c != Column::Name, (c as usize).to_string())
                    .checked(self.visible(c))
            })
            .collect()
    }

    /// The column titles' right-click menu: Hide This (`target`, the column
    /// right-clicked), Rename This… and the Columns submenu.
    pub(super) fn header_menu_lines(
        &self,
        target: Option<Column>,
    ) -> Vec<bae_ui::native_menu::Item> {
        use bae_ui::native_menu::Item;
        vec![
            Item::tagged(
                tr("Hide This"),
                target.is_some_and(|c| c != Column::Name),
                "hide",
            ),
            Item::tagged(tr("Rename This..."), false, "rename"),
            Item::Separator,
            Item::Submenu {
                label: tr("Columns").to_owned(),
                enabled: true,
                items: self.columns_lines(),
            },
        ]
    }

    /// The column titles' right-click menu in an open popup: drawn, or (a
    /// small floating panel window it does not fit in) a system menu.
    pub(super) fn header_menu(&mut self, ui: &mut Ui, target: Option<Column>) {
        use bae_ui::native_menu::{Outcome, instead_of_popup};
        let at = super::menus::menu_at(ui);
        let lines = || self.header_menu_lines(target);
        match instead_of_popup(ui, ui.id(), at, lines) {
            Outcome::Draw => {}
            Outcome::Waiting => return,
            Outcome::Dismissed => {
                ui.close();
                return;
            }
            Outcome::Chosen(chosen) => {
                ui.close();
                match chosen.tag.as_deref() {
                    Some("hide") => {
                        if let Some(c) = target {
                            self.toggle(c);
                        }
                    }
                    Some(i) => {
                        if let Some(c) = i
                            .parse::<usize>()
                            .ok()
                            .and_then(|i| Column::ALL.into_iter().find(|c| *c as usize == i))
                        {
                            self.toggle(c);
                        }
                    }
                    None => {}
                }
                return;
            }
        }
        if ui
            .add_enabled(
                target.is_some_and(|c| c != Column::Name),
                egui::Button::new(tr("Hide This")),
            )
            .clicked()
        {
            if let Some(c) = target {
                self.toggle(c);
            }
            ui.close();
        }
        ui.add_enabled(false, egui::Button::new(tr("Rename This...")));
        ui.separator();
        self.menu(ui);
    }

    pub(super) fn header_controls(&mut self, ui: &Ui, row: Rect, cols: &Cols) {
        let outline = Rect::from_min_max(row.min, pos2(row.left() + cols.end, row.bottom()));
        let header = ui
            .interact(outline, ui.id().with("timeline_columns"), Sense::click())
            .labeled(egui::WidgetType::Button, tr("Timeline Columns"));
        let on = header
            .ctx
            .input(|i| i.pointer.interact_pos())
            .map(|p| p.x - row.left());
        if header.clicked()
            && on.is_some_and(|x| cols.x(Column::Name) <= x && x < cols.right(Column::Name))
        {
            self.layer_names = !self.layer_names;
        }
        if header.secondary_clicked() {
            ui.data_mut(|d| {
                d.insert_temp(
                    header.id.with("target"),
                    on.and_then(|x| {
                        Column::ALL
                            .into_iter()
                            .find(|&c| cols.x(c) <= x && x < cols.right(c))
                    }),
                )
            });
        }
        let target = ui.data(|d| {
            d.get_temp::<Option<Column>>(header.id.with("target"))
                .flatten()
        });
        crate::common::context_menu(&header, &mut |ui| self.header_menu(ui, target));
        for c in Column::ALL.into_iter().filter(|&c| cols.visible(c)) {
            let x = row.left() + cols.right(c);
            // AE 26: a short 3 pt gray bar after each title (Name's switch
            // boxes start 6 pt after its bar).
            let bar = if c == Column::Name { x - 3.0 } else { x };
            ui.painter().rect_filled(
                Rect::from_min_max(
                    pos2(bar, row.top() + 4.0),
                    pos2(bar + 3.0, row.bottom() - 3.0),
                ),
                0.0,
                color::ROW,
            );
            let handle = Rect::from_center_size(pos2(x, row.center().y), vec2(6.0, row.height()));
            let resp = ui
                .interact(
                    handle,
                    ui.id().with(("column_width", c as usize)),
                    Sense::drag(),
                )
                .labeled_value(
                    egui::WidgetType::Slider,
                    &bae_ui::a11y::context(&[tr("Column Width"), tr(c.spec().0)]),
                    &format!("{:.0}", cols.width(c)),
                )
                .on_hover_cursor(CursorIcon::ResizeHorizontal);
            if resp.dragged_by(egui::PointerButton::Primary) {
                let width = (cols.width(c) + resp.drag_delta().x).clamp(c.spec().2, 640.0);
                self.widths[c as usize] = width;
            }
        }
    }
}

#[cfg_attr(test, derive(Clone))]
pub(crate) struct Cols {
    edges: [(f32, f32); 14],
    pub(super) end: f32,
    pub(super) viewport: f32,
    content: f32,
}
impl Cols {
    pub(super) fn x(&self, c: Column) -> f32 {
        self.edges[c as usize].0
    }
    pub(super) fn width(&self, c: Column) -> f32 {
        self.edges[c as usize].1
    }
    pub(super) fn right(&self, c: Column) -> f32 {
        self.x(c) + self.width(c)
    }
    pub(super) fn visible(&self, c: Column) -> bool {
        self.width(c) > 0.0
    }
    pub(super) fn on_screen(&self, c: Column) -> bool {
        self.visible(c) && self.x(c) < self.viewport && self.right(c) > 0.0
    }
    pub(super) fn cell(&self, c: Column, row: Rect) -> Rect {
        Rect::from_x_y_ranges(
            row.left() + self.x(c)..=row.left() + self.right(c),
            row.y_range(),
        )
    }
    /// The In / Out / Duration / Stretch cells. Returns the action an Alt-
    /// (move) or Cmd/Ctrl-click (stretch) on the In or Out number asks for.
    pub(super) fn extra_cells(
        &self,
        ui: &Ui,
        stage: &Stage,
        info: &CompInfo,
        layer: &PrimPath,
        row: Rect,
    ) -> Option<&'static str> {
        let times = [Column::In, Column::Out, Column::Duration, Column::Stretch];
        if !times.iter().any(|&c| self.visible(c)) {
            return None;
        }
        let mut clicked = None;
        let timing = query::layer_timing(stage, layer);
        let first = timing.in_point.min(timing.out_point);
        let end = timing.in_point.max(timing.out_point);
        for c in times.into_iter().filter(|&c| self.visible(c)) {
            let text = match c {
                Column::In => common::timecode(info, first),
                Column::Out => common::timecode(info, (end - info.frame_duration()).max(first)),
                Column::Duration => common::duration_code(info, end - first),
                Column::Stretch => format!("{:.1}%", timing.stretch),
                _ => unreachable!(),
            };
            widgets::clipped_text(
                ui.painter(),
                pos2(row.left() + self.x(c) + 3.0, row.center().y),
                &text,
                theme::small(),
                color::TEXT,
                self.width(c) - 6.0,
            );
            if matches!(c, Column::In | Column::Out) {
                let cell = self.cell(c, row);
                let name = query::display_name_of(stage, layer);
                let column = tr(if c == Column::In { "In" } else { "Out" });
                let resp = ui
                    .interact(cell, ui.id().with((layer, c as u8)), Sense::click())
                    .labeled_value(
                        egui::WidgetType::Button,
                        &bae_ui::a11y::context(&[&name, column]),
                        &text,
                    );
                let mods = ui.input(|i| i.modifiers);
                if resp.clicked() && (mods.alt || mods.command) {
                    use crate::actions::ids;
                    clicked = Some(match (c, mods.command) {
                        (Column::In, false) => ids::MOVE_IN,
                        (Column::In, true) => ids::STRETCH_IN,
                        (_, false) => ids::MOVE_OUT,
                        (_, true) => ids::STRETCH_OUT,
                    });
                }
            }
        }
        clicked
    }
}

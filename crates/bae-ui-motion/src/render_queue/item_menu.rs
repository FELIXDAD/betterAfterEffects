//! Render-item commands.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ItemAction {
    Duplicate,
    DuplicateWithName,
    AddOutput,
    Reveal,
    /// Reveal the rendered file in Explorer / Finder.
    RevealOutput,
    RenderAgain,
    Remove,
}

impl ItemAction {
    pub const ALL: [(Self, &'static str); 7] = [
        (Self::Duplicate, "Duplicate (Render Item)"),
        (Self::DuplicateWithName, "Duplicate With File Name"),
        (Self::AddOutput, "Add Output Module"),
        (Self::Reveal, "Reveal Composition in Project"),
        (Self::RevealOutput, ""),
        (Self::RenderAgain, "Render Again"),
        (Self::Remove, "Remove"),
    ];

    /// The app action for the actions other panels handle.
    pub fn action_id(self) -> &'static str {
        match self {
            Self::Duplicate | Self::DuplicateWithName => crate::actions::ids::DUPLICATE,
            Self::AddOutput => "motion.comp.add_output_module",
            Self::Reveal => "motion.layer.reveal_composition_in_project",
            Self::RevealOutput | Self::RenderAgain | Self::Remove => "",
        }
    }

    pub(super) fn enabled(self, rendering: bool, has_comp: bool) -> bool {
        match self {
            Self::Reveal => has_comp,
            _ => !rendering,
        }
    }

    /// The item's right-click menu: AE 26's four items (#591's tester data);
    /// a rendered item adds revealing its file, Render Again and Remove.
    /// Delete removes the selected items (AE).
    pub fn menu(ui: &mut egui::Ui, rendered: bool, enabled: impl Fn(Self) -> bool) -> Option<Self> {
        let mut chosen = None;
        for (action, title) in Self::ALL {
            if action == Self::RevealOutput {
                if !rendered {
                    break;
                }
                ui.separator();
            }
            let title = if action == Self::RevealOutput {
                reveal_label()
            } else {
                title
            };
            if ui
                .add_enabled(
                    enabled(action),
                    egui::Button::new(tr(title).trim_end_matches(" (Render Item)")),
                )
                .clicked()
            {
                chosen = Some(action);
                ui.close();
            }
        }
        chosen
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn render_item_and_log_labels_and_availability() {
        bae_ui::i18n::register(crate::catalog::menu_zh());
        bae_ui::i18n::register(super::super::ZH);
        let zh = |key| bae_ui::i18n::translation(key).unwrap();
        assert_eq!(
            ItemAction::ALL[..4]
                .iter()
                .map(|&(a, key)| (zh(key), a.enabled(false, true), a.enabled(true, false)))
                .collect::<Vec<_>>(),
            [
                ("复制", true, false),
                ("与文件名一起复制", true, false),
                ("添加输出模块", true, false),
                ("在项目中显示合成", true, false)
            ]
        );
        assert_eq!(
            ItemAction::ALL[5..]
                .iter()
                .map(|&(_, key)| zh(key))
                .collect::<Vec<_>>(),
            ["重新渲染", "移除"]
        );
        assert!(ItemAction::Reveal.enabled(true, true));
        assert_eq!(
            LogMode::ALL.map(|(mode, key)| (zh(key), mode == LogMode::default())),
            [
                ("仅错误", true),
                ("增加设置", false),
                ("增加每帧信息", false)
            ]
        );
    }
}

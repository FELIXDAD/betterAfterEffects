//! The menus a page gives its panel: the flyout menu (`setPanelFlyoutMenu`,
//! shown in the panel's ☰ menu) and the context menu (`setContextMenu`,
//! `setContextMenuByJSON`, shown on right-click), in CEP's XML or JSON.

use serde_json::Value;

/// One menu item; `---` is a separator.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuItem {
    pub id: Option<String>,
    pub label: String,
    pub enabled: bool,
    /// Shows a check mark when [`Self::checked`].
    pub checkable: bool,
    pub checked: bool,
    pub children: Vec<MenuItem>,
}

impl MenuItem {
    pub fn is_separator(&self) -> bool {
        self.label == "---"
    }

    /// What a flyout click reports as `menuId`: the item's `Id`, else its
    /// label.
    pub fn flyout_id(&self) -> &str {
        self.id.as_deref().unwrap_or(&self.label)
    }
}

/// `<Menu><MenuItem Id Label Enabled Checkable Checked>…</Menu>`. A
/// `Checkable` attribute decides the check mark; without one, an item with a
/// `Checked` attribute has it (flyout menus).
pub fn parse_xml(text: &str) -> Result<Vec<MenuItem>, roxmltree::Error> {
    fn items(node: roxmltree::Node<'_, '_>) -> Vec<MenuItem> {
        node.children()
            .filter(|n| n.has_tag_name("MenuItem"))
            .map(|n| {
                let flag = |name: &str| n.attribute(name).map(|v| v.eq_ignore_ascii_case("true"));
                MenuItem {
                    id: n.attribute("Id").map(str::to_owned),
                    label: n.attribute("Label").unwrap_or_default().to_owned(),
                    enabled: flag("Enabled").unwrap_or(true),
                    checkable: flag("Checkable").unwrap_or(n.attribute("Checked").is_some()),
                    checked: flag("Checked").unwrap_or(false),
                    children: items(n),
                }
            })
            .collect()
    }
    Ok(items(roxmltree::Document::parse(text)?.root_element()))
}

/// `{"menu": [{"id", "label", "enabled", "checkable", "checked", "menu"}]}`.
pub fn parse_json(text: &str) -> Result<Vec<MenuItem>, serde_json::Error> {
    fn items(list: Option<&Value>) -> Vec<MenuItem> {
        list.and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|v| {
                let flag = |name: &str| v.get(name).and_then(Value::as_bool);
                MenuItem {
                    id: v.get("id").and_then(Value::as_str).map(str::to_owned),
                    label: v
                        .get("label")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                    enabled: flag("enabled").unwrap_or(true),
                    checkable: flag("checkable").unwrap_or(false),
                    checked: flag("checked").unwrap_or(false),
                    children: items(v.get("menu")),
                }
            })
            .collect()
    }
    let menu: Value = serde_json::from_str(text)?;
    Ok(items(menu.get("menu")))
}

/// Sets `enabled` and `checked` of the items `matches` picks
/// (`updatePanelMenuItem` by label, `updateContextMenuItem` by id).
pub fn update(
    items: &mut [MenuItem],
    matches: &impl Fn(&MenuItem) -> bool,
    enabled: bool,
    checked: bool,
) {
    for item in items {
        if matches(item) {
            item.enabled = enabled;
            item.checked = checked;
        }
        update(&mut item.children, matches, enabled, checked);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xml_and_json_menus() {
        let mut flyout = parse_xml(
            r#"<Menu>
              <MenuItem Id="one" Label="First" Enabled="true" Checked="false"/>
              <MenuItem Label="Sub"><MenuItem Label="Deep" Enabled="false" Checked="true"/></MenuItem>
              <MenuItem Label="---" />
              <MenuItem Label="Plain"/>
            </Menu>"#,
        )
        .unwrap();
        assert_eq!(flyout.len(), 4);
        assert_eq!(flyout[0].flyout_id(), "one");
        assert!(flyout[0].checkable && !flyout[0].checked);
        let deep = &flyout[1].children[0];
        assert!(!deep.enabled && deep.checked && deep.flyout_id() == "Deep");
        assert!(flyout[2].is_separator());
        assert!(!flyout[3].checkable && flyout[3].enabled);
        update(&mut flyout, &|i| i.label == "Deep", true, false);
        assert!(flyout[1].children[0].enabled && !flyout[1].children[0].checked);

        let context = parse_json(
            r#"{"menu":[{"id":"a","label":"A","checkable":true,"checked":true},
                {"label":"---"},{"id":"b","label":"B","enabled":false,"menu":[{"id":"c","label":"C"}]}]}"#,
        )
        .unwrap();
        assert!(context[0].checkable && context[0].checked);
        assert!(context[1].is_separator());
        assert_eq!(context[2].children[0].id.as_deref(), Some("c"));
        assert!(!context[2].enabled);
        assert!(parse_xml("<Menu>").is_err() && parse_json("{").is_err());
    }
}

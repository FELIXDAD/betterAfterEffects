//! AE's menu command numbers, as scripts use them (`app.findMenuCommandId`,
//! `app.executeCommand`).

/// The number `app.findMenuCommandId` gives for `item` (0: none).
pub fn script_id(item: &crate::Item) -> u32 {
    if item.action == "app.settings" {
        const PAGES: &[(&str, u32)] = include!(concat!(env!("OUT_DIR"), "/settings_ids.rs"));
        return PAGES
            .iter()
            .find(|(name, _)| *name == item.title)
            .map_or(0, |(_, id)| *id);
    }
    let native = item.ae;
    const IDS: &[(u32, u32)] = include!(concat!(env!("OUT_DIR"), "/script_ids.rs"));
    IDS.binary_search_by_key(&native, |&(key, _)| key)
        .map_or(0, |index| IDS[index].1)
}

/// The item `app.executeCommand(id)` runs.
pub fn menu_command(id: u64) -> Option<crate::Item> {
    // AE 26 executes both IDs for Scripting & Expressions. Menu lookup
    // returns 3216, even when a script invokes the page via 3131.
    let command = if id == 3131 { 3216 } else { id };
    menu_item(&|item| u64::from(script_id(item)) == command)
}

/// The first item scripts can run that `check` accepts, in AE's order.
pub fn menu_item(check: &impl Fn(&crate::Item) -> bool) -> Option<crate::Item> {
    fn visit(nodes: &[crate::Node], check: &impl Fn(&crate::Item) -> bool) -> Option<crate::Item> {
        for node in nodes {
            match node {
                crate::Node::Item(i) if script_id(i) != 0 && i.platform.current() && check(i) => {
                    return Some(*i);
                }
                crate::Node::Submenu(s) if s.platform.current() => {
                    if let Some(i) = visit(s.children, check) {
                        return Some(i);
                    }
                }
                _ => {}
            }
        }
        None
    }
    crate::menus()
        .iter()
        .find_map(|(_, nodes)| visit(nodes, check))
        .or_else(|| {
            cfg!(target_os = "macos")
                .then(|| visit(crate::mac_app_menu(), check))
                .flatten()
        })
}

#[test]
fn script_commands_open_the_named_preference_page() {
    for id in [3131, 3216] {
        let item = menu_command(id).unwrap();
        assert_eq!(item.action, "app.settings");
        assert_eq!(item.params, r#"{"page":"scripting_expressions"}"#);
        assert_eq!(script_id(&item), 3216);
    }
    assert_eq!(
        menu_command(3203).unwrap().params,
        r#"{"page":"composition"}"#
    );
    assert!(menu_command(0).is_none());
}

// Included only in the isolated registry test, in ui_text's module.
#[test]
fn tiny_registry() {
    use serde_json::{Value, json};
    let assembled = assemble();
    let app = &assembled.app;
    let mut groups = BTreeMap::<&str, BTreeMap<String, Value>>::new();
    let mut add = |group, key, value| {
        let old = groups.entry(group).or_default().insert(key, value);
        assert!(old.is_none(), "duplicate entry in {group}");
    };
    let commands = app.get_registry::<dyn bae_model::DynCommand>().unwrap();
    let all = bae_agent::agent_registry(commands.snapshot().iter().map(|e| e.item().clone()));
    for info in all.infos() {
        add("commands", info.id.clone(), json!(info));
    }
    // Includes the selection and branch tools hidden by standalone stdio.
    for tool in bae_agent::tools::catalog(&all, bae_agent::Permission::AnyLayer) {
        add(
            "mcp.catalog",
            tool.name,
            json!({
                "id": tool.id, "title": tool.title, "description": tool.description,
                "input": tool.input_schema.as_ref(), "read_only": tool.read_only,
            }),
        );
    }
    for (name, title) in names(&assembled) {
        add("labels", name, json!(title));
    }
    for (en, zh) in i18n::all_pairs() {
        add("translations", en.to_owned(), json!(zh));
    }
    for e in app
        .get_registry::<MenuItemSpec>()
        .unwrap()
        .snapshot()
        .iter()
    {
        let m = e.item();
        let levels: Vec<_> = m
            .levels
            .iter()
            .map(|p| (p.group, p.order, p.sorted, p.collate.is_some()))
            .collect();
        add(
            "menus",
            e.id().to_string(),
            json!({
                "path": m.path, "title": m.title, "zh": m.title_zh,
                "action": m.action, "params": m.params, "workspace": m.workspace,
                "group": m.group, "order": m.order, "levels": levels,
                "mnemonic": m.mnemonic, "placeholder": m.is_placeholder,
                "checkable": m.is_checkable(), "handler": m.handler_needed, "edits": m.edits,
            }),
        );
    }
    for e in app.get_registry::<Keymap>().unwrap().snapshot().iter() {
        for (i, binding) in e.item().bindings.iter().enumerate() {
            add("shortcuts", format!("map/{}[{i}]", e.id()), json!(binding));
        }
    }
    for e in app
        .get_registry::<bae_ui::KeymapBindings>()
        .unwrap()
        .snapshot()
        .iter()
    {
        let map = e.item();
        for (i, binding) in map.bindings.iter().enumerate() {
            add(
                "shortcuts",
                format!("extension/{}[{i}]", e.id()),
                json!([map.keymap, map.workspace, binding]),
            );
        }
    }
    for e in app
        .get_registry::<bae_model::EffectDef>()
        .unwrap()
        .snapshot()
        .iter()
    {
        let def = e.item();
        add("effects", e.id().to_string(), json!(def));
        for (i, p) in def.params.iter().enumerate() {
            add("parameters", format!("{}[{i}]", e.id()), json!(p));
        }
    }
    for (i, f) in bae_media::MediaFormats::builtin().iter().enumerate() {
        add(
            "import",
            f.id().to_owned(),
            json!([i, f.extensions(), f.is_image(), f.priority()]),
        );
    }
    for (i, f) in bae_media::MediaEncoders::builtin().iter().enumerate() {
        add("export", f.id().to_owned(), json!([i, f.priority()]));
    }
    let path = std::env::var_os("TINY_REGISTRY").unwrap();
    std::fs::write(path, serde_json::to_vec(&groups).unwrap()).unwrap();
}

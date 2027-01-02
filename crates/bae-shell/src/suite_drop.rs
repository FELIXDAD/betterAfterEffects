//! Decode files off the UI thread, then hand the whole drop to one model command.
use bae_app::Resources;
use bae_ui::{Actions, Invocation, action::ids::NOTICE, suite::Prepare, tr};
use serde_json::{Value, json};
use std::path::PathBuf;

type Reader = fn(&Resources, PathBuf) -> Prepare;

fn footage(path: PathBuf) -> Result<Value, String> {
    let mut found = bae_import::probe_selected(
        std::slice::from_ref(&path),
        &Default::default(),
        bae_media::SequenceMode::Single,
    );
    bae_import::settle_unlabeled(None, bae_import::UnlabeledAlpha::Straight, &mut found);
    found
        .files
        .into_iter()
        .next()
        .map(|file| json!({"footage":file}))
        .ok_or_else(|| found.failed.join(", "))
}

pub fn prepare_drop(
    resources: &Resources,
    files: Vec<PathBuf>,
    mut params: Value,
    photo: Reader,
    drawing: Reader,
) {
    let Some(actions) = resources.get::<Actions>().cloned() else {
        return;
    };
    let jobs: Vec<Prepare> = files
        .into_iter()
        .map(|path| -> Prepare {
            if bae_import::is_photoshop(&path) {
                return photo(resources, path);
            }
            if path
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("svg"))
            {
                return drawing(resources, path);
            }
            if path
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("ai"))
            {
                let job = drawing(resources, path.clone());
                return Box::new(move || job().or_else(|_| footage(path)));
            }
            Box::new(move || footage(path))
        })
        .collect();
    let send = actions.clone();
    let result = std::thread::Builder::new()
        .name("suite file drop".into())
        .spawn(move || {
            let mut sources = Vec::new();
            for job in jobs {
                match job() {
                    Ok(source) => sources.push(source),
                    Err(message) => {
                        let text = tr("Not imported: {names}").replace("{names}", &message);
                        send.send(Invocation::with_params(NOTICE, json!({"text":text})));
                    }
                }
            }
            if !sources.is_empty() {
                params["sources"] = Value::Array(sources);
                send.send(Invocation::with_params("suite.place", params));
            }
        });
    if let Err(e) = result {
        actions.send(Invocation::with_params(
            NOTICE,
            json!({"text":e.to_string()}),
        ));
    }
}

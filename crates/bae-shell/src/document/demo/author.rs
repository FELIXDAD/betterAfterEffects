//! Build the supplied projects using the editor's command registry.
use super::super::{Invocation, Outcome};
use super::Document;
use anyhow::Result;
use bae_model::Time;
use serde_json::{Value as Json, json};

pub(super) fn float(v: f64) -> Json {
    json!({"type":"float","value":v})
}
pub(super) fn vec3(v: [f64; 3]) -> Json {
    json!({"type":"vec3","value":v})
}
pub(super) fn text(v: &str) -> Json {
    json!({"type":"string","value":v})
}
pub(super) fn time(t: f64) -> Time {
    Time::from_seconds(t)
}
pub(super) struct Builder<'a>(pub(super) &'a mut Document);
impl Builder<'_> {
    pub(super) fn run(&mut self, id: &str, mut params: Json) -> Result<Json> {
        // Keep the machine's login and local Undo history out of the template.
        params[bae_model::BY_ITSELF] = true.into();
        let (status, result) = self.0.run_with_output(&Invocation::with_params(id, params));
        match status {
            Outcome::Changed | Outcome::Unchanged => Ok(result),
            _ => anyhow::bail!("Walkthrough: {id} failed: {status:?}"),
        }
    }
    pub(super) fn set(&mut self, path: &Json, attr: &str, value: Json) -> Result<()> {
        self.run("attr.set", json!({"path":path,"attr":attr,"value":value}))?;
        Ok(())
    }
}

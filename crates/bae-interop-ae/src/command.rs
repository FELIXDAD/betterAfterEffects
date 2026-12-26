//! `ae.import`: the import as a bae-model command, so File ▸ Import, scripts
//! and agents (MCP) run it as one undo step.

use std::path::Path;
use std::sync::Arc;

use bae_model::effect::EffectDef;
use bae_model::{Command, CommandError, CommandRegistry, Op, Transaction};
use schemars::JsonSchema;
use serde::Deserialize;

use crate::import::{ImportOptions, plan_import};
use crate::report::ImportReport;

/// Effect definitions by matchName, shared with the app's effect registry.
pub type Effects = Arc<dyn Fn(&str) -> Option<EffectDef> + Send + Sync>;

/// Registers the AE interchange commands; `effects` finds BAE's effect
/// definitions (unknown effects import as placeholders).
pub fn register_commands(r: &mut CommandRegistry, effects: Effects) -> Result<(), CommandError> {
    r.register(ImportAe::new(effects))
}

/// `ae.import`.
pub struct ImportAe {
    effects: Effects,
}

impl ImportAe {
    pub fn new(effects: Effects) -> Self {
        ImportAe { effects }
    }
}

#[derive(Deserialize, JsonSchema)]
pub struct ImportAeParams {
    /// An After Effects project (`.aep`, read directly: comps, layers and
    /// their transforms so far) or the interchange file
    /// `bridges/ae/bae-export.jsx` wrote in After Effects
    /// (`<project>.bae-interchange.json`, everything it exports).
    pub file: String,
    #[serde(flatten)]
    pub options: ImportOptions,
}

impl Command for ImportAe {
    type Params = ImportAeParams;
    type Output = ImportReport;
    const ID: &'static str = "ae.import";
    const FILESYSTEM: bool = true;
    const TITLE: &'static str = "Import AE Project";
    const DESCRIPTION: &'static str = "Import an After Effects project exported with the BAE export script (bridges/ae/bae-export.jsx): comps, layers, keyframes with their eases, expressions, masks, shapes, text and animators, effects, markers and footage (relinked from the file's manifest), all in a new project folder named after the AE project. Into a project with nothing in it yet the AE project's settings come too (color depth, working space and gamma, expression engine, time display); one that has something keeps its own, and those that differ are listed. Returns what was imported and everything that did not map (effects BAE does not have stay as placeholders).";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<ImportReport, CommandError> {
        let path = Path::new(&p.file);
        let doc = crate::read_project(path)?;
        let effects = self.effects.clone();
        let lookup = move |m: &str| effects(m);
        let plan = plan_import(&doc, path, tx.stage(), &lookup, &p.options)?;
        tx.apply(Op::RestorePrim {
            path: plan.folder.clone(),
            tree: plan.tree,
            index: None,
        })?;
        crate::import::set_project(tx, plan.settings, plan.definitions)?;
        Ok(plan.report)
    }
}

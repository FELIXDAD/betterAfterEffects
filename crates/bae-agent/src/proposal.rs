//! Reviewing agent proposals (ARCHITECTURE §4.3, §10).
//!
//! An agent writes into its proposal sublayer `agent/<name>`. The user (Agent panel,
//! workstream 11) accepts or rejects the whole layer, one prim, or one attribute:
//!
//! - `proposal.accept` moves the opinions into a target sublayer (default `root`).
//!   An attribute someone changed after the agent proposed it keeps their value:
//!   the proposed opinion is set aside ([`bae_model::proposal_meta`]) and
//!   listed, and `proposal.use_proposed` writes it after all.
//! - `proposal.reject` deletes them from the proposal layer.
//!
//! Both are ordinary undoable commands. [`proposals`] lists what each agent layer
//! changes, for the review UI.

use bae_model::commands::move_opinions;
use bae_model::proposal_meta::{self, COVER, KEPT, Kept};
use bae_model::{
    Command, CommandError, CommandRegistry, EditNote, ModelError, Op, PrimPath, Specifier, Stage,
    SublayerId, Transaction,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Register `proposal.accept`, `proposal.reject` and `proposal.use_proposed`.
pub fn register(r: &mut CommandRegistry) {
    for res in [
        r.register(AcceptProposal),
        r.register(RejectProposal),
        r.register(UseProposed),
    ] {
        res.expect("proposal command IDs are unique");
    }
}

/// Whether a sublayer is an agent proposal layer (`agent/…`).
pub fn is_proposal_layer(id: &SublayerId) -> bool {
    id.as_str().starts_with("agent/")
}

fn proposal_layer<'s>(
    stage: &'s Stage,
    id: &SublayerId,
) -> Result<&'s bae_model::Sublayer, CommandError> {
    if !is_proposal_layer(id) {
        return Err(CommandError::Failed(format!(
            "{id} is not an agent proposal sublayer (agent/<name>)"
        )));
    }
    stage
        .sublayer(id)
        .ok_or_else(|| ModelError::UnknownSublayer(id.clone()).into())
}

/// Whether `layer` says anything at one of `paths`. Specs left empty while
/// others were here ([`Transaction::prune_empty_specs`]) do not.
fn proposes(stage: &Stage, layer: &bae_model::Sublayer, paths: &[PrimPath]) -> bool {
    let says = |path| layer.spec(path).is_some_and(|s| !s.says_nothing());
    match stage.others_may_write() {
        true => paths.iter().any(says),
        false => !paths.is_empty(),
    }
}

/// Deletes from `proposal` what an earlier decision left empty since others
/// were here: whoever was writing there then has long finished.
fn prune_left(
    tx: &mut Transaction<'_>,
    proposal: &SublayerId,
    paths: &[PrimPath],
) -> Result<(), CommandError> {
    if tx.stage().others_may_write() {
        for path in paths.iter().rev() {
            tx.prune_empty_spec(proposal, path)?;
        }
    }
    Ok(())
}

/// Deletes what `proposal` says about `path` and below. While others are here
/// the prims it only has opinions on stay, empty: their agent may be writing
/// under them at this moment.
fn delete_opinions(
    tx: &mut Transaction<'_>,
    proposal: &SublayerId,
    path: &PrimPath,
) -> Result<(), CommandError> {
    let layer = tx.stage().sublayer(proposal);
    let Some(spec) = layer.and_then(|l| l.spec(path)) else {
        return Ok(());
    };
    let path = path.clone();
    if spec.specifier == Specifier::Def || !tx.stage().others_may_write() {
        tx.apply_to(proposal, Op::DeletePrim { path })?;
        return Ok(());
    }
    let attrs: Vec<String> = spec.attrs.keys().map(|n| n.to_string()).collect();
    let (typed, refers) = (spec.prim_type.is_some(), !spec.references.is_empty());
    let children = layer.map(|l| l.children(&path)).unwrap_or_default();
    for attr in attrs {
        let (path, spec) = (path.clone(), None);
        tx.apply_to(proposal, Op::SetAttr { path, attr, spec })?;
    }
    if typed {
        let (path, prim_type) = (path.clone(), None);
        tx.apply_to(proposal, Op::SetPrimType { path, prim_type })?;
    }
    if refers {
        let references = Vec::new();
        tx.apply_to(proposal, Op::SetReferences { path, references })?;
    }
    for child in children {
        delete_opinions(tx, proposal, &child)?;
    }
    Ok(())
}

pub struct AcceptProposal;

#[derive(Deserialize, JsonSchema)]
pub struct AcceptProposalParams {
    /// Proposal sublayer, e.g. agent/claude-code.
    pub sublayer: SublayerId,
    /// Sublayer the accepted opinions are written into. Default: root.
    #[serde(default)]
    pub into: Option<SublayerId>,
    /// Accept only this prim and its descendants. Omitted accepts everything.
    #[serde(default)]
    pub path: Option<PrimPath>,
    /// With `path`: accept only this attribute of that prim.
    #[serde(default)]
    pub attr: Option<String>,
}

/// Output of the proposal commands.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct ProposalOutput {
    /// Prims whose opinions were accepted or rejected.
    pub prims: Vec<PrimPath>,
    /// Accept: attributes someone changed after the agent proposed them. Their
    /// value stays; the proposed one is set aside (`proposal.use_proposed`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kept: Vec<KeptAttr>,
}

/// An attribute whose proposed opinion accept set aside.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct KeptAttr {
    pub path: PrimPath,
    pub attr: String,
}

/// Whether someone changed `path`.`attr` under `proposal` after the agent
/// proposed it: what the proposal covers now differs from its fingerprint.
/// Without a fingerprint (a proposal made before BAE recorded them) any
/// value of someone's there counts as changed.
fn changed_since_proposed(
    stage: &Stage,
    proposal: &SublayerId,
    path: &PrimPath,
    attr: &str,
) -> bool {
    let now = proposal_meta::covered(stage, proposal, path, attr);
    match stage
        .sublayer(proposal)
        .and_then(|l| l.meta(&proposal_meta::key(COVER, path, attr)))
    {
        Some(fingerprint) => fingerprint != proposal_meta::fingerprint(now),
        None => now.is_some_and(|s| !s.is_empty()),
    }
}

/// Moves `proposal`'s opinion on `path`.`attr` aside (out of the stage).
fn set_aside(
    tx: &mut Transaction<'_>,
    proposal: &SublayerId,
    into: &SublayerId,
    path: &PrimPath,
    attr: &str,
) -> Result<(), CommandError> {
    let Some(spec) = tx
        .stage()
        .sublayer(proposal)
        .and_then(|l| l.attr(path, attr))
        .cloned()
    else {
        return Ok(());
    };
    let kept = Kept {
        into: into.clone(),
        spec,
    };
    tx.apply_to(
        proposal,
        Op::SetMeta {
            key: proposal_meta::key(KEPT, path, attr),
            value: Some(kept.to_json()),
        },
    )?;
    tx.apply_to(
        proposal,
        Op::SetAttr {
            path: path.clone(),
            attr: attr.to_owned(),
            spec: None,
        },
    )?;
    tx.prune_empty_specs(proposal, path)?;
    tx.note(EditNote::Kept {
        path: path.clone(),
        attr: attr.to_owned(),
        proposal: proposal.clone(),
    });
    Ok(())
}

/// Removes `proposal`'s metadata entries under `prefix` about `path` (and
/// below; all when `None`), or just `attr` of it.
fn forget(
    tx: &mut Transaction<'_>,
    proposal: &SublayerId,
    prefix: &str,
    path: Option<&PrimPath>,
    attr: Option<&str>,
) -> Result<(), CommandError> {
    let Some(layer) = tx.stage().sublayer(proposal) else {
        return Ok(());
    };
    let keys: Vec<String> = proposal_meta::entries_under(layer, prefix, path)
        .into_iter()
        .filter(|(_, p, a)| attr.is_none_or(|attr| Some(p) == path && a == attr))
        .map(|(k, _, _)| k)
        .collect();
    for key in keys {
        tx.apply_to(proposal, Op::SetMeta { key, value: None })?;
    }
    Ok(())
}

impl Command for AcceptProposal {
    type Params = AcceptProposalParams;
    type Output = ProposalOutput;
    const ID: &'static str = "proposal.accept";
    const TITLE: &'static str = "Accept Proposal";
    const DESCRIPTION: &'static str = "Accept an agent's proposed changes: move them from its proposal sublayer (agent/<name>) into another sublayer (default root). Accepts everything, one prim subtree, or one attribute.";

    fn run(
        &self,
        tx: &mut Transaction<'_>,
        p: Self::Params,
    ) -> Result<ProposalOutput, CommandError> {
        let into = p.into.unwrap_or_else(SublayerId::root);
        if into == p.sublayer {
            return Err(CommandError::Failed(
                "cannot accept a proposal into itself".into(),
            ));
        }
        tx.stage()
            .sublayer(&into)
            .ok_or_else(|| ModelError::UnknownSublayer(into.clone()))?;
        let layer = proposal_layer(tx.stage(), &p.sublayer)?;
        if p.attr.is_some() && p.path.is_none() {
            return Err(CommandError::Failed("`attr` needs `path`".into()));
        }
        if let (Some(path), Some(attr)) = (&p.path, &p.attr) {
            if layer.attr(path, attr).is_none() {
                return Err(CommandError::Failed(format!(
                    "{} has no proposed value for {path} {attr}",
                    p.sublayer
                )));
            }
            let mut kept = Vec::new();
            if changed_since_proposed(tx.stage(), &p.sublayer, path, attr) {
                set_aside(tx, &p.sublayer, &into, path, attr)?;
                kept.push(KeptAttr {
                    path: path.clone(),
                    attr: attr.clone(),
                });
            } else {
                move_opinions(tx, path, Some(attr), &p.sublayer, &into, true)?;
            }
            forget(tx, &p.sublayer, COVER, Some(path), Some(attr))?;
            return Ok(ProposalOutput {
                prims: vec![path.clone()],
                kept,
            });
        }
        let paths = layer.ordered_paths(p.path.as_ref());
        if !proposes(tx.stage(), layer, &paths) {
            return Err(CommandError::Failed(format!(
                "{} proposes nothing there",
                p.sublayer
            )));
        }
        let changed: Vec<KeptAttr> = paths
            .iter()
            .filter_map(|path| Some((path, layer.spec(path)?)))
            .flat_map(|(path, spec)| {
                spec.attrs.keys().map(move |attr| KeptAttr {
                    path: path.clone(),
                    attr: attr.to_string(),
                })
            })
            .filter(|k| changed_since_proposed(tx.stage(), &p.sublayer, &k.path, &k.attr))
            .collect();
        for k in &changed {
            set_aside(tx, &p.sublayer, &into, &k.path, &k.attr)?;
        }
        forget(tx, &p.sublayer, COVER, p.path.as_ref(), None)?;
        prune_left(tx, &p.sublayer, &paths)?;
        for path in &paths {
            // An earlier move may have pruned now-empty specs below it.
            if tx
                .stage()
                .sublayer(&p.sublayer)
                .is_some_and(|l| l.has_spec(path))
            {
                move_opinions(tx, path, None, &p.sublayer, &into, true)?;
            }
        }
        Ok(ProposalOutput {
            prims: paths,
            kept: changed,
        })
    }
}

pub struct RejectProposal;

#[derive(Deserialize, JsonSchema)]
pub struct RejectProposalParams {
    /// Proposal sublayer, e.g. agent/claude-code.
    pub sublayer: SublayerId,
    /// Reject only this prim and its descendants. Omitted rejects everything.
    #[serde(default)]
    pub path: Option<PrimPath>,
    /// With `path`: reject only this attribute of that prim.
    #[serde(default)]
    pub attr: Option<String>,
}

impl Command for RejectProposal {
    type Params = RejectProposalParams;
    type Output = ProposalOutput;
    const ID: &'static str = "proposal.reject";
    const TITLE: &'static str = "Reject Proposal";
    const DESCRIPTION: &'static str = "Reject an agent's proposed changes: delete them from its proposal sublayer (agent/<name>). Rejects everything, one prim subtree, or one attribute.";

    fn run(
        &self,
        tx: &mut Transaction<'_>,
        p: Self::Params,
    ) -> Result<ProposalOutput, CommandError> {
        let layer = proposal_layer(tx.stage(), &p.sublayer)?;
        // Prims the proposal made: once rejected they are gone, and so must
        // be what people's edits left on them in other sublayers (a user who
        // edited a proposed layer took those attributes over into theirs).
        let made: Vec<PrimPath> = match (&p.path, &p.attr) {
            (_, Some(_)) => Vec::new(),
            (scope, None) => layer
                .ordered_paths(scope.as_ref())
                .into_iter()
                .filter(|path| {
                    layer
                        .spec(path)
                        .is_some_and(|s| s.specifier == Specifier::Def)
                })
                .collect(),
        };
        let out = reject(tx, &p)?;
        remove_left_overrides(tx, &p.sublayer, &made)?;
        for prefix in [COVER, KEPT] {
            forget(tx, &p.sublayer, prefix, p.path.as_ref(), p.attr.as_deref())?;
        }
        Ok(out)
    }
}

/// Removes from people's sublayers the overrides of `made` prims (and below)
/// that no longer exist, with the empty `over` ancestors they leave. Other
/// agents' proposals are theirs to clean.
fn remove_left_overrides(
    tx: &mut Transaction<'_>,
    proposal: &SublayerId,
    made: &[PrimPath],
) -> Result<(), CommandError> {
    for path in made {
        // A made prim inside another made prim goes with it.
        if made.iter().any(|m| m != path && m.is_prefix_of(path)) || tx.stage().has_prim(path) {
            continue;
        }
        let holders: Vec<SublayerId> = tx
            .stage()
            .layer_stack()
            .iter()
            .filter(|id| *id != proposal && !id.is_agent_proposal() && tx.may_write(id))
            .filter(|id| {
                tx.stage()
                    .sublayer(id)
                    .is_some_and(|l| l.spec(path).is_some_and(|s| s.specifier == Specifier::Over))
            })
            .cloned()
            .collect();
        for id in holders {
            tx.apply_to(&id, Op::DeletePrim { path: path.clone() })?;
            if let Some(parent) = path.parent() {
                tx.prune_empty_specs(&id, &parent)?;
            }
        }
    }
    Ok(())
}

fn reject(
    tx: &mut Transaction<'_>,
    p: &RejectProposalParams,
) -> Result<ProposalOutput, CommandError> {
    {
        let layer = proposal_layer(tx.stage(), &p.sublayer)?;
        match (&p.path, &p.attr) {
            (None, Some(_)) => Err(CommandError::Failed("`attr` needs `path`".into())),
            (Some(path), Some(attr)) => {
                if layer.attr(path, attr).is_none() {
                    // Only a set-aside value: rejecting drops it (the caller does).
                    if layer.meta(&proposal_meta::key(KEPT, path, attr)).is_some() {
                        return Ok(ProposalOutput {
                            prims: Vec::new(),
                            kept: Vec::new(),
                        });
                    }
                    return Err(CommandError::Failed(format!(
                        "{} has no proposed value for {path} {attr}",
                        p.sublayer
                    )));
                }
                tx.apply_to(
                    &p.sublayer,
                    Op::SetAttr {
                        path: path.clone(),
                        attr: attr.clone(),
                        spec: None,
                    },
                )?;
                Ok(ProposalOutput {
                    prims: vec![path.clone()],
                    kept: Vec::new(),
                })
            }
            (Some(path), None) => {
                let prims = layer.ordered_paths(Some(path));
                if !proposes(tx.stage(), layer, &prims) {
                    if !proposal_meta::entries_under(layer, KEPT, Some(path)).is_empty() {
                        return Ok(ProposalOutput {
                            prims: Vec::new(),
                            kept: Vec::new(),
                        });
                    }
                    return Err(CommandError::Failed(format!(
                        "{} proposes nothing at {path}",
                        p.sublayer
                    )));
                }
                prune_left(tx, &p.sublayer, &prims)?;
                delete_opinions(tx, &p.sublayer, path)?;
                Ok(ProposalOutput {
                    prims,
                    kept: Vec::new(),
                })
            }
            (None, None) => {
                let prims = layer.ordered_paths(None);
                let tops = layer.children(&PrimPath::root());
                prune_left(tx, &p.sublayer, &prims)?;
                for top in tops {
                    delete_opinions(tx, &p.sublayer, &top)?;
                }
                Ok(ProposalOutput {
                    prims,
                    kept: Vec::new(),
                })
            }
        }
    }
}

pub struct UseProposed;

#[derive(Deserialize, JsonSchema)]
pub struct UseProposedParams {
    /// Proposal sublayer, e.g. agent/claude-code.
    pub sublayer: SublayerId,
    pub path: PrimPath,
    pub attr: String,
}

impl Command for UseProposed {
    type Params = UseProposedParams;
    type Output = ProposalOutput;
    const ID: &'static str = "proposal.use_proposed";
    const TITLE: &'static str = "Use Proposed Value";
    const DESCRIPTION: &'static str = "For an attribute whose proposed value proposal.accept set aside (someone changed it after the agent proposed it): write the proposed value after all, into the sublayer the proposal was accepted into.";

    fn run(
        &self,
        tx: &mut Transaction<'_>,
        p: Self::Params,
    ) -> Result<ProposalOutput, CommandError> {
        let key = proposal_meta::key(KEPT, &p.path, &p.attr);
        let kept = proposal_layer(tx.stage(), &p.sublayer)?
            .meta(&key)
            .and_then(Kept::from_json)
            .ok_or_else(|| {
                CommandError::Failed(format!(
                    "{} has no set-aside value for {} {}",
                    p.sublayer, p.path, p.attr
                ))
            })?;
        if !tx.stage().has_prim(&p.path) {
            return Err(ModelError::NoSuchPrim(p.path).into());
        }
        tx.stage()
            .sublayer(&kept.into)
            .ok_or_else(|| ModelError::UnknownSublayer(kept.into.clone()))?;
        tx.ensure_spec_in(&kept.into, &p.path)?;
        tx.apply_to(
            &kept.into,
            Op::SetAttr {
                path: p.path.clone(),
                attr: p.attr,
                spec: Some(kept.spec),
            },
        )?;
        tx.apply_to(&p.sublayer, Op::SetMeta { key, value: None })?;
        Ok(ProposalOutput {
            prims: vec![p.path],
            kept: Vec::new(),
        })
    }
}

/// One prim an agent layer has opinions about.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ProposedPrim {
    pub path: PrimPath,
    /// The agent created the prim (`def`) rather than overriding an existing one.
    pub created: bool,
    /// Attributes with proposed opinions.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attrs: Vec<String>,
    /// Type or references changed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub structure: bool,
}

/// What one proposal sublayer changes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ProposalSummary {
    pub sublayer: SublayerId,
    /// Agent name (`agent/<name>` → `<name>`, nested layers keep the rest).
    pub agent: String,
    /// Prims with opinions, parents first. Pure `over` specs that only hold children
    /// are left out.
    pub prims: Vec<ProposedPrim>,
    /// Proposed values accept set aside because someone changed the attribute
    /// after the agent proposed it (`proposal.use_proposed` writes one).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kept: Vec<KeptAttr>,
}

impl ProposalSummary {
    pub fn is_empty(&self) -> bool {
        self.prims.is_empty() && self.kept.is_empty()
    }
}

/// Summarize one proposal sublayer.
pub fn summarize(stage: &Stage, id: &SublayerId) -> Option<ProposalSummary> {
    let layer = stage.sublayer(id)?;
    let prims = layer
        .ordered_paths(None)
        .into_iter()
        .filter_map(|path| {
            let spec = layer.spec(&path)?;
            let created = spec.specifier == Specifier::Def;
            let structure = spec.prim_type.is_some() || !spec.references.is_empty();
            let attrs: Vec<String> = spec.attrs.keys().map(|n| n.to_string()).collect();
            (created || structure || !attrs.is_empty()).then_some(ProposedPrim {
                path,
                created,
                attrs,
                structure,
            })
        })
        .collect();
    let kept = proposal_meta::entries_under(layer, KEPT, None)
        .into_iter()
        .map(|(_, path, attr)| KeptAttr { path, attr })
        .collect();
    Some(ProposalSummary {
        sublayer: id.clone(),
        agent: id.as_str().trim_start_matches("agent/").to_owned(),
        prims,
        kept,
    })
}

/// Every proposal sublayer in the stack, strongest first.
pub fn proposals(stage: &Stage) -> Vec<ProposalSummary> {
    stage
        .layer_stack()
        .iter()
        .filter(|id| is_proposal_layer(id))
        .filter_map(|id| summarize(stage, id))
        .collect()
}

#[cfg(test)]
mod tests {
    use bae_model::{AuthorId, Value};
    use serde_json::json;

    use super::*;
    use crate::Workspace;

    fn setup() -> (Workspace, AuthorId) {
        let mut ws = Workspace::new(bae_model::Project::new());
        let user = AuthorId::new("user:felix").unwrap();
        let stage = &mut ws.project.stage;
        let reg = &ws.registry;
        reg.execute(
            stage,
            &user,
            "prim.create",
            json!({"path": "/comp", "prim_type": "Comp"}),
        )
        .unwrap();
        reg.execute(
            stage,
            &user,
            "sublayer.create",
            json!({"id": "agent/claude"}),
        )
        .unwrap();
        reg.execute(
            stage,
            &user,
            "sublayer.set_edit_target",
            json!({"id": "agent/claude"}),
        )
        .unwrap();
        reg.execute(
            stage,
            &user,
            "prim.create",
            json!({"path": "/comp/title", "prim_type": "Layer"}),
        )
        .unwrap();
        for (attr, v) in [("opacity", 50.0), ("rotation", 10.0)] {
            reg.execute(
                stage,
                &user,
                "attr.set",
                json!({"path": "/comp", "attr": attr, "value": {"type": "float", "value": v}}),
            )
            .unwrap();
        }
        stage.set_edit_target(&SublayerId::root()).unwrap();
        (ws, user)
    }

    fn agent() -> SublayerId {
        SublayerId::new("agent/claude").unwrap()
    }

    #[test]
    fn summary_lists_created_and_overridden_prims() {
        let (ws, _) = setup();
        let all = proposals(&ws.project.stage);
        assert_eq!(all.len(), 1);
        let s = &all[0];
        assert_eq!(s.agent, "claude");
        let comp = &s.prims[0];
        assert_eq!(comp.path.as_str(), "/comp");
        assert!(!comp.created);
        assert_eq!(comp.attrs, vec!["opacity", "rotation"]);
        assert!(s.prims[1].created);
    }

    #[test]
    fn accept_one_attribute_then_reject_the_rest() {
        let (mut ws, user) = setup();
        let stage = &mut ws.project.stage;
        let reg = &ws.registry;
        reg.execute(
            stage,
            &user,
            "proposal.accept",
            json!({"sublayer": "agent/claude", "path": "/comp", "attr": "opacity"}),
        )
        .unwrap();
        let comp = PrimPath::new("/comp").unwrap();
        assert_eq!(
            stage.prim(&comp).unwrap().attr_source("opacity"),
            Some(&SublayerId::root())
        );
        assert_eq!(
            stage.prim(&comp).unwrap().value("opacity"),
            Some(&Value::Float(50.0))
        );
        reg.execute(
            stage,
            &user,
            "proposal.reject",
            json!({"sublayer": "agent/claude"}),
        )
        .unwrap();
        assert!(stage.sublayer(&agent()).unwrap().is_empty());
        assert!(stage.prim(&comp).unwrap().attr("rotation").is_none());
        assert!(!stage.has_prim(&PrimPath::new("/comp/title").unwrap()));
        // Undo brings the proposal back.
        stage.undo(&user).unwrap();
        assert!(stage.has_prim(&PrimPath::new("/comp/title").unwrap()));
    }

    #[test]
    fn accept_everything() {
        let (mut ws, user) = setup();
        let stage = &mut ws.project.stage;
        ws.registry
            .execute(
                stage,
                &user,
                "proposal.accept",
                json!({"sublayer": "agent/claude"}),
            )
            .unwrap();
        assert!(proposals(stage)[0].is_empty());
        let root = stage.sublayer(&SublayerId::root()).unwrap();
        assert!(root.has_spec(&PrimPath::new("/comp/title").unwrap()));
        assert!(
            root.attr(&PrimPath::new("/comp").unwrap(), "rotation")
                .is_some()
        );
    }

    #[test]
    fn rejects_non_proposal_layers() {
        let (mut ws, user) = setup();
        let err = ws
            .registry
            .execute(
                &mut ws.project.stage,
                &user,
                "proposal.reject",
                json!({"sublayer": "root"}),
            )
            .unwrap_err();
        assert!(err.to_string().contains("not an agent proposal"), "{err}");
    }

    /// The user edits what the agent proposed (in root): it is theirs, and
    /// neither accepting nor rejecting the proposal puts the agent's value back.
    #[test]
    fn a_taken_over_value_survives_accept_and_reject() {
        for verb in ["proposal.accept", "proposal.reject"] {
            let (mut ws, user) = setup();
            let reg = &ws.registry;
            let stage = &mut ws.project.stage;
            let out = reg
                .execute(
                    stage,
                    &user,
                    "attr.set",
                    json!({"path": "/comp", "attr": "opacity", "value": {"type": "float", "value": 75.0}}),
                )
                .unwrap();
            assert_eq!(out.event.notes.len(), 1, "{:?}", out.event.notes);
            let comp = PrimPath::new("/comp").unwrap();
            assert!(
                stage
                    .sublayer(&agent())
                    .unwrap()
                    .attr(&comp, "opacity")
                    .is_none()
            );
            reg.execute(stage, &user, verb, json!({"sublayer": "agent/claude"}))
                .unwrap();
            let view = stage.prim(&comp).unwrap();
            assert_eq!(view.value("opacity"), Some(&Value::Float(75.0)), "{verb}");
            let rotation = view.value("rotation").cloned();
            if verb == "proposal.accept" {
                assert_eq!(rotation, Some(Value::Float(10.0)));
            } else {
                assert_eq!(rotation, None);
            }
        }
    }

    /// The agent made a layer; the user edited it (taking that attribute
    /// over into root); rejecting the proposal removes the layer and what the
    /// user's edit left on it. Undo brings both back.
    #[test]
    fn rejecting_a_made_layer_removes_what_the_user_left_on_it() {
        let (mut ws, user) = setup();
        let reg = &ws.registry;
        let stage = &mut ws.project.stage;
        let title = PrimPath::new("/comp/title").unwrap();
        stage.set_edit_target(&agent()).unwrap();
        reg.execute(
            stage,
            &AuthorId::new("agent:claude").unwrap(),
            "attr.set",
            json!({"path": "/comp/title", "attr": "opacity", "value": {"type": "float", "value": 50.0}}),
        )
        .unwrap();
        stage.set_edit_target(&SublayerId::root()).unwrap();
        reg.execute(
            stage,
            &user,
            "attr.set",
            json!({"path": "/comp/title", "attr": "opacity", "value": {"type": "float", "value": 80.0}}),
        )
        .unwrap();
        let root = SublayerId::root();
        assert!(stage.sublayer(&root).unwrap().has_spec(&title));
        assert_eq!(
            stage.prim(&title).unwrap().value("opacity"),
            Some(&Value::Float(80.0))
        );
        reg.execute(
            stage,
            &user,
            "proposal.reject",
            json!({"sublayer": "agent/claude"}),
        )
        .unwrap();
        assert!(!stage.has_prim(&title));
        assert!(
            !stage.sublayer(&root).unwrap().has_spec(&title),
            "no override left"
        );
        assert!(
            stage
                .sublayer(&root)
                .unwrap()
                .has_spec(&PrimPath::new("/comp").unwrap())
        );
        stage.undo(&user).unwrap();
        assert!(stage.has_prim(&title));
        assert_eq!(
            stage.prim(&title).unwrap().value("opacity"),
            Some(&Value::Float(80.0))
        );
    }

    /// The user's comp has opacity 100 and rotation 0 in root; the agent
    /// (as itself) makes a layer in it and proposes opacity 50, rotation 10.
    fn fingerprinted() -> (Workspace, AuthorId, AuthorId) {
        let mut ws = Workspace::new(bae_model::Project::new());
        let user = AuthorId::new("user:felix").unwrap();
        let claude = AuthorId::new("agent:claude").unwrap();
        let stage = &mut ws.project.stage;
        let reg = &ws.registry;
        let set = |stage: &mut Stage, who: &AuthorId, attr: &str, v: f64| {
            reg.execute(
                stage,
                who,
                "attr.set",
                json!({"path": "/comp", "attr": attr, "value": {"type": "float", "value": v}}),
            )
            .unwrap();
        };
        reg.execute(
            stage,
            &user,
            "prim.create",
            json!({"path": "/comp", "prim_type": "Comp"}),
        )
        .unwrap();
        set(stage, &user, "opacity", 100.0);
        set(stage, &user, "rotation", 0.0);
        stage.create_sublayer(agent(), 0).unwrap();
        stage.set_edit_target(&agent()).unwrap();
        reg.execute(
            stage,
            &claude,
            "prim.create",
            json!({"path": "/comp/title", "prim_type": "Layer"}),
        )
        .unwrap();
        set(stage, &claude, "opacity", 50.0);
        set(stage, &claude, "rotation", 10.0);
        stage.set_edit_target(&SublayerId::root()).unwrap();
        (ws, user, claude)
    }

    /// Someone's edit that does not take the proposal over: a colleague's
    /// synced change, or one made while the proposal was out of view.
    fn root_opacity(stage: &mut Stage, value: f64) {
        stage
            .apply_edits(
                &AuthorId::new("user:colleague").unwrap(),
                "set",
                vec![bae_model::Edit::new(
                    SublayerId::root(),
                    Op::SetValue {
                        path: PrimPath::new("/comp").unwrap(),
                        attr: "opacity".into(),
                        value: Some(Value::Float(value)),
                    },
                )],
            )
            .unwrap();
    }

    fn comp_value(stage: &Stage, attr: &str) -> Option<Value> {
        stage
            .prim(&PrimPath::new("/comp").unwrap())
            .unwrap()
            .value(attr)
            .cloned()
    }

    fn meta_keys(stage: &Stage) -> Vec<String> {
        stage
            .sublayer(&agent())
            .unwrap()
            .meta_with_prefix("")
            .map(|(k, _)| k.to_owned())
            .collect()
    }

    /// The agent's first edit of an attribute records what it covers (a
    /// layer it made covers nothing); an untouched value is accepted as
    /// before and the fingerprints go.
    #[test]
    fn an_untouched_value_is_accepted_and_the_fingerprints_go() {
        let (mut ws, user, _) = fingerprinted();
        let stage = &mut ws.project.stage;
        assert_eq!(
            meta_keys(stage),
            ["cover opacity /comp", "cover rotation /comp"]
        );
        let out = ws
            .registry
            .execute(
                stage,
                &user,
                "proposal.accept",
                json!({"sublayer": "agent/claude"}),
            )
            .unwrap();
        assert!(out.event.notes.is_empty(), "{:?}", out.event.notes);
        assert_eq!(comp_value(stage, "opacity"), Some(Value::Float(50.0)));
        assert_eq!(comp_value(stage, "rotation"), Some(Value::Float(10.0)));
        assert!(meta_keys(stage).is_empty());
        assert!(proposals(stage).iter().all(ProposalSummary::is_empty));
    }

    /// A person moves or renames what an agent proposed changes to: the
    /// proposal goes along, and accepting it does the same as before.
    #[test]
    fn a_proposal_follows_what_is_moved() {
        for untouched in [true, false] {
            let (mut ws, user, _) = fingerprinted();
            let stage = &mut ws.project.stage;
            let before = stage.flatten();
            let mut run = |id: &str, p| ws.registry.execute(stage, &user, id, p).unwrap();
            run(
                "prim.create",
                json!({"path": "/folder", "prim_type": "Folder"}),
            );
            run("prim.move", json!({"from": "/comp", "to": "/folder/moved"}));
            let keys = [
                "cover opacity /folder/moved",
                "cover rotation /folder/moved",
            ];
            assert_eq!(meta_keys(stage), keys);
            stage.undo(&user).unwrap();
            stage.undo(&user).unwrap();
            assert_eq!(stage.flatten(), before);
            assert_eq!(
                meta_keys(stage),
                ["cover opacity /comp", "cover rotation /comp"]
            );
            stage.redo(&user).unwrap();
            stage.redo(&user).unwrap();
            assert_eq!(meta_keys(stage), keys);

            let path = PrimPath::new("/folder/moved").unwrap();
            if !untouched {
                let op = Op::SetValue {
                    path: path.clone(),
                    attr: "opacity".into(),
                    value: Some(Value::Float(80.0)),
                };
                stage
                    .apply_edits(
                        &AuthorId::new("user:colleague").unwrap(),
                        "set",
                        vec![bae_model::Edit::new(SublayerId::root(), op)],
                    )
                    .unwrap();
            }
            let accept = json!({"sublayer": "agent/claude"});
            (ws.registry)
                .execute(stage, &user, "proposal.accept", accept)
                .unwrap();
            let value = |attr: &str| stage.prim(&path).unwrap().value(attr).cloned();
            let opacity = if untouched { 50.0 } else { 80.0 };
            assert_eq!(value("opacity"), Some(Value::Float(opacity)));
            assert_eq!(value("rotation"), Some(Value::Float(10.0)));
        }
    }

    /// Someone changed the value after the agent proposed: accepting keeps
    /// theirs and sets the proposed one aside, listed until the user picks it
    /// or keeps the current one. Each step undoes.
    #[test]
    fn a_value_changed_after_the_proposal_is_kept() {
        let (mut ws, user, _) = fingerprinted();
        let reg = &ws.registry;
        let stage = &mut ws.project.stage;
        root_opacity(stage, 80.0);
        // The proposal still shows on top.
        assert_eq!(comp_value(stage, "opacity"), Some(Value::Float(50.0)));
        let out = reg
            .execute(
                stage,
                &user,
                "proposal.accept",
                json!({"sublayer": "agent/claude"}),
            )
            .unwrap();
        assert!(
            matches!(&out.event.notes[..], [EditNote::Kept { attr, .. }] if attr == "opacity"),
            "{:?}",
            out.event.notes
        );
        assert_eq!(comp_value(stage, "opacity"), Some(Value::Float(80.0)));
        // The rest was accepted.
        assert_eq!(comp_value(stage, "rotation"), Some(Value::Float(10.0)));
        assert!(stage.has_prim(&PrimPath::new("/comp/title").unwrap()));
        let summary = summarize(stage, &agent()).unwrap();
        assert!(summary.prims.is_empty());
        assert_eq!(
            summary.kept,
            [KeptAttr {
                path: PrimPath::new("/comp").unwrap(),
                attr: "opacity".into()
            }]
        );
        assert_eq!(meta_keys(stage), ["kept opacity /comp"]);

        let pick = json!({"sublayer": "agent/claude", "path": "/comp", "attr": "opacity"});
        reg.execute(stage, &user, "proposal.use_proposed", pick.clone())
            .unwrap();
        assert_eq!(comp_value(stage, "opacity"), Some(Value::Float(50.0)));
        assert!(meta_keys(stage).is_empty());
        assert!(summarize(stage, &agent()).unwrap().is_empty());

        stage.undo(&user).unwrap();
        assert_eq!(comp_value(stage, "opacity"), Some(Value::Float(80.0)));
        assert_eq!(summarize(stage, &agent()).unwrap().kept.len(), 1);
        // Keeping the current value drops the proposed one.
        reg.execute(stage, &user, "proposal.reject", pick).unwrap();
        assert_eq!(comp_value(stage, "opacity"), Some(Value::Float(80.0)));
        assert!(meta_keys(stage).is_empty());

        // Undoing the accept brings the proposal and its fingerprints back.
        stage.undo(&user).unwrap();
        stage.undo(&user).unwrap();
        assert_eq!(comp_value(stage, "opacity"), Some(Value::Float(50.0)));
        assert_eq!(
            meta_keys(stage),
            ["cover opacity /comp", "cover rotation /comp"]
        );
        assert_eq!(summarize(stage, &agent()).unwrap().prims.len(), 2);
    }

    /// Accepting the one attribute: the same check.
    #[test]
    fn accepting_one_changed_attribute_keeps_it() {
        let (mut ws, user, _) = fingerprinted();
        let stage = &mut ws.project.stage;
        root_opacity(stage, 80.0);
        let out = ws
            .registry
            .execute(
                stage,
                &user,
                "proposal.accept",
                json!({"sublayer": "agent/claude", "path": "/comp", "attr": "opacity"}),
            )
            .unwrap();
        let out: ProposalOutput = serde_json::from_value(out.output).unwrap();
        assert_eq!(out.kept.len(), 1);
        assert_eq!(comp_value(stage, "opacity"), Some(Value::Float(80.0)));
        // Rotation is still up for review, with its fingerprint.
        assert_eq!(
            meta_keys(stage),
            ["cover rotation /comp", "kept opacity /comp"]
        );
    }

    /// A proposal from before fingerprints: whatever someone's value is
    /// there stays; what the agent made is accepted.
    #[test]
    fn a_proposal_without_fingerprints_keeps_what_is_there() {
        let (mut ws, user, _) = fingerprinted();
        let stage = &mut ws.project.stage;
        let old: Vec<bae_model::Edit> = meta_keys(stage)
            .into_iter()
            .map(|key| bae_model::Edit::new(agent(), Op::SetMeta { key, value: None }))
            .collect();
        stage.apply_edits(&AuthorId::system(), "old", old).unwrap();
        ws.registry
            .execute(
                stage,
                &user,
                "proposal.accept",
                json!({"sublayer": "agent/claude"}),
            )
            .unwrap();
        assert_eq!(comp_value(stage, "opacity"), Some(Value::Float(100.0)));
        assert_eq!(comp_value(stage, "rotation"), Some(Value::Float(0.0)));
        assert!(stage.has_prim(&PrimPath::new("/comp/title").unwrap()));
        assert_eq!(summarize(stage, &agent()).unwrap().kept.len(), 2);
    }

    /// Rejecting drops fingerprints and set-aside values with the opinions.
    #[test]
    fn rejecting_clears_the_proposals_metadata() {
        let (mut ws, user, _) = fingerprinted();
        let reg = &ws.registry;
        let stage = &mut ws.project.stage;
        root_opacity(stage, 80.0);
        reg.execute(
            stage,
            &user,
            "proposal.accept",
            json!({"sublayer": "agent/claude", "path": "/comp", "attr": "opacity"}),
        )
        .unwrap();
        assert_eq!(meta_keys(stage).len(), 2);
        reg.execute(
            stage,
            &user,
            "proposal.reject",
            json!({"sublayer": "agent/claude"}),
        )
        .unwrap();
        assert!(meta_keys(stage).is_empty());
        assert!(summarize(stage, &agent()).unwrap().is_empty());
    }

    /// Fingerprints are bookkeeping: nothing that shows the project sees
    /// them, and undoing the agent's edit takes its fingerprint back.
    #[test]
    fn fingerprints_are_not_part_of_the_project_people_see() {
        let (mut ws, _, claude) = fingerprinted();
        let stage = &mut ws.project.stage;
        let comp = PrimPath::new("/comp").unwrap();
        let shown = [
            serde_json::to_string(&proposals(stage)).unwrap(),
            serde_json::to_string(&stage.prim(&comp).unwrap().attr_names()).unwrap(),
            bae_model::project::export_flattened_json(stage).to_string(),
            bae_model::project::export_sublayer_json(stage, &agent())
                .unwrap()
                .to_string(),
            bae_model::project::export_prim_json(stage, &comp)
                .unwrap()
                .to_string(),
        ];
        for text in shown {
            assert!(!text.contains("cover"), "{text}");
        }
        stage.undo(&claude).unwrap();
        assert_eq!(meta_keys(stage), ["cover opacity /comp"]);
    }

    /// A user's take-over moves the attribute out of the proposal and its
    /// fingerprint with it.
    #[test]
    fn taking_over_drops_the_fingerprint() {
        let (mut ws, user, _) = fingerprinted();
        let stage = &mut ws.project.stage;
        let out = ws
            .registry
            .execute(
                stage,
                &user,
                "attr.set",
                json!({"path": "/comp", "attr": "opacity", "value": {"type": "float", "value": 75.0}}),
            )
            .unwrap();
        assert!(matches!(&out.event.notes[..], [EditNote::TakenOver { .. }]));
        assert_eq!(meta_keys(stage), ["cover rotation /comp"]);
        stage.undo(&user).unwrap();
        assert_eq!(
            meta_keys(stage),
            ["cover opacity /comp", "cover rotation /comp"]
        );
    }
}

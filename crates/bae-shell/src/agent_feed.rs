//! Feeds `bae-ui`'s agent panels from `bae-agent`: the audit log of tool calls and
//! the proposal sublayers of the open stage.
//!
//! The shell inserts one `Arc<AuditLog>` resource; the in-app MCP endpoint
//! (`agent_host`) records into the same log, and its state heads the Agent panel.

use std::sync::Arc;

use bae_agent::{AuditLog, AuditOutcome};
use bae_model::{EditNote, PrimPath, Stage, SublayerId};
use bae_ui::agent::{AgentActivity, AgentFeed, Kept, Proposal, ProposedPrim, TakenOver};
use bae_ui::craft::{Crafts, name_of};
use std::sync::Mutex;

/// The proposal attributes the user took over this session by editing them
/// (`EditNote::TakenOver`), for the Proposals panel. An app resource the
/// shell records into after each command.
#[derive(Default)]
pub struct TakeOvers(Mutex<Vec<(SublayerId, PrimPath, String)>>);

impl TakeOvers {
    /// Keeps the take-overs among `notes`.
    pub fn record(&self, notes: &[EditNote]) {
        let mut all = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for note in notes {
            if let EditNote::TakenOver {
                path,
                attr,
                proposal,
            } = note
            {
                let item = (proposal.clone(), path.clone(), attr.clone());
                if !all.contains(&item) {
                    all.push(item);
                }
            }
        }
    }

    /// Those of `proposal` still taken over: not back in it (an undo puts
    /// them back) and on a prim that still exists.
    fn of(&self, crafts: &Crafts, stage: &Stage, proposal: &SublayerId) -> Vec<TakenOver> {
        let layer = stage.sublayer(proposal);
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .filter(|(id, path, attr)| {
                id == proposal
                    && stage.has_prim(path)
                    && layer.is_some_and(|l| l.attr(path, attr).is_none())
            })
            .map(|(_, path, attr)| TakenOver {
                path: path.to_string(),
                label: name_of(crafts, stage, path, attr).1,
            })
            .collect()
    }
}

/// `AgentFeed` over `bae-agent`.
pub struct BaeAgentFeed {
    audit: Arc<AuditLog>,
    service: Option<Arc<crate::agent_host::AgentService>>,
    taken: Arc<TakeOvers>,
    /// They know what properties are called.
    crafts: Arc<Crafts>,
}

impl BaeAgentFeed {
    pub fn new(audit: Arc<AuditLog>) -> Self {
        BaeAgentFeed {
            audit,
            service: None,
            taken: Arc::default(),
            crafts: Arc::new(Crafts::new()),
        }
    }

    pub fn with_crafts(mut self, crafts: Arc<Crafts>) -> Self {
        self.crafts = crafts;
        self
    }

    /// Show the take-overs recorded in `taken` with their proposals.
    pub fn with_take_overs(mut self, taken: Arc<TakeOvers>) -> Self {
        self.taken = taken;
        self
    }

    /// Show the endpoint's state (port, connected clients) in the Agent panel.
    pub fn with_endpoint(mut self, service: Arc<crate::agent_host::AgentService>) -> Self {
        self.service = Some(service);
        self
    }
}

impl AgentFeed for BaeAgentFeed {
    fn activity_since(&self, after: u64) -> Vec<AgentActivity> {
        self.audit
            .entries_since(after)
            .into_iter()
            .map(|e| AgentActivity {
                seq: e.seq,
                unix_ms: e.unix_ms,
                agent: e.agent,
                tool: e.tool,
                error: match e.outcome {
                    AuditOutcome::Ok => None,
                    AuditOutcome::Error { message } | AuditOutcome::Denied { message } => {
                        Some(message)
                    }
                },
                changes: e.changes,
                duration_us: e.duration_us,
            })
            .collect()
    }

    fn endpoint(&self) -> Option<bae_ui::agent::EndpointStatus> {
        self.service.as_ref().map(|s| s.status())
    }

    fn proposals(&self, stage: &Stage) -> Vec<Proposal> {
        bae_agent::proposal::proposals(stage)
            .into_iter()
            .map(|p| Proposal {
                taken_over: self.taken.of(&self.crafts, stage, &p.sublayer),
                kept: p
                    .kept
                    .into_iter()
                    .map(|k| Kept {
                        label: name_of(&self.crafts, stage, &k.path, &k.attr).1,
                        path: k.path.to_string(),
                        attr: k.attr,
                    })
                    .collect(),
                sublayer: p.sublayer.to_string(),
                agent: p.agent,
                prims: p
                    .prims
                    .into_iter()
                    .map(|prim| ProposedPrim {
                        path: prim.path.to_string(),
                        created: prim.created,
                        attrs: prim.attrs,
                    })
                    .collect(),
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bae_model::{AuthorId, CommandRegistry, SublayerId};

    #[test]
    fn proposals_and_activity_are_mapped() {
        let mut stage = Stage::new();
        let mut registry = CommandRegistry::with_builtins();
        bae_agent::register_commands(&mut registry);
        let agent = AuthorId::new("agent:claude").unwrap();
        let layer = SublayerId::new("agent/claude").unwrap();
        stage.create_sublayer(layer.clone(), 0).unwrap();
        stage.set_edit_target(&layer).unwrap();
        registry
            .execute(
                &mut stage,
                &agent,
                "prim.create",
                serde_json::json!({ "path": "/Comp1", "prim_type": "Comp" }),
            )
            .unwrap();
        let feed = BaeAgentFeed::new(Arc::new(AuditLog::new()));
        let proposals = feed.proposals(&stage);
        assert_eq!(proposals.len(), 1);
        assert_eq!(proposals[0].agent, "claude");
        assert_eq!(proposals[0].prims[0].path, "/Comp1");
        assert!(proposals[0].prims[0].created);
        assert!(feed.activity_since(0).is_empty());
    }
}

//! Branches and merging (`docs/spec/sync.md` §5.7).

mod common;

use bae_model::loro::VersionVector;
use bae_model::{
    AuthorId, Keyframe, Op, PrimPath, PrimType, Specifier, Stage, Sublayer, SublayerId, Time, Value,
};
use bae_sync::history::diff;
use bae_sync::{
    AutoSnapshots, ClientId, ConflictKind, DocKey, DocSet, History, Line, Lines, MemoryTransport,
    MergeChoices, Message, Prefer, ProjectDocs, ProjectVersion, SessionConfig, SyncSession,
    Transport, apply_merge, fork, prepare_merge,
};
use common::*;

fn layer(name: &str) -> PrimPath {
    p(&format!("{LAYERS}/{name}"))
}

fn set(path: &PrimPath, attr: &str, v: f64) -> Op {
    Op::SetValue {
        path: path.clone(),
        attr: attr.into(),
        value: Some(Value::Float(v)),
    }
}

fn key(path: &PrimPath, attr: &str, s: i64, v: f64) -> Op {
    Op::SetKeyframe {
        path: path.clone(),
        attr: attr.into(),
        time: Time::from_flicks(s * Time::FLICKS_PER_SECOND),
        keyframe: Keyframe::linear(v),
    }
}

fn create(path: &PrimPath) -> Op {
    Op::CreatePrim {
        path: path.clone(),
        specifier: Specifier::Def,
        prim_type: Some(PrimType::new("Layer")),
        index: None,
    }
}

/// `/comps/main/layers` with the layers `title` and `logo`, in `root`.
fn base() -> Stage {
    let mut stage = Stage::new();
    let who = AuthorId::system();
    stage
        .transact(&who, "base", |tx| {
            for (path, t) in [
                ("/comps", "Folder"),
                ("/comps/main", "Comp"),
                (LAYERS, "Folder"),
            ] {
                tx.apply(Op::CreatePrim {
                    path: p(path),
                    specifier: Specifier::Def,
                    prim_type: Some(PrimType::new(t)),
                    index: None,
                })?;
            }
            tx.apply(create(&layer("title")))?;
            tx.apply(create(&layer("logo")))
        })
        .unwrap();
    stage
}

fn edit(stage: &mut Stage, who: &AuthorId, op: Op) {
    stage
        .transact(who, "edit", |tx| tx.apply(op))
        .unwrap_or_else(|e: bae_model::ModelError| panic!("{e}"));
}

/// Edits nobody else makes, so the next op of `stage` has a higher Lamport
/// than the other side's (it would win in a plain CRDT merge).
fn bump(stage: &mut Stage, who: &AuthorId, n: usize) {
    for i in 0..n {
        edit(stage, who, set(&p("/comps/main"), "bump", i as f64));
    }
}

fn value(stage: &Stage, path: &PrimPath, attr: &str) -> Option<Value> {
    stage
        .sublayer(&SublayerId::root())?
        .attr(path, attr)?
        .value
        .clone()
}

fn f(v: f64) -> Option<Value> {
    Some(Value::Float(v))
}

/// A project being edited on one line, with its other lines and history.
struct Project {
    who: AuthorId,
    stage: Stage,
    line: Line,
    lines: Lines,
    history: History,
}

impl Project {
    fn new(stage: Stage, name: &str) -> Self {
        Project {
            who: author(&format!("user:{name}")),
            stage,
            line: Line::Main,
            lines: Lines::new(),
            history: History::new(),
        }
    }

    /// A copy of `self` as another client sees it (same documents, own peers).
    fn copy(&self, name: &str) -> Self {
        let stage = fork(
            &self.stage,
            &ProjectVersion::current(&self.stage),
            self.stage.layer_stack(),
        )
        .unwrap();
        let mut copy = Project::new(stage, name);
        copy.history
            .import(&self.history.export_snapshot().unwrap())
            .unwrap();
        copy
    }

    /// A branch of the line being edited, as it is now, and switch to it.
    fn branch(&mut self, name: &str) -> Line {
        let base = ProjectVersion::current(&self.stage);
        let b = self
            .history
            .create_branch(
                &self.who,
                name,
                "",
                &self.line,
                None,
                &base,
                self.stage.layer_stack(),
            )
            .unwrap();
        let line = Line::Branch(b.id);
        self.lines.insert(
            line.clone(),
            fork(&self.stage, &base, self.stage.layer_stack()).unwrap(),
        );
        self.switch(&line);
        line
    }

    fn switch(&mut self, to: &Line) {
        self.lines
            .switch(&mut self.stage, &mut self.line, to, &self.history)
            .unwrap();
    }

    fn edit(&mut self, op: Op) {
        edit(&mut self.stage, &self.who, op);
    }

    fn docs(&mut self) -> ProjectDocs<'_> {
        ProjectDocs::with_lines(
            &mut self.stage,
            &mut self.history,
            &self.line,
            &mut self.lines,
        )
    }

    /// Merge `source` (an idle line) into the line being edited.
    fn merge(&mut self, source: &Line, prefer: Prefer) -> bae_sync::MergeReport {
        let theirs = self.lines.snapshot_reader(source, &self.history).unwrap()().unwrap();
        let prepared =
            prepare_merge(&theirs, source, &self.stage, prefer, &self.who, "merge").unwrap();
        let report = prepared.report.clone();
        apply_merge(
            &mut self.stage,
            &self.line,
            &mut self.history,
            prepared,
            &self.who,
            "Before merging",
        )
        .unwrap();
        report
    }
}

/// Two clients on a memory link.
struct Pair {
    a: Project,
    b: Project,
    sa: SyncSession,
    sb: SyncSession,
    la: MemoryTransport,
    lb: MemoryTransport,
}

impl Pair {
    fn new() -> Self {
        let a = Project::new(base(), "alice");
        let b = a.copy("bob");
        let (la, lb) = MemoryTransport::pair();
        let session = |n: &str| {
            let mut c = SessionConfig::new(ClientId::new(n).unwrap());
            c.hello_interval = None;
            SyncSession::new(c)
        };
        Pair {
            a,
            b,
            sa: session("alice"),
            sb: session("bob"),
            la,
            lb,
        }
    }

    fn settle(&mut self) {
        for _ in 0..12 {
            for (p, s, l) in [
                (&mut self.a, &mut self.sa, &mut self.la),
                (&mut self.b, &mut self.sb, &mut self.lb),
            ] {
                let out = s.pump(&mut p.docs(), l).unwrap();
                assert!(out.errors.is_empty(), "{:?}", out.errors);
                p.lines.refresh(&p.history, &p.line, &mut p.stage).unwrap();
            }
        }
    }
}

#[test]
fn a_branch_is_edited_apart_from_the_main_line() {
    let mut proj = Project::new(base(), "alice");
    let v1 = proj
        .history
        .create_checkpoint(&Line::Main, &proj.stage, &proj.who, "v1", "")
        .unwrap();
    proj.edit(set(&layer("title"), "opacity", 50.0));

    // From the version, not from now.
    let b = proj
        .history
        .create_branch(
            &proj.who,
            "Client A",
            "",
            &Line::Main,
            Some(&v1.id),
            &v1.version,
            &v1.layer_stack,
        )
        .unwrap();
    let line = Line::Branch(b.id.clone());
    proj.lines.insert(
        line.clone(),
        fork(&proj.stage, &v1.version, &v1.layer_stack).unwrap(),
    );
    proj.switch(&line);
    assert_eq!(value(&proj.stage, &layer("title"), "opacity"), None);
    proj.edit(set(&layer("title"), "opacity", 20.0));
    let on_branch = proj
        .history
        .create_checkpoint(&line, &proj.stage, &proj.who, "A1", "")
        .unwrap();

    let main = proj.lines.stage(&Line::Main).unwrap();
    assert_eq!(value(main, &layer("title"), "opacity"), f(50.0));
    // The same prims (tree nodes) on both lines.
    let id = |s: &Stage| {
        s.sublayer(&SublayerId::root())
            .unwrap()
            .node_id(&layer("logo"))
    };
    assert_eq!(id(main), id(&proj.stage));

    // Each line lists its own versions; any of them is found by ID.
    let names = |l: &Line| -> Vec<String> {
        proj.history
            .checkpoints(l)
            .into_iter()
            .map(|c| c.name)
            .collect()
    };
    assert_eq!(names(&Line::Main), ["v1"]);
    assert_eq!(names(&line), ["A1"]);
    assert_eq!(proj.history.checkpoint(&on_branch.id).unwrap().line, line);
    let b = proj.history.branch(&b.id).unwrap();
    assert_eq!(b.name, "Client A");
    assert_eq!(b.from, Line::Main);
    assert_eq!(b.from_checkpoint, Some(v1.id));

    proj.switch(&Line::Main);
    assert_eq!(value(&proj.stage, &layer("title"), "opacity"), f(50.0));
    proj.switch(&line);
    assert_eq!(value(&proj.stage, &layer("title"), "opacity"), f(20.0));
}

#[test]
fn branches_are_saved_and_loaded() {
    let dir = tempfile::tempdir().unwrap();
    let mut proj = Project::new(base(), "alice");
    let a = proj.branch("A");
    proj.edit(set(&layer("title"), "opacity", 20.0));
    proj.switch(&Line::Main);
    let b = proj.branch("B");
    proj.edit(set(&layer("title"), "opacity", 30.0));
    proj.switch(&Line::Main);
    proj.lines
        .save(dir.path(), &proj.history, &proj.line, &proj.stage)
        .unwrap();
    proj.history.save(dir.path()).unwrap();

    let history = History::load(dir.path()).unwrap();
    let mut main = fork(
        &proj.stage,
        &ProjectVersion::current(&proj.stage),
        proj.stage.layer_stack(),
    )
    .unwrap();
    let mut lines = Lines::load(dir.path(), &history, &mut main).unwrap();
    let mut line = Line::Main;
    lines.switch(&mut main, &mut line, &b, &history).unwrap();
    assert_eq!(value(&main, &layer("title"), "opacity"), f(30.0));
    lines.switch(&mut main, &mut line, &a, &history).unwrap();
    assert_eq!(value(&main, &layer("title"), "opacity"), f(20.0));

    // A deleted branch's folder goes at the next save.
    let Line::Branch(gone) = &b else {
        unreachable!()
    };
    proj.history.delete_branch(gone, &proj.who).unwrap();
    let r = proj
        .lines
        .refresh(&proj.history, &proj.line, &mut proj.stage)
        .unwrap();
    assert_eq!(r.removed, std::slice::from_ref(gone));
    proj.lines
        .save(dir.path(), &proj.history, &proj.line, &proj.stage)
        .unwrap();
    assert!(!dir.path().join("branches").join(gone.as_str()).exists());
    assert!(
        dir.path()
            .join("branches")
            .join(a.branch().unwrap().as_str())
            .exists()
    );
}

#[test]
fn a_collaborator_not_on_the_branch_gets_it() {
    let mut net = Pair::new();
    net.settle();
    let line = net.a.branch("Client A");
    net.a.edit(set(&layer("title"), "opacity", 20.0));
    net.settle();

    // Bob stays on the main line; the branch came with its edits. It was
    // forked here (Bob had its base), so only the branch's own ops travelled.
    assert_eq!(net.b.line, Line::Main);
    let theirs = net.b.lines.stage(&line).expect("forked here");
    assert_eq!(value(theirs, &layer("title"), "opacity"), f(20.0));
    assert_eq!(value(&net.b.stage, &layer("title"), "opacity"), None);

    // Bob works on it too.
    net.b.switch(&line);
    net.b.edit(set(&layer("logo"), "opacity", 70.0));
    net.settle();
    assert_eq!(value(&net.a.stage, &layer("logo"), "opacity"), f(70.0));
    assert_eq!(
        value(
            net.a.lines.stage(&Line::Main).unwrap(),
            &layer("logo"),
            "opacity"
        ),
        None
    );
}

#[test]
fn a_branch_made_while_its_base_is_not_here_yet_is_filled_by_the_sync() {
    let mut net = Pair::new();
    // Alice edits the main line and branches before Bob has any of it.
    net.a.edit(set(&layer("title"), "opacity", 10.0));
    let line = net.a.branch("Client A");
    net.a.edit(set(&layer("title"), "opacity", 20.0));
    net.b
        .history
        .import(&net.a.history.export_snapshot().unwrap())
        .unwrap();
    let r = net
        .b
        .lines
        .refresh(&net.b.history, &net.b.line, &mut net.b.stage)
        .unwrap();
    assert_eq!(r.added.len(), 1);
    assert!(net.b.lines.stage(&line).is_none(), "plain documents");
    net.settle();
    net.b.switch(&line);
    assert_eq!(value(&net.b.stage, &layer("title"), "opacity"), f(20.0));
}

/// A peer too old for branches (protocol 1) is never offered branch
/// documents, neither in a `Hello` nor as data, and no retry would send
/// them. Their edits are only here, so the session counts a branch with
/// edits as unsynced (leaving warns), but not one never edited, nor one
/// merged into main once main went out: that peer has all their ops, in
/// main. A peer that knows branches is offered them.
#[test]
fn an_older_peer_is_never_offered_branches() {
    let mut proj = Project::new(base(), "alice");
    // Made and never edited: main's history up to its base.
    let untouched = proj.branch("B");
    proj.switch(&Line::Main);
    let line = proj.branch("A");
    proj.edit(set(&layer("title"), "opacity", 20.0));
    let mut config = SessionConfig::new(ClientId::new("alice").unwrap());
    config.hello_interval = None;
    let mut session = SyncSession::new(config);
    let (mut ours, mut theirs) = MemoryTransport::pair();
    let hello = |protocol| Message::Hello {
        protocol,
        client: ClientId::new("old").unwrap(),
        versions: Vec::new(),
        seq: 1,
        ack: None,
    };
    let branch_doc = DocKey::in_line(&line, &SublayerId::root());
    let untouched_doc = DocKey::in_line(&untouched, &SublayerId::root());
    let sent = |theirs: &mut MemoryTransport| {
        let mut docs = Vec::new();
        while let Some(m) = theirs.recv().unwrap() {
            match m {
                Message::Hello { versions, .. } => docs.extend(versions.into_iter().map(|v| v.0)),
                Message::Updates { doc, .. } | Message::Snapshot { doc, .. } => docs.push(doc),
                _ => {}
            }
        }
        docs
    };

    theirs.send(hello(1)).unwrap();
    for _ in 0..3 {
        session.pump(&mut proj.docs(), &mut ours).unwrap();
    }
    let docs = sent(&mut theirs);
    assert!(docs.contains(&DocKey::sublayer(&SublayerId::root())));
    assert!(!docs.iter().any(DocKey::is_branch), "{docs:?}");
    assert!(session.withholds_branches());
    assert_eq!(
        session.unsynced(&proj.docs()),
        std::slice::from_ref(&branch_doc)
    );

    // Merged into main, and main went out: the peer has the branch's ops.
    proj.switch(&Line::Main);
    proj.merge(&line, Prefer::Source);
    for _ in 0..3 {
        session.pump(&mut proj.docs(), &mut ours).unwrap();
    }
    assert!(!sent(&mut theirs).iter().any(DocKey::is_branch));
    assert!(
        session.unsynced(&proj.docs()).is_empty(),
        "{:?}",
        session.unsynced(&proj.docs())
    );
    // Edited again since.
    proj.switch(&line);
    proj.edit(set(&layer("logo"), "opacity", 30.0));
    session.pump(&mut proj.docs(), &mut ours).unwrap();
    assert_eq!(
        session.unsynced(&proj.docs()),
        std::slice::from_ref(&branch_doc)
    );

    // A peer that knows branches gets them.
    theirs.send(hello(2)).unwrap();
    for _ in 0..3 {
        session.pump(&mut proj.docs(), &mut ours).unwrap();
    }
    assert!(!session.withholds_branches());
    let docs = sent(&mut theirs);
    assert!(docs.contains(&branch_doc), "{docs:?}");
    assert!(docs.contains(&untouched_doc), "{docs:?}");
    assert!(session.unsynced(&proj.docs()).is_empty());
}

#[test]
fn merging_brings_the_branch_changes_with_their_authors() {
    let mut net = Pair::new();
    net.settle();
    let line = net.a.branch("Client A");
    net.a.edit(set(&layer("title"), "opacity", 20.0));
    net.settle();
    net.b.switch(&line);
    net.b.edit(create(&layer("lower_third")));
    net.settle();
    // Meanwhile on the main line.
    net.a.switch(&Line::Main);
    net.a.edit(set(&layer("logo"), "scale", 2.0));

    let report = net.a.merge(&line, Prefer::Source);
    assert!(report.conflicts.is_empty(), "{:?}", report.conflicts);
    assert_eq!(value(&net.a.stage, &layer("title"), "opacity"), f(20.0));
    assert_eq!(value(&net.a.stage, &layer("logo"), "scale"), f(2.0));
    assert!(
        net.a
            .stage
            .sublayer(&SublayerId::root())
            .unwrap()
            .has_spec(&layer("lower_third"))
    );
    let by = |path: &PrimPath| {
        report
            .changes
            .iter()
            .find(|d| d.path == *path)
            .map(|d| d.authors.clone())
            .unwrap()
    };
    assert_eq!(by(&layer("title")), [net.a.who.clone()]);
    assert_eq!(by(&layer("lower_third")), [net.b.who.clone()]);

    // The merge reached Bob's copy of the main line, with a version before
    // it and a record.
    net.settle();
    let main = net.b.lines.stage(&Line::Main).unwrap();
    assert_eq!(value(main, &layer("title"), "opacity"), f(20.0));
    let merges = net.b.history.merges();
    assert_eq!(merges.len(), 1);
    assert_eq!(
        (merges[0].source.clone(), merges[0].target.clone()),
        (line, Line::Main)
    );
    let before = net.b.history.checkpoint(&merges[0].before).unwrap();
    assert_eq!(before.name, "Before merging");
    assert_eq!(before.line, Line::Main);
}

/// Both lines changed the title's opacity; `bump_branch` decides which side a
/// plain CRDT merge would have picked.
fn both_changed(prefer: Prefer, bump_branch: bool) -> (Project, bae_sync::MergeReport) {
    let mut proj = Project::new(base(), "alice");
    let line = proj.branch("A");
    if bump_branch {
        bump(&mut proj.stage, &proj.who.clone(), 20);
    }
    proj.edit(set(&layer("title"), "opacity", 20.0));
    proj.switch(&Line::Main);
    if !bump_branch {
        bump(&mut proj.stage, &proj.who.clone(), 20);
    }
    proj.edit(set(&layer("title"), "opacity", 80.0));
    let report = proj.merge(&line, prefer);
    (proj, report)
}

#[test]
fn where_both_changed_a_value_the_preferred_side_wins_whatever_the_order() {
    for bump_branch in [false, true] {
        let (proj, report) = both_changed(Prefer::Source, bump_branch);
        assert_eq!(value(&proj.stage, &layer("title"), "opacity"), f(20.0));
        assert_eq!(report.conflicts.len(), 1);
        let c = &report.conflicts[0];
        assert_eq!(c.path, layer("title"));
        assert_eq!(c.kept, Prefer::Source);
        assert!(matches!(&c.kind, ConflictKind::Value { attr, .. } if attr == "opacity"));

        let (proj, _) = both_changed(Prefer::Target, bump_branch);
        assert_eq!(value(&proj.stage, &layer("title"), "opacity"), f(80.0));
    }
}

#[test]
fn keyframes_conflict_only_at_the_same_time_and_expressions_apart_from_values() {
    let mut proj = Project::new(base(), "alice");
    let line = proj.branch("A");
    proj.edit(key(&layer("title"), "position", 1, 10.0));
    proj.edit(key(&layer("title"), "rotation", 1, 10.0));
    proj.edit(set(&layer("logo"), "opacity", 10.0));
    proj.switch(&Line::Main);
    proj.edit(key(&layer("title"), "position", 2, 20.0));
    proj.edit(key(&layer("title"), "rotation", 1, 20.0));
    proj.edit(Op::SetExpression {
        path: layer("logo"),
        attr: "opacity".into(),
        expression: Some(bae_model::Expression::new("wiggle(1, 5)")),
    });
    let report = proj.merge(&line, Prefer::Source);
    let attrs: Vec<String> = report
        .conflicts
        .iter()
        .map(|c| match &c.kind {
            ConflictKind::Value { attr, .. } => attr.clone(),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(attrs, ["rotation"]);
    let root = proj.stage.sublayer(&SublayerId::root()).unwrap();
    assert_eq!(
        root.attr(&layer("title"), "position")
            .unwrap()
            .keyframes
            .len(),
        2
    );
    let opacity = root.attr(&layer("logo"), "opacity").unwrap();
    assert!(opacity.value.is_some() && opacity.expression.is_some());
}

#[test]
fn a_prim_deleted_on_one_side_and_changed_on_the_other() {
    let delete = || Op::DeletePrim {
        path: layer("title"),
    };
    let change = || set(&layer("title"), "opacity", 20.0);
    // (deleted on the branch?, prefer, stays?)
    for (on_branch, prefer, kept) in [
        (false, Prefer::Source, true),
        (false, Prefer::Target, false),
        (true, Prefer::Source, false),
        (true, Prefer::Target, true),
    ] {
        let mut proj = Project::new(base(), "alice");
        let line = proj.branch("A");
        proj.edit(if on_branch { delete() } else { change() });
        proj.switch(&Line::Main);
        proj.edit(if on_branch { change() } else { delete() });
        let report = proj.merge(&line, prefer);
        let root = proj.stage.sublayer(&SublayerId::root()).unwrap();
        assert_eq!(
            root.has_spec(&layer("title")),
            kept,
            "{on_branch} {prefer:?}"
        );
        if kept {
            assert_eq!(value(&proj.stage, &layer("title"), "opacity"), f(20.0));
        }
        let kind = if on_branch {
            ConflictKind::RemovedOnSource
        } else {
            ConflictKind::RemovedOnTarget
        };
        assert_eq!(report.conflicts.len(), 1, "{on_branch} {prefer:?}");
        assert_eq!(report.conflicts[0].kind, kind);
    }
}

#[test]
fn a_prim_inside_a_folder_the_target_deleted_comes_back_with_the_folder() {
    let mut proj = Project::new(base(), "alice");
    let line = proj.branch("A");
    proj.edit(set(&layer("title"), "opacity", 20.0));
    proj.switch(&Line::Main);
    proj.edit(Op::DeletePrim { path: p(LAYERS) });
    let report = proj.merge(&line, Prefer::Source);
    assert_eq!(value(&proj.stage, &layer("title"), "opacity"), f(20.0));
    assert!(
        proj.stage
            .sublayer(&SublayerId::root())
            .unwrap()
            .has_spec(&layer("logo"))
    );
    assert_eq!(report.conflicts.len(), 1);
    assert_eq!(report.conflicts[0].path, p(LAYERS));
}

#[test]
fn where_both_moved_a_prim_the_preferred_place_wins() {
    let mv = |to: &str| Op::MovePrim {
        from: layer("title"),
        to: layer(to),
        index: None,
    };
    for bump_branch in [false, true] {
        let mut proj = Project::new(base(), "alice");
        let line = proj.branch("A");
        if bump_branch {
            bump(&mut proj.stage, &proj.who.clone(), 20);
        }
        proj.edit(mv("headline"));
        proj.switch(&Line::Main);
        if !bump_branch {
            bump(&mut proj.stage, &proj.who.clone(), 20);
        }
        proj.edit(mv("caption"));
        let report = proj.merge(&line, Prefer::Source);
        let root = proj.stage.sublayer(&SublayerId::root()).unwrap();
        assert!(root.has_spec(&layer("headline")), "{bump_branch}");
        assert!(!root.has_spec(&layer("caption")));
        assert!(matches!(
            report.conflicts[0].kind,
            ConflictKind::Moved { .. }
        ));
    }
}

#[test]
fn a_sublayer_new_on_the_branch_joins_the_target() {
    let mut proj = Project::new(base(), "alice");
    let line = proj.branch("A");
    let anim = sl("anim/a");
    proj.stage
        .insert_sublayer(Sublayer::new(anim.clone()), 0)
        .unwrap();
    proj.stage.set_edit_target(&anim).unwrap();
    proj.edit(Op::CreatePrim {
        path: p("/fx"),
        specifier: Specifier::Def,
        prim_type: Some(PrimType::new("Folder")),
        index: None,
    });
    let Line::Branch(b) = &line else {
        unreachable!()
    };
    let stack = proj.stage.layer_stack().to_vec();
    proj.history.set_branch_stack(b, &proj.who, &stack).unwrap();
    proj.switch(&Line::Main);
    let report = proj.merge(&line, Prefer::Source);
    assert_eq!(report.added_sublayers, std::slice::from_ref(&anim));
    assert_eq!(proj.stage.layer_stack(), [anim.clone(), SublayerId::root()]);
    assert!(proj.stage.sublayer(&anim).unwrap().has_spec(&p("/fx")));
}

#[test]
fn merging_again_brings_only_what_is_new() {
    let mut proj = Project::new(base(), "alice");
    let line = proj.branch("A");
    proj.edit(set(&layer("title"), "opacity", 20.0));
    proj.switch(&Line::Main);
    proj.edit(set(&layer("title"), "opacity", 80.0));
    assert_eq!(proj.merge(&line, Prefer::Source).conflicts.len(), 1);

    // More work on the branch; the settled conflict is not reported again.
    proj.switch(&line);
    proj.edit(set(&layer("logo"), "opacity", 40.0));
    proj.switch(&Line::Main);
    let report = proj.merge(&line, Prefer::Source);
    assert!(report.conflicts.is_empty(), "{:?}", report.conflicts);
    assert_eq!(value(&proj.stage, &layer("logo"), "opacity"), f(40.0));
    assert_eq!(value(&proj.stage, &layer("title"), "opacity"), f(20.0));

    // Nothing new: an empty merge.
    let theirs = proj.lines.snapshot_reader(&line, &proj.history).unwrap()().unwrap();
    let again = prepare_merge(&theirs, &line, &proj.stage, Prefer::Source, &proj.who, "m").unwrap();
    assert!(again.is_empty());
}

#[test]
fn the_main_line_merged_into_the_branch_and_back_has_no_conflicts() {
    let mut proj = Project::new(base(), "alice");
    let line = proj.branch("A");
    proj.edit(set(&layer("title"), "opacity", 20.0));
    proj.switch(&Line::Main);
    proj.edit(set(&layer("title"), "opacity", 80.0));
    proj.switch(&line);
    // Update the branch from the main line, keeping the branch's value.
    let report = proj.merge(&Line::Main, Prefer::Target);
    assert_eq!(report.conflicts.len(), 1);
    assert_eq!(value(&proj.stage, &layer("title"), "opacity"), f(20.0));
    proj.switch(&Line::Main);
    let report = proj.merge(&line, Prefer::Source);
    assert!(report.conflicts.is_empty(), "{:?}", report.conflicts);
    assert_eq!(value(&proj.stage, &layer("title"), "opacity"), f(20.0));
}

#[test]
fn undo_takes_the_merge_back_and_redo_brings_it_again() {
    let mut proj = Project::new(base(), "alice");
    let line = proj.branch("A");
    proj.edit(set(&layer("title"), "opacity", 20.0));
    proj.edit(create(&layer("lower_third")));
    proj.switch(&Line::Main);
    proj.edit(set(&layer("title"), "opacity", 80.0));
    proj.edit(set(&layer("logo"), "scale", 3.0));
    let before = ProjectVersion::current(&proj.stage);
    proj.merge(&line, Prefer::Source);
    assert_eq!(proj.stage.undo_label(&proj.who), Some("merge"));

    proj.stage.undo(&proj.who).unwrap();
    let back = diff(&proj.stage, &before, &ProjectVersion::current(&proj.stage)).unwrap();
    assert!(back.is_empty(), "{back:?}");
    assert_eq!(value(&proj.stage, &layer("title"), "opacity"), f(80.0));
    // The edit before the merge is next.
    assert_eq!(proj.stage.undo_label(&proj.who), Some("edit"));

    proj.stage.redo(&proj.who).unwrap();
    assert_eq!(value(&proj.stage, &layer("title"), "opacity"), f(20.0));
    assert!(
        proj.stage
            .sublayer(&SublayerId::root())
            .unwrap()
            .has_spec(&layer("lower_third"))
    );
    assert_eq!(value(&proj.stage, &layer("logo"), "scale"), f(3.0));
}

#[test]
fn automatic_snapshots_stay_on_their_line() {
    let mut proj = Project::new(base(), "alice");
    let minute = std::time::Duration::from_secs(60);
    let (wall, t0) = (std::time::SystemTime::now(), std::time::Instant::now());
    let at = |m: u64| (wall + minute * m as u32, t0 + minute * m as u32);
    // The timer starts at the first tick; a change after it is snapshotted.
    let mut main_auto = AutoSnapshots::new(minute);
    let (w, i) = at(0);
    main_auto
        .tick(&mut proj.history, &proj.stage, &proj.who, w, i)
        .unwrap();
    proj.edit(set(&layer("title"), "opacity", 10.0));
    let (w, i) = at(1);
    main_auto
        .tick(&mut proj.history, &proj.stage, &proj.who, w, i)
        .unwrap()
        .expect("due");

    let line = proj.branch("A");
    let mut branch_auto = AutoSnapshots::new(minute);
    branch_auto.line = line.clone();
    let (w, i) = at(2);
    branch_auto
        .tick(&mut proj.history, &proj.stage, &proj.who, w, i)
        .unwrap();
    // Hours of snapshots and pruning on the branch.
    for h in 1..6 {
        proj.edit(set(&layer("title"), "opacity", 10.0 + h as f64));
        let (w, i) = at(2 + 60 * h);
        branch_auto
            .tick(&mut proj.history, &proj.stage, &proj.who, w, i)
            .unwrap();
    }
    // The branch's snapshots include the main line's (its base); the main
    // line's one stays all the same.
    assert_eq!(proj.history.auto_snapshots(&Line::Main).len(), 1);
    assert!(!proj.history.auto_snapshots(&line).is_empty());
    let main_vv: VersionVector = proj.history.auto_snapshots(&Line::Main)[0]
        .version
        .get(&SublayerId::root());
    let branch_vv = proj.history.auto_snapshots(&line)[0]
        .version
        .get(&SublayerId::root());
    assert!(branch_vv.includes_vv(&main_vv));
}

#[test]
fn a_deleted_branch_stops_syncing() {
    let mut net = Pair::new();
    net.settle();
    let line = net.a.branch("A");
    net.a.edit(set(&layer("title"), "opacity", 20.0));
    net.settle();
    let doc = DocKey::in_line(&line, &SublayerId::root());
    assert!(net.b.docs().doc_keys().contains(&doc));

    // Bob deletes it while Alice is on it: she has to leave it.
    let Line::Branch(id) = &line else {
        unreachable!()
    };
    net.b.history.delete_branch(id, &net.b.who).unwrap();
    for _ in 0..4 {
        for (p, s, l) in [
            (&mut net.a, &mut net.sa, &mut net.la),
            (&mut net.b, &mut net.sb, &mut net.lb),
        ] {
            s.pump(&mut p.docs(), l).unwrap();
            let r = p.lines.refresh(&p.history, &p.line, &mut p.stage).unwrap();
            if r.active_removed {
                p.switch(&Line::Main);
            }
        }
    }
    assert_eq!(net.a.line, Line::Main);
    assert!(!net.a.docs().doc_keys().contains(&doc));
    assert!(!net.b.docs().doc_keys().contains(&doc));
}

#[test]
fn each_conflict_can_keep_its_own_side() {
    let mut proj = Project::new(base(), "alice");
    let line = proj.branch("A");
    proj.edit(set(&layer("title"), "opacity", 20.0));
    proj.edit(set(&layer("logo"), "opacity", 20.0));
    proj.switch(&Line::Main);
    proj.edit(set(&layer("title"), "opacity", 80.0));
    proj.edit(set(&layer("logo"), "opacity", 80.0));
    let theirs = proj.lines.snapshot_reader(&line, &proj.history).unwrap()().unwrap();
    let first = prepare_merge(&theirs, &line, &proj.stage, Prefer::Source, &proj.who, "m").unwrap();
    let logo = first
        .report
        .conflicts
        .iter()
        .find(|c| c.path == layer("logo"))
        .expect("the logo's conflict")
        .id();
    // The logo keeps the main line's value; the rest the branch's.
    let choices = MergeChoices {
        prefer: Prefer::Source,
        each: vec![(logo, Prefer::Target)],
    };
    let prepared = prepare_merge(&theirs, &line, &proj.stage, choices, &proj.who, "m").unwrap();
    let kept: Vec<(PrimPath, Prefer)> = prepared
        .report
        .conflicts
        .iter()
        .map(|c| (c.path.clone(), c.kept))
        .collect();
    assert!(kept.contains(&(layer("logo"), Prefer::Target)), "{kept:?}");
    assert!(kept.contains(&(layer("title"), Prefer::Source)), "{kept:?}");
    apply_merge(
        &mut proj.stage,
        &Line::Main,
        &mut proj.history,
        prepared,
        &proj.who,
        "Before merging",
    )
    .unwrap();
    assert_eq!(value(&proj.stage, &layer("title"), "opacity"), f(20.0));
    assert_eq!(value(&proj.stage, &layer("logo"), "opacity"), f(80.0));
}

/// One end of a lossless link that refuses messages over `max`, as a hub
/// link does over its `max_message`.
struct SmallMessages {
    link: MemoryTransport,
    max: usize,
}

impl Transport for SmallMessages {
    fn send(&mut self, msg: Message) -> Result<(), bae_sync::SyncError> {
        let size = msg.encoded_len();
        if size > self.max {
            return Err(bae_sync::SyncError::MessageTooLarge {
                doc: msg.doc().cloned(),
                size,
                max: self.max,
            });
        }
        self.link.send(msg)
    }

    fn recv(&mut self) -> Result<Option<Message>, bae_sync::SyncError> {
        self.link.recv()
    }

    fn max_message_size(&self) -> Option<usize> {
        Some(self.max)
    }
}

/// A remote that keeps plain documents (a hub's store; a shared folder
/// alike) knows nothing of a new branch document, so the branch's first
/// transfer is everything since the empty version: the whole history of
/// the line it was made from up to its base, plus its own ops, in one
/// message (spec 5.7). A layer that grew in steps that each fit syncs on
/// the main line, but once its history is larger than a message, a branch
/// of it does not, not even with one small edit: the session skips it
/// (`MessageTooLarge`, listed by `too_large`, unsynced), and the main
/// line's small edits keep going out. The history is synced: the remote
/// knows of the branch, not its content. What the protocol does today; a
/// branch that goes out with only the ops after its base is not done.
#[test]
fn a_branch_goes_out_with_its_whole_history_and_may_not_fit_where_main_does() {
    const MAX: usize = 64 << 10;
    let mut proj = Project::new(base(), "alice");
    let mut store = bae_sync::MemDocs::new();
    let (ours, theirs) = MemoryTransport::pair();
    let mut ours = SmallMessages {
        link: ours,
        max: MAX,
    };
    let mut theirs = SmallMessages {
        link: theirs,
        max: MAX,
    };
    let session = |name: &str| {
        let mut c = SessionConfig::new(ClientId::new(name).unwrap());
        c.hello_interval = None;
        SyncSession::new(c)
    };
    let (mut alice, mut hub) = (session("alice"), session("hub"));
    // Both pump until nothing moves; Alice's errors.
    let mut settle = |proj: &mut Project, store: &mut bae_sync::MemDocs| {
        let mut errors = Vec::new();
        for _ in 0..6 {
            errors.extend(alice.pump(&mut proj.docs(), &mut ours).unwrap().errors);
            let out = hub.pump(store, &mut theirs).unwrap();
            assert!(out.errors.is_empty(), "{:?}", out.errors);
        }
        (
            errors,
            alice.too_large(&proj.docs()),
            alice.unsynced(&proj.docs()),
        )
    };
    let root = DocKey::sublayer(&SublayerId::root());
    assert!(settle(&mut proj, &mut store).0.is_empty());
    // The layer grows 8 KiB at a time, past one message.
    for step in 0..12 {
        let mut rng = Rng::new(step);
        let note: String = (0..8 << 10)
            .map(|_| char::from(b'a' + rng.below(26) as u8))
            .collect();
        proj.edit(Op::SetValue {
            path: p("/comps/main"),
            attr: "note".into(),
            value: Some(Value::String(note)),
        });
        let (errors, ..) = settle(&mut proj, &mut store);
        assert!(errors.is_empty(), "step {step}: {errors:?}");
    }
    let history = proj
        .docs()
        .export_updates(&root, &VersionVector::default())
        .unwrap();
    assert!(history.len() > MAX, "{} bytes", history.len());
    assert_eq!(store.version(&root), proj.docs().version(&root));

    // A branch of it with one small edit: its whole history at once.
    let line = proj.branch("A");
    let branch_doc = DocKey::in_line(&line, &SublayerId::root());
    proj.edit(set(&layer("title"), "opacity", 20.0));
    let (errors, too_large, unsynced) = settle(&mut proj, &mut store);
    assert!(
        matches!(
            &errors[..],
            [bae_sync::SyncError::MessageTooLarge { doc: Some(d), .. }] if *d == branch_doc
        ),
        "{errors:?}"
    );
    assert_eq!(too_large, std::slice::from_ref(&branch_doc));
    assert!(unsynced.contains(&branch_doc), "{unsynced:?}");
    assert!(store.version(&branch_doc).is_none());
    assert_eq!(
        store.version(&DocKey::History),
        proj.docs().version(&DocKey::History),
        "the branch is listed"
    );

    // Main's small edits still go out; the branch is not tried again (it
    // cannot have become smaller), nor reported again.
    proj.switch(&Line::Main);
    proj.edit(set(&layer("title"), "opacity", 50.0));
    let (errors, too_large, _) = settle(&mut proj, &mut store);
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(store.version(&root), proj.docs().version(&root));
    assert_eq!(too_large, std::slice::from_ref(&branch_doc));
    assert!(store.version(&branch_doc).is_none());
}

/// A branch whose shared-folder log cannot be written on this link (an
/// edit larger than a log record, lowered to 64 KiB here: `TooLarge`) is
/// deleted while on it. The connection's notes no longer list it once the
/// project no longer holds it, the status is synced, and closing succeeds:
/// its unwritten edits are given up with the branch. They used to stay
/// listed for the rest of the link, and closing failed with the branch
/// log's error at every quit.
#[test]
fn a_deleted_branch_no_longer_fails_closing_the_shared_folder() {
    use bae_sync::{Connection, ConnectionConfig, DirConfig, NotWritten, Target};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    const LIMIT: usize = 64 << 10;
    let tmp = tempfile::tempdir().unwrap();
    let mut proj = Project::new(base(), "alice");
    let line = proj.branch("A");
    let doc = DocKey::in_line(&line, &SublayerId::root());
    let mut config = ConnectionConfig::new(ClientId::new("alice").unwrap(), Arc::new(|| {}));
    config.folder = DirConfig {
        poll_interval: Duration::from_millis(20),
        watch: false,
        record_limit: LIMIT,
        ..DirConfig::default()
    };
    let mut conn = Connection::start(Target::Folder(tmp.path().to_owned()), config);
    let pump_until = |what: &str,
                      conn: &mut Connection,
                      proj: &mut Project,
                      done: &dyn Fn(&Connection) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let out = conn.pump(&mut proj.docs());
            assert!(out.errors.is_empty(), "{:?}", out.errors);
            if done(conn) {
                return;
            }
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    pump_until("online", &mut conn, &mut proj, &|c| c.is_online());
    let mut rng = Rng::new(5);
    let note: String = (0..LIMIT + (16 << 10))
        .map(|_| char::from(b'a' + rng.below(26) as u8))
        .collect();
    proj.edit(Op::SetValue {
        path: p("/comps/main"),
        attr: "note".into(),
        value: Some(Value::String(note)),
    });
    pump_until(
        "the branch's log reported too large",
        &mut conn,
        &mut proj,
        &|c| {
            matches!(
                &c.link_notes().not_written[..],
                [(d, NotWritten::TooLarge { .. })] if *d == doc
            )
        },
    );
    assert!(conn.status().unsynced);

    // Deleted while on it: back on the main line.
    let Line::Branch(id) = &line else {
        unreachable!()
    };
    proj.history.delete_branch(id, &proj.who).unwrap();
    let refreshed = proj
        .lines
        .refresh(&proj.history, &proj.line, &mut proj.stage)
        .unwrap();
    assert!(refreshed.active_removed);
    proj.switch(&Line::Main);
    proj.lines
        .refresh(&proj.history, &proj.line, &mut proj.stage)
        .unwrap();
    assert!(!proj.docs().doc_keys().contains(&doc));
    pump_until("the branch no longer listed", &mut conn, &mut proj, &|c| {
        c.link_notes().not_written.is_empty() && !c.status().unsynced
    });
    let mut closing = conn.close(&mut proj.docs());
    assert!(closing.unsynced().is_empty(), "{:?}", closing.unsynced());
    let result = closing
        .wait(Duration::from_secs(30))
        .map(|r| r.as_ref().map_err(ToString::to_string).copied());
    assert_eq!(result, Some(Ok(())));
}

/// A branch deleted by someone on a hub: the hub drops its documents and
/// stops sending them. It used to keep them (its documents had no way to
/// remove one) and, as the clients no longer list a deleted branch in
/// their `Hello`, send each of them the whole branch document again after
/// every `Hello`, for as long as they stayed connected; a restarted hub
/// loaded it again from its project directory.
#[test]
fn a_branch_deleted_through_a_hub_leaves_it() {
    use bae_sync::Relay;
    use std::time::{Duration, Instant};

    let mut relay = Relay::new(ClientId::new("hub").unwrap());
    let mut a = Project::new(base(), "alice");
    let mut b = a.copy("bob");
    let mut sa = SyncSession::new(SessionConfig::new(ClientId::new("alice").unwrap()));
    let mut sb = SyncSession::new(SessionConfig::new(ClientId::new("bob").unwrap()));
    let (mut la, ra) = MemoryTransport::pair();
    relay.connect(Box::new(ra));
    let (mut lb, rb) = MemoryTransport::pair();
    relay.connect(Box::new(rb));
    let mut now = Instant::now();
    // One hello interval (5 s) per round: everyone says what it has.
    let mut rounds = |n: usize,
                      a: &mut Project,
                      b: &mut Project,
                      sa: &mut SyncSession,
                      sb: &mut SyncSession,
                      relay: &mut Relay| {
        for _ in 0..n {
            now += Duration::from_secs(6);
            for (p, s, l) in [(&mut *a, &mut *sa, &mut la), (&mut *b, &mut *sb, &mut lb)] {
                let out = s.pump_at(&mut p.docs(), l, now).unwrap();
                assert!(out.errors.is_empty(), "{:?}", out.errors);
                p.lines.refresh(&p.history, &p.line, &mut p.stage).unwrap();
            }
            relay.pump_at(now);
        }
    };
    let line = a.branch("A");
    a.edit(set(&layer("title"), "opacity", 20.0));
    a.switch(&Line::Main);
    rounds(6, &mut a, &mut b, &mut sa, &mut sb, &mut relay);
    let doc = DocKey::in_line(&line, &SublayerId::root());
    assert!(
        relay.docs().doc_keys().contains(&doc),
        "the hub has the branch"
    );
    assert!(b.lines.stage(&line).is_some(), "bob has it");

    let Line::Branch(id) = &line else {
        unreachable!()
    };
    b.history.delete_branch(id, &b.who).unwrap();
    rounds(6, &mut a, &mut b, &mut sa, &mut sb, &mut relay);
    assert!(a.lines.stage(&line).is_none(), "alice saw it deleted");
    assert!(
        !relay.docs().doc_keys().contains(&doc),
        "the hub still has the deleted branch"
    );
    let received =
        |sa: &SyncSession, sb: &SyncSession| sa.stats().bytes_received + sb.stats().bytes_received;
    let before = received(&sa, &sb);
    rounds(10, &mut a, &mut b, &mut sa, &mut sb, &mut relay);
    assert_eq!(
        received(&sa, &sb),
        before,
        "the hub sent the deleted branch again"
    );
}

/// A deleted branch is known as deleted, not as one not heard of yet (whose
/// documents may arrive first): where it was deleted, after the history is
/// saved and loaded again, and where only the deletion arrived.
#[test]
fn a_deleted_branch_is_told_from_one_not_heard_of() {
    let mut a = Project::new(base(), "alice");
    let line = a.branch("A");
    let Line::Branch(id) = &line else {
        unreachable!()
    };
    let mut b = a.copy("bob");
    // A branch made elsewhere, not heard of here.
    let Line::Branch(unknown) = Project::new(base(), "carol").branch("C") else {
        unreachable!()
    };
    assert!(!a.history.is_deleted_branch(id));
    assert!(!a.history.is_deleted_branch(&unknown));
    let since = b.history.version();
    a.history.delete_branch(id, &a.who).unwrap();
    assert!(a.history.is_deleted_branch(id));
    assert!(!a.history.is_deleted_branch(&unknown));
    let reloaded = History::from_snapshot(&a.history.export_snapshot().unwrap()).unwrap();
    assert!(reloaded.is_deleted_branch(id));
    b.history
        .import(&a.history.export_updates(&since).unwrap())
        .unwrap();
    assert!(b.history.is_deleted_branch(id));
    assert!(!History::new().is_deleted_branch(id));
}

/// A branch deleted in a shared folder leaves it (spec 5.7): each client
/// that wrote a log of it deletes its own once it sees the deletion, and
/// reads the others' no more; a departed client's log stays until a client
/// that cleans up (§4.7) deletes it, as it is, with no takeover (nothing in
/// it is kept). They used to stay for good: the cleanup took a deleted
/// branch's logs over like any other's, asking for a snapshot the session
/// no longer had.
#[test]
fn a_deleted_branch_leaves_the_shared_folder() {
    use bae_sync::{DirConfig, DirTransport};
    use std::time::{Duration, SystemTime};

    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let folder = |cleans: bool| DirConfig {
        poll_interval: Duration::ZERO,
        watch: false,
        inactive_after: cleans.then(|| Duration::from_secs(3600)),
        cleanup_interval: Duration::ZERO,
        cleanup_budget: Duration::MAX,
        ..DirConfig::default()
    };
    let join = |p: Project, name: &str, cleans: bool| {
        let id = ClientId::new(name).unwrap();
        let mut config = SessionConfig::new(id.clone());
        config.hello_interval = None;
        config.min_send_interval = Duration::ZERO;
        (
            p,
            SyncSession::new(config),
            DirTransport::open(dir, id, folder(cleans)).unwrap(),
        )
    };
    let settle = |members: &mut Vec<(Project, SyncSession, DirTransport)>| {
        for _ in 0..12 {
            for (p, s, t) in members.iter_mut() {
                let out = s.pump(&mut p.docs(), t).unwrap();
                assert!(out.errors.is_empty(), "{:?}", out.errors);
                p.lines.refresh(&p.history, &p.line, &mut p.stage).unwrap();
            }
        }
    };
    let mut a = Project::new(base(), "alice");
    let line = a.branch("A");
    a.switch(&Line::Main);
    let (b, c) = (a.copy("bob"), a.copy("carol"));
    let mut members = vec![
        join(a, "alice", false),
        join(b, "bob", false),
        join(c, "carol", false),
    ];
    settle(&mut members);
    // Everyone edits the branch, so everyone has a log of it.
    for (n, (p, ..)) in members.iter_mut().enumerate() {
        p.switch(&line);
        p.edit(set(&layer("title"), "opacity", n as f64));
        p.switch(&Line::Main);
    }
    settle(&mut members);
    let logs = dir
        .join("updates")
        .join(DocKey::in_line(&line, &SublayerId::root()).as_str());
    let log = |who: &str| logs.join(format!("{who}.log"));
    for who in ["alice", "bob", "carol"] {
        assert!(log(who).is_file(), "{who} wrote the branch");
    }

    // Carol leaves; two hours later Bob deletes the branch.
    let (carol, ..) = members.pop().unwrap();
    std::fs::File::options()
        .write(true)
        .open(log("carol"))
        .unwrap()
        .set_modified(SystemTime::now() - Duration::from_secs(2 * 3600))
        .unwrap();
    let Line::Branch(id) = &line else {
        unreachable!()
    };
    let bob = &mut members[1].0;
    bob.history.delete_branch(id, &bob.who).unwrap();
    settle(&mut members);
    assert!(members[0].0.lines.stage(&line).is_none(), "alice saw it");
    assert!(
        !log("alice").exists() && !log("bob").exists(),
        "their own logs went"
    );
    assert!(log("carol").exists(), "a departed client's log stays");

    // Someone who cleans up comes along: Carol's log goes, as it is.
    let mut dave = vec![join(carol.copy("dave"), "dave", true)];
    dave[0].0.history =
        History::from_snapshot(&members[0].0.history.export_snapshot().unwrap()).unwrap();
    settle(&mut dave);
    assert!(!log("carol").exists(), "the cleanup deleted it");
    // Not taken over: no log of the branch is written again. (A cleanup
    // pass in the folder's first scan, before the session saw the
    // deletion, may ask for it; the session does not answer.)
    assert!(!log("dave").exists(), "the branch came back");
    assert_eq!(std::fs::read_dir(&logs).map(|d| d.count()).unwrap_or(0), 0);
}

/// What the hub does with a project directory (its store: a folder peer of
/// the relay, `hello_interval` `None`): a deleted branch's log there is
/// deleted, so a reload does not bring it back.
#[test]
fn a_relays_folder_drops_a_deleted_branch() {
    use bae_sync::{DirConfig, DirTransport, Relay};
    use std::time::{Duration, Instant};

    let store_dir = tempfile::tempdir().unwrap();
    let mut relay = Relay::new(ClientId::new("hub").unwrap());
    let store = DirTransport::open(
        store_dir.path(),
        ClientId::new("hub").unwrap(),
        DirConfig {
            poll_interval: Duration::ZERO,
            watch: false,
            ..DirConfig::default()
        },
    )
    .unwrap();
    let mut store_config = relay.peer_config();
    store_config.hello_interval = None;
    relay.connect_with(Box::new(store), store_config);
    let mut a = Project::new(base(), "alice");
    let mut b = a.copy("bob");
    let mut sa = SyncSession::new(SessionConfig::new(ClientId::new("alice").unwrap()));
    let mut sb = SyncSession::new(SessionConfig::new(ClientId::new("bob").unwrap()));
    let (mut la, ra) = MemoryTransport::pair();
    relay.connect(Box::new(ra));
    let (mut lb, rb) = MemoryTransport::pair();
    relay.connect(Box::new(rb));
    let mut now = Instant::now();
    let mut rounds = |n: usize, a: &mut Project, b: &mut Project, relay: &mut Relay| {
        for _ in 0..n {
            now += Duration::from_secs(6);
            for (p, s, l) in [(&mut *a, &mut sa, &mut la), (&mut *b, &mut sb, &mut lb)] {
                let out = s.pump_at(&mut p.docs(), l, now).unwrap();
                assert!(out.errors.is_empty(), "{:?}", out.errors);
                p.lines.refresh(&p.history, &p.line, &mut p.stage).unwrap();
            }
            relay.pump_at(now);
        }
    };
    let line = a.branch("A");
    a.edit(set(&layer("title"), "opacity", 20.0));
    a.switch(&Line::Main);
    rounds(6, &mut a, &mut b, &mut relay);
    let log = store_dir
        .path()
        .join("updates")
        .join(DocKey::in_line(&line, &SublayerId::root()).as_str())
        .join("hub.log");
    assert!(log.is_file(), "the hub saved the branch");
    let Line::Branch(id) = &line else {
        unreachable!()
    };
    b.history.delete_branch(id, &b.who).unwrap();
    rounds(6, &mut a, &mut b, &mut relay);
    assert!(!log.exists(), "the hub's log of the deleted branch stays");
}

/// Branches on a share without `F_FULLFSYNC` (macOS's SMB client, #1188):
/// saved through the plain sync and loaded back; a disk error from the sync
/// still fails the save.
#[test]
fn branches_save_on_a_share_without_a_full_sync() {
    use bae_model::durable::fallbacks;
    use bae_model::durable::fault::{SyncFault, set_full_sync};
    let dir = tempfile::tempdir().unwrap();
    let mut proj = Project::new(base(), "alice");
    let a = proj.branch("A");
    proj.edit(set(&layer("title"), "opacity", 20.0));
    proj.switch(&Line::Main);
    let before = fallbacks();
    set_full_sync(Some(SyncFault::Unsupported));
    let saved = proj
        .lines
        .save(dir.path(), &proj.history, &proj.line, &proj.stage);
    set_full_sync(None);
    saved.unwrap();
    assert!(fallbacks() > before, "the plain sync was not used");
    proj.history.save(dir.path()).unwrap();
    let history = History::load(dir.path()).unwrap();
    let mut main = fork(
        &proj.stage,
        &ProjectVersion::current(&proj.stage),
        proj.stage.layer_stack(),
    )
    .unwrap();
    let mut lines = Lines::load(dir.path(), &history, &mut main).unwrap();
    let mut line = Line::Main;
    lines.switch(&mut main, &mut line, &a, &history).unwrap();
    assert_eq!(value(&main, &layer("title"), "opacity"), f(20.0));

    set_full_sync(Some(SyncFault::DiskError));
    let failed = proj
        .lines
        .save(dir.path(), &proj.history, &proj.line, &proj.stage);
    set_full_sync(None);
    assert!(failed.is_err(), "a disk error did not fail the save");
}

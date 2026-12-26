//! In which order a frame's nodes are drawn, and how much memory that takes.
//!
//! A composite reads the images of all its layers. Drawn in one go it needs
//! all of them at the same time, each often as large as the frame: 50 layers
//! with an effect took 7 GB at 4K. A frame that would take more than its
//! budget is drawn in parts instead: a few layers of a composite, then those
//! onto its target, whose images are free again for the next few.
//!
//! What fits is drawn as ever: every node of one depth after the other, so
//! that passes of a kind follow one another ([`schedule`]). So are the layers
//! of one part.
//!
//! [`plan`] goes through the frame as the executor and the texture pool will
//! ([`Memory`]), without drawing.

use std::ops::Range;

use bae_gpu::wgpu;
use rustc_hash::FxHashMap;

use super::masks::{PAGE_TEXELS, largest_texels, page_texels, texels_of};
use crate::graph::{CompositeNode, NodeId, NodeKind, OpInput, RenderGraph};
use crate::pool::bucket;

/// One thing to draw: a node, or some layers of a composite.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Step {
    pub node: usize,
    /// The layers of a composite it draws (empty for other nodes).
    pub ops: Range<usize>,
    /// Nothing of the node is drawn before it.
    pub first: bool,
    /// The node's image is done after it.
    pub last: bool,
}

/// What to draw, in order.
#[derive(Debug, Default)]
pub(super) struct Plan {
    pub steps: Vec<Step>,
    /// The bytes the frame's textures are expected to take at most, without
    /// what is drawn before the first step (vectors, masks that stay).
    pub most: u64,
    /// What they may take.
    pub budget: u64,
    /// A composite is drawn in parts.
    pub parts: bool,
    /// [`loose`].
    pub loose: Vec<u64>,
}

/// The nodes `step` reads.
pub(super) fn for_each_read(graph: &RenderGraph, step: &Step, mut f: impl FnMut(NodeId)) {
    match &graph.nodes[step.node].kind {
        NodeKind::Composite(c) => {
            for op in &c.ops[step.ops.clone()] {
                op.for_each_input(&mut f);
            }
        }
        kind => kind.for_each_input(f),
    }
}

/// The size of a texture of `texels`, whatever its shape.
fn in_rows(texels: u64) -> [u32; 2] {
    [1024, texels.div_ceil(1024) as u32]
}

/// By node, the bytes of a source's image that nothing keeps after it was drawn with.
fn loose(graph: &RenderGraph, drawn: &[bool]) -> Vec<u64> {
    (graph.nodes.iter().zip(drawn))
        .map(|(node, drawn)| match &node.kind {
            NodeKind::Source(s) if *drawn => s.source.loose_bytes(&s.request),
            _ => 0,
        })
        .collect()
}

/// The reduced picture a composite's layer may be drawn from ([`super::area`]).
struct Reduced {
    /// Which of its layers.
    op: usize,
    /// Those with the same share it.
    of: u64,
    bytes: u64,
}

/// By node, what its layers may be drawn from besides their images, in their order.
fn reduced(graph: &RenderGraph, drawn: &[bool], loose: &[u64]) -> Vec<Vec<Reduced>> {
    let of = |node: &crate::graph::Node, op: &crate::graph::LayerOp| {
        let OpInput::Image(id) = op.input else {
            return None;
        };
        let input = &graph.nodes[id.index()];
        let scale = input.pixel_scale;
        let texels = |from: f64, to: f64| ((to - from) / scale).ceil().max(0.0) as u32;
        let c = &op.content;
        let size = [
            texels(c.x0, c.x1).min(input.rect.width() + 1),
            texels(c.y0, c.y1).min(input.rect.height() + 1),
        ];
        let bytes = super::area::expected(op, size, scale, node.pixel_scale)?;
        // Layers that show the same picture as it is kept have one texture.
        let of = match &input.kind {
            NodeKind::Source(s) if !s.source.takes_texture() && loose[id.index()] == 0 => {
                s.source.content_hash(s.request.time)
            }
            _ => id.index() as u64,
        };
        Some((of, bytes))
    };
    (graph.nodes.iter().zip(drawn))
        .map(|(node, drawn)| match &node.kind {
            NodeKind::Composite(c) if *drawn => (c.ops.iter().enumerate())
                .filter_map(|(at, op)| {
                    let (of, bytes) = of(node, op)?;
                    Some(Reduced { op: at, of, bytes })
                })
                .collect(),
            _ => Vec::new(),
        })
        .collect()
}

/// How often each node is read by the nodes that are drawn.
pub(super) fn uses(graph: &RenderGraph, drawn: &[bool]) -> Vec<u32> {
    let mut uses = vec![0; graph.nodes.len()];
    for (node, _) in graph.nodes.iter().zip(drawn).filter(|(_, d)| **d) {
        node.kind.for_each_input(|id| uses[id.index()] += 1);
    }
    uses
}

/// The order the nodes execute in: by dependency depth (one more than the
/// deepest node a node reads), then by kind, so independent passes of one kind
/// follow one another (the fills of every layer, the effects of many layers,
/// the composites of many precomps) and the GPU does not wait for one to
/// finish before starting the next, as it must for a pass that reads the one
/// before. Inputs always come first: graphs are built inputs first. What a part of an
/// effect reads ([`crate::graph::NodePart`]) comes after the part before, whose
/// pictures are free again then.
fn schedule(graph: &RenderGraph) -> Vec<usize> {
    let mut level = vec![0u32; graph.nodes.len()];
    // The least a node's level can be, and that of outside each effect's parts.
    let (mut least, mut outside) = (0, Vec::new());
    for (index, node) in graph.nodes.iter().enumerate() {
        let mut deepest = None;
        node.kind.for_each_input(|id| {
            deepest = deepest.max(Some(level[id.index()]));
        });
        level[index] = deepest.map_or(0, |l| l + 1).max(least);
        if let NodeKind::Effect(fx) = &node.kind
            && let Some(part) = fx.part
        {
            if part.before.is_none() {
                outside.push(least);
            }
            least = match part.last {
                true => outside.pop().unwrap_or(0),
                false => level[index] + 1,
            };
        }
    }
    let rank = |kind: &NodeKind| match kind {
        NodeKind::Mask(_) => 0,
        NodeKind::Fill(_) => 1,
        NodeKind::Source(_) => 2,
        NodeKind::Mix(_) => 3,
        NodeKind::Effect(_) => 4,
        NodeKind::DepthBlur(_) => 5,
        NodeKind::ShadowMap(_) => 6,
        NodeKind::Mesh(_) => 7,
        NodeKind::Sky(_) => 8,
        NodeKind::Composite(_) => 9,
    };
    let mut order: Vec<usize> = (0..graph.nodes.len()).collect();
    order.sort_by_key(|&i| {
        let node = &graph.nodes[i];
        let effect = match &node.kind {
            NodeKind::Effect(fx) => fx.instance.effect.as_str(),
            _ => "",
        };
        (level[i], rank(&node.kind), effect, i)
    });
    order
}

/// What a texture of the pool is for: only those of one use take each other's
/// place.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Use {
    /// Only drawn into, without storage access.
    Target,
    /// Written by compute passes too.
    Written,
    /// A mask.
    Mask,
    /// What a mask is drawn through: its coverage and that resolved.
    Through,
    /// A source's own image that nothing keeps ([`crate::LayerSource::loose_bytes`]), not
    /// one of the pool. Its size is its bytes.
    Loose,
}

/// A texture of the pool: its use and size.
type Kind = (Use, [u32; 2]);

/// The textures a frame holds.
#[derive(Clone, Default)]
struct Memory {
    /// Reads still to come, by node.
    uses: Vec<u32>,
    /// The node whose texture a node's image is in, by node.
    holder: Vec<usize>,
    /// Images in a node's texture, by node.
    images: Vec<u32>,
    free: FxHashMap<Kind, u32>,
    /// Bytes of all textures, of those in use, and the most there were.
    bytes: u64,
    used: u64,
    most: u64,
}

impl Memory {
    fn forget_free(&mut self) {
        self.free.clear();
        self.bytes = self.used;
        self.most = self.used;
    }
}

struct Planner<'a> {
    graph: &'a RenderGraph,
    /// Neither left out nor found in a cache, by node.
    drawn: &'a [bool],
    needed: &'a [bool],
    /// Whether a composite's layer needs a copy of what is below it.
    backdrop: &'a dyn Fn(&CompositeNode, usize) -> bool,
    texel: u64,
    /// Masks are drawn with what reads them, not before the first step: the texels of a
    /// page of them ([`mask_page`]).
    masks: Option<u64>,
    /// [`reduced`].
    reduced: Vec<Vec<Reduced>>,
    budget: u64,
    /// Position in [`schedule`], by node.
    place: Vec<usize>,
    /// By node: in a step already.
    planned: Vec<bool>,
    memory: Memory,
    plan: Plan,
}

/// The steps of `graph`'s frame. `needed` nodes are drawn or, without
/// `drawn`, taken from a cache. `masks`: they are drawn as any other node, in pages of so
/// many texels (else they are there already).
pub(super) fn plan(
    graph: &RenderGraph,
    needed: &[bool],
    drawn: &[bool],
    format: wgpu::TextureFormat,
    budget: Budget,
    masks: Option<u64>,
    backdrop: &dyn Fn(&CompositeNode, usize) -> bool,
) -> Plan {
    let nodes = graph.nodes.len();
    let texel = u64::from(format.block_copy_size(None).unwrap_or(8));
    let order = schedule(graph);
    let mut place = vec![0; nodes];
    for (at, &node) in order.iter().enumerate() {
        place[node] = at;
    }
    let loose = loose(graph, drawn);
    let mut planner = Planner {
        reduced: reduced(graph, drawn, &loose),
        graph,
        drawn,
        needed,
        backdrop,
        texel,
        masks,
        budget: 0,
        place,
        planned: vec![false; nodes],
        memory: Memory {
            uses: uses(graph, drawn),
            holder: (0..nodes).collect(),
            images: vec![0; nodes],
            ..Memory::default()
        },
        plan: Plan {
            loose,
            ..Plan::default()
        },
    };
    let all: Vec<usize> = order.into_iter().filter(|&n| needed[n]).collect();
    let largest = all.iter().map(|&n| planner.bytes(planner.kind(n))).max();
    let (whole, part) = budget.for_images(largest.unwrap_or(0));
    let steps: Vec<Step> = all.iter().map(|&n| planner.whole(n)).collect();
    let in_one_go = planner.most(&steps);
    if in_one_go <= whole {
        return Plan {
            steps,
            most: in_one_go,
            loose: planner.plan.loose,
            ..Plan::default()
        };
    }
    let start = planner.memory.clone();
    planner.budget = part;
    planner.plan.budget = part;
    // Nodes drawn though nothing here reads them.
    let mut read = vec![false; nodes];
    planner.collect(&[graph.output.index()], &mut read);
    let other: Vec<usize> = all.iter().copied().filter(|&n| !read[n]).collect();
    for node in other {
        planner.draw(&[node]);
    }
    planner.draw(&[graph.output.index()]);
    // Parts cost a little time each. They have to give something for it: where
    // many layers show the same few images, or each part needs textures of
    // other sizes and the pool keeps them all, they do not.
    planner.memory = start;
    let kept = planner.most(&planner.plan.steps);
    let (part_most, spare) = (planner.plan.most.max(part), budget.spare);
    let takes = kept.min(part_most.saturating_add(spare));
    let enough = match in_one_go > budget.too_much {
        true => in_one_go,
        false => in_one_go / 4 * 3,
    };
    if budget.must_save && takes >= enough {
        return Plan {
            steps,
            most: in_one_go,
            loose: planner.plan.loose,
            ..Plan::default()
        };
    }
    planner.plan
}

impl Planner<'_> {
    /// The texture `node` draws into.
    fn kind(&self, node: usize) -> Option<Kind> {
        if !self.drawn[node] {
            return None;
        }
        let n = &self.graph.nodes[node];
        let of = match &n.kind {
            NodeKind::Composite(_) | NodeKind::Fill(_) => Use::Target,
            NodeKind::Source(s) if !s.source.takes_texture() => {
                let bytes = self.plan.loose[node];
                return (bytes > 0).then(|| (Use::Loose, in_rows(bytes)));
            }
            NodeKind::Mask(m) if self.masks.is_some() && !m.rasters.is_empty() => {
                return Some((Use::Mask, in_rows(texels_of(m))));
            }
            NodeKind::Mask(_) | NodeKind::ShadowMap(_) => return None,
            NodeKind::Source(s) if let Some(size) = s.source.whole_texture(&s.request) => {
                return Some((Use::Written, size.map(bucket)));
            }
            _ => Use::Written,
        };
        Some((of, [bucket(n.rect.width()), bucket(n.rect.height())]))
    }

    fn bytes(&self, kind: Option<Kind>) -> u64 {
        kind.map_or(0, |(of, [w, h])| {
            let texel = match of {
                Use::Target | Use::Written => self.texel,
                Use::Mask => 2,
                Use::Through => 6,
                Use::Loose => 1,
            };
            u64::from(w) * u64::from(h) * texel
        })
    }

    /// The node whose image composite `node` hands on, or draws onto: that of
    /// its first layer, where it only copies it.
    fn onto(&self, node: usize, memory: &Memory) -> Option<usize> {
        let n = &self.graph.nodes[node];
        let NodeKind::Composite(c) = &n.kind else {
            return None;
        };
        let op = c.ops.first()?;
        let OpInput::Image(id) = op.input else {
            return None;
        };
        let input = &self.graph.nodes[id.index()];
        let own = c.ops.len() == 1
            || memory.uses[id.index()] == 1
                && matches!(input.kind, NodeKind::Composite(_))
                && memory.images[memory.holder[id.index()]] == 1;
        (own && super::copies(n, op) && input.rect == n.rect && input.pixel_scale == n.pixel_scale)
            .then_some(id.index())
    }

    fn take(&self, memory: &mut Memory, kind: Kind) {
        let bytes = self.bytes(Some(kind));
        match memory.free.get_mut(&kind) {
            Some(free) if *free > 0 => *free -= 1,
            _ => memory.bytes += bytes,
        }
        memory.used += bytes;
        memory.most = memory.most.max(memory.bytes);
    }

    fn give(&self, memory: &mut Memory, kind: Kind) {
        *memory.free.entry(kind).or_default() += 1;
        memory.used -= self.bytes(Some(kind));
    }

    /// What `step` takes and gives back.
    fn run(&self, memory: &mut Memory, step: &Step) {
        let node = step.node;
        if !self.drawn[node] {
            return;
        }
        let kind = self.kind(node);
        if step.first
            && let Some(kind) = kind
        {
            match self.onto(node, memory) {
                Some(input) => {
                    memory.holder[node] = memory.holder[input];
                    memory.images[memory.holder[node]] += 1;
                }
                None => {
                    self.take(memory, kind);
                    memory.images[node] = 1;
                }
            }
        }
        let besides = match (&self.graph.nodes[node].kind, kind) {
            (NodeKind::Composite(c), Some((_, size))) => (step.ops.clone())
                .any(|op| (self.backdrop)(c, op))
                .then_some((Use::Written, size)),
            (NodeKind::Effect(_), Some(kind)) => Some(kind),
            // Converted: the image as it was decoded.
            (NodeKind::Source(_), Some((Use::Target | Use::Written, _))) => {
                let bytes = self.plan.loose[node];
                (bytes > 0).then(|| (Use::Loose, in_rows(bytes)))
            }
            // Its page is drawn with others in it.
            (NodeKind::Mask(m), Some(_)) => {
                let page = self.masks.unwrap_or(PAGE_TEXELS);
                Some((Use::Through, in_rows(page.max(largest_texels(m)))))
            }
            _ => None,
        };
        // A picture as it is kept, all of which its effect gets.
        let input = match &self.graph.nodes[node].kind {
            NodeKind::Effect(fx) => match &self.graph.nodes[fx.input.index()].kind {
                NodeKind::Source(s) if s.source.hands_out_kept() => {
                    let [w, h] = s.source.bounds().size();
                    Some((Use::Target, [bucket(w), bucket(h)]))
                }
                _ => None,
            },
            _ => None,
        };
        // All at the same time, whatever part of the composite they are for.
        let reduced = self.reduced(step);
        let reduced = (reduced > 0).then(|| (Use::Loose, in_rows(reduced)));
        let besides: Vec<Kind> = (besides.into_iter().chain(input).chain(reduced)).collect();
        besides.iter().for_each(|kind| self.take(memory, *kind));
        besides.iter().for_each(|kind| self.give(memory, *kind));
        for_each_read(self.graph, step, |id| {
            let uses = &mut memory.uses[id.index()];
            *uses = uses.saturating_sub(1);
            if *uses > 0 {
                return;
            }
            let holder = memory.holder[id.index()];
            let images = &mut memory.images[holder];
            if *images > 0 {
                *images -= 1;
                if *images == 0
                    && let Some(kind) = self.kind(holder)
                {
                    self.give(memory, kind);
                }
            }
        });
    }

    /// Bytes of the reduced pictures `step` makes.
    fn reduced(&self, step: &Step) -> u64 {
        let all = &self.reduced[step.node];
        let at = |op: usize| all.partition_point(|r| r.op < op);
        let mut seen = rustc_hash::FxHashSet::default();
        all[at(step.ops.start)..at(step.ops.end)]
            .iter()
            .filter(|r| seen.insert(r.of))
            .map(|r| r.bytes)
            .sum()
    }

    fn whole(&self, node: usize) -> Step {
        let ops = match &self.graph.nodes[node].kind {
            NodeKind::Composite(c) => 0..c.ops.len(),
            _ => 0..0,
        };
        Step {
            node,
            ops,
            first: true,
            last: true,
        }
    }

    /// The most `steps` take with every texture kept for the later ones.
    fn most(&self, steps: &[Step]) -> u64 {
        let mut memory = self.memory.clone();
        for step in steps {
            self.run(&mut memory, step);
        }
        memory.most
    }

    /// What the next part may take, with what is held through it: at least half
    /// a part's worth of its own, or images that many layers show would leave
    /// room for one layer at a time.
    fn room(&self) -> u64 {
        self.budget.max(self.memory.used + self.budget / 2)
    }

    /// Memory after `nodes` and then `step`, if they never take more than there
    /// is [`Self::room`] for. (What earlier parts left free does not count: the
    /// pool gives it up when it is of no use.)
    fn fits(&self, before: &Memory, nodes: &[usize], step: Option<&Step>) -> Option<Memory> {
        let mut memory = before.clone();
        memory.forget_free();
        let steps = nodes.iter().map(|&n| self.whole(n));
        let room = self.room();
        for step in steps.chain(step.cloned()) {
            self.run(&mut memory, &step);
            if memory.most > room {
                return None;
            }
        }
        Some(memory)
    }

    /// The nodes still to be drawn before `roots` and those themselves, in the
    /// usual order.
    fn collect(&self, roots: &[usize], seen: &mut [bool]) -> Vec<usize> {
        let mut found = Vec::new();
        let mut open = roots.to_vec();
        while let Some(node) = open.pop() {
            if seen[node] || self.planned[node] || !self.needed[node] {
                continue;
            }
            seen[node] = true;
            found.push(node);
            if self.drawn[node] {
                let kind = &self.graph.nodes[node].kind;
                kind.for_each_input(|id| open.push(id.index()));
            }
        }
        found.sort_by_key(|&n| self.place[n]);
        found
    }

    fn commit(&mut self, step: Step) {
        let mut memory = std::mem::take(&mut self.memory);
        memory.forget_free();
        self.run(&mut memory, &step);
        self.plan.most = self.plan.most.max(memory.most);
        self.memory = memory;
        self.planned[step.node] = true;
        self.plan.parts |= !step.last;
        self.plan.steps.push(step);
    }

    /// Commits what [`Self::fits`] went through.
    fn commit_all(&mut self, memory: Memory, nodes: &[usize], step: Option<Step>) {
        self.plan.most = self.plan.most.max(memory.most);
        self.memory = memory;
        for &node in nodes {
            self.planned[node] = true;
            self.plan.steps.push(self.whole(node));
        }
        if let Some(step) = step {
            self.planned[step.node] = true;
            self.plan.parts |= !step.last;
            self.plan.steps.push(step);
        }
    }

    /// Plans `roots` and all they are made from. (A comp can have thousands of adjustment
    /// layers, each made from the one below it: nothing here calls itself.)
    fn draw(&mut self, roots: &[usize]) {
        let mut open = vec![Open::Draw(roots.to_vec())];
        while let Some(next) = open.pop() {
            match next {
                Open::Draw(roots) => self.draw_or_open(&roots, &mut open),
                Open::Commit(step) => self.commit(step),
                Open::Parts(parts) => self.parts(parts, &mut open),
            }
        }
    }

    /// Plans `roots`, if they fit; else what they take one after the other goes on `open`,
    /// the first last.
    fn draw_or_open(&mut self, roots: &[usize], open: &mut Vec<Open>) {
        let mut seen = vec![false; self.graph.nodes.len()];
        let nodes = self.collect(roots, &mut seen);
        if nodes.is_empty() {
            return;
        }
        if let Some(memory) = self.fits(&self.memory, &nodes, None) {
            return self.commit_all(memory, &nodes, None);
        }
        let [root] = *roots else {
            open.extend(roots.iter().rev().map(|&root| Open::Draw(vec![root])));
            return;
        };
        match &self.graph.nodes[root].kind {
            NodeKind::Composite(c) if in_parts(c) => open.push(Open::Parts(Parts {
                node: root,
                ops: c.ops.len(),
                from: 0,
                guess: 4,
                step: 4,
            })),
            kind => {
                open.push(Open::Commit(self.whole(root)));
                let inputs = open.len();
                kind.for_each_input(|id| open.push(Open::Draw(vec![id.index()])));
                open[inputs..].reverse();
            }
        }
    }

    /// Composites `parts.node`, as many of its layers at a time as fit; before one that takes
    /// more by itself, what it is made from is drawn.
    fn parts(&mut self, parts: Parts, open: &mut Vec<Open>) {
        let Parts {
            node,
            ops,
            mut from,
            mut guess,
            mut step,
        } = parts;
        while from < ops {
            let part = |to: usize| Step {
                node,
                ops: from..to,
                first: from == 0,
                last: to == ops,
            };
            let reads = |to: usize| {
                let mut read = Vec::new();
                for_each_read(self.graph, &part(to), |id| read.push(id.index()));
                read
            };
            let attempt = |to: usize| {
                let mut seen = vec![false; self.graph.nodes.len()];
                let nodes = self.collect(&reads(to), &mut seen);
                let memory = self.fits(&self.memory, &nodes, Some(&part(to)))?;
                Some((memory, nodes, to))
            };
            // The most that fit: between `best` and `over`.
            let (mut best, mut over) = (None, ops + 1);
            let mut to = (from + guess).min(ops);
            loop {
                match attempt(to) {
                    Some(fits) => best = Some(fits),
                    None => over = to,
                }
                let fits = best.as_ref().map_or(from, |b| b.2);
                if over - fits <= 1 {
                    break;
                }
                to = match over > ops {
                    true => (fits + step).min(ops),
                    false => fits + (over - fits) / 2,
                };
                step *= 2;
            }
            let Some((memory, nodes, to)) = best else {
                // One layer that takes more by itself.
                open.push(Open::Parts(Parts {
                    from: from + 1,
                    guess: 1,
                    step: 1,
                    ..parts
                }));
                open.push(Open::Commit(part(from + 1)));
                open.push(Open::Draw(reads(from + 1)));
                return;
            };
            // Layers reading the same image (a matte, a pre-comp) go
            // together, if that makes the part only a little smaller:
            // it would be held until the next.
            let mut cut = (memory, nodes, to);
            let least = self.memory.used.max(self.bytes(self.kind(node)));
            let mut back = if to < ops { to } else { 0 };
            while cut.0.used > least && back > from + ((to - from) * 3).div_ceil(4) {
                back -= 1;
                if let Some(other) = attempt(back)
                    && other.0.used < cut.0.used
                {
                    cut = other;
                }
            }
            let (memory, nodes, to) = cut;
            let last = part(to);
            // The next is likely to hold as many.
            (guess, step) = (to - from, 1);
            self.commit_all(memory, &nodes, Some(last));
            from = to;
        }
    }
}

/// What [`Planner::draw`] has still to do.
enum Open {
    /// These nodes, and what they are made from.
    Draw(Vec<usize>),
    /// A step: what it reads is drawn.
    Commit(Step),
    /// The rest of a composite.
    Parts(Parts),
}

/// A composite drawn some layers at a time: those from `from` on are left.
#[derive(Clone, Copy)]
struct Parts {
    node: usize,
    ops: usize,
    from: usize,
    /// How many are tried first, and how many more next.
    guess: usize,
    step: usize,
}

/// Whether `c` can be drawn a few layers at a time. Lit layers read the
/// pictures of all that cast shadows on them, planes the depth of the models
/// around them.
fn in_parts(c: &CompositeNode) -> bool {
    c.ops.len() > 1
        && c.ops.iter().all(|op| {
            op.occlusion.is_none()
                && (op.lighting.as_ref())
                    .is_none_or(|l| l.shadow_map.is_none() && l.caster_images().next().is_none())
        })
}

/// What a frame's textures may take, and a part's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Budget {
    whole: u64,
    part: u64,
    /// Whether they are never less than a few of the frame's largest images.
    least: bool,
    /// Parts are drawn only where they save memory.
    must_save: bool,
    /// What the pool keeps besides between frames ([`crate::pool::TexturePool::spare`]).
    spare: u64,
    /// A frame that takes more in one go is drawn in parts if that saves
    /// anything.
    too_much: u64,
}

impl Budget {
    fn exactly(bytes: u64) -> Self {
        Self {
            whole: bytes,
            part: bytes,
            least: false,
            must_save: false,
            spare: 0,
            too_much: u64::MAX,
        }
    }

    /// An eighth of the GPU memory BAE may use (`limit`), but 512 MiB at most
    /// where the GPU shares its memory with everything else. A card with
    /// memory of its own draws in one go what fits there.
    fn of(limit: u64, own_memory: bool, spare: u64) -> Self {
        let whole = match own_memory {
            true => limit / 8,
            false => (limit / 8).min(512 << 20),
        };
        Self {
            whole,
            part: match own_memory {
                true => whole,
                // Fewer layers at a time are drawn as fast, and layers that
                // differ in size, which share no textures, take less.
                false => whole.min(256 << 20),
            },
            least: true,
            must_save: true,
            spare,
            too_much: limit / 4 * 3,
        }
    }

    /// For a frame whose largest image has `largest` bytes: a part takes 16 of
    /// those if it may, and at least four, as every part loads and stores the
    /// composite's target.
    fn for_images(self, largest: u64) -> (u64, u64) {
        if !self.least {
            return (self.whole, self.part);
        }
        let part = self.part.max((16 * largest).min(self.whole));
        (self.whole.max(4 * largest), part.max(4 * largest))
    }
}

/// What a frame on `gpu` may take before it is drawn in parts.
/// `BAE_FRAME_MEMORY`: MiB instead, or `off` to draw every frame in one go.
/// `spare`: what the pool keeps of them besides between frames.
/// `idle`: bytes it has ready for textures.
pub(super) fn budget(gpu: &bae_gpu::GpuContext, spare: u64, idle: u64) -> Budget {
    static SET: std::sync::OnceLock<Option<u64>> = std::sync::OnceLock::new();
    let set = SET.get_or_init(|| set_budget(&std::env::var("BAE_FRAME_MEMORY").ok()?));
    match crate::testing::frame_budget().or(*set) {
        Some(bytes) => Budget {
            must_save: crate::testing::parts_must_save(),
            ..Budget::exactly(bytes)
        },
        None => {
            let squeezed = SQUEEZED.load(std::sync::atomic::Ordering::Relaxed);
            let [limit, used, _] = gpu_memory();
            let own_memory = gpu.adapter_info().device_type == wgpu::DeviceType::DiscreteGpu;
            let budget = Budget::of(limit >> squeezed, own_memory, spare >> squeezed);
            // Others have the rest: caches, decoders, and the other renderers, of which
            // the preview has two that draw at a time.
            let free = (limit + idle).saturating_sub(used);
            Budget {
                too_much: budget.too_much.min(free / 2),
                ..budget
            }
        }
    }
}

/// How often a frame's share was halved because the card had no memory for it
/// ([`squeeze`]).
static SQUEEZED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Frames take a half, a quarter … of what they may otherwise: `times` halvings.
pub(crate) fn squeeze(times: u32) {
    SQUEEZED.store(times, std::sync::atomic::Ordering::Relaxed);
}

fn set_budget(value: &str) -> Option<u64> {
    match value.trim() {
        "off" => Some(u64::MAX),
        mib => mib.parse::<u64>().ok()?.checked_mul(1 << 20),
    }
}

/// Bytes of GPU memory BAE may use.
pub(super) fn gpu_limit() -> u64 {
    gpu_memory()[0]
}

/// The memory of a machine whose GPU has none of its own; `None`: it has.
pub(super) fn shared_memory(gpu: &bae_gpu::GpuContext) -> Option<u64> {
    let own = gpu.adapter_info().device_type == wgpu::DeviceType::DiscreteGpu;
    bae_platform::memory::total_bytes().filter(|_| !own)
}

/// What of `spare` an export keeps on a machine with `all` memory for everything: a frame
/// takes `need` of the pool, which has `pool` bytes now.
pub(super) fn spare_now(spare: u64, all: u64, pool: u64, need: u64) -> u64 {
    let [_, used, beside] = gpu_memory();
    spare_beside(spare, all, (used + beside).saturating_sub(pool) + need)
}

/// `spare`, as far as it stays within seven sixteenths of `all` memory with the `rest` BAE
/// needs, but some always: on a Mac of 16 GB 50 frames of a 4K60 project of 80 layers took
/// 5.5 s with 4.7 and with 2 GB, 5.8 s with 1 GB, 6.7 s with a half.
fn spare_beside(spare: u64, all: u64, rest: u64) -> u64 {
    let room = (all / 16 * 7).saturating_sub(rest);
    spare.min(room.max(all / 32))
}

/// Bytes of GPU memory BAE may use (less while other programs need theirs), those it
/// uses, and what else it has of the same memory where the GPU has none of its own. Asking
/// the system takes as long as drawing a few layers, so it is asked once a second.
fn gpu_memory() -> [u64; 3] {
    use std::time::{Duration, Instant};
    static LAST: parking_lot::Mutex<Option<(Instant, [u64; 3])>> = parking_lot::Mutex::new(None);
    let mut last = LAST.lock();
    if let Some((at, memory)) = *last
        && at.elapsed() < Duration::from_secs(1)
    {
        return memory;
    }
    #[cfg(feature = "media")]
    let memory = bae_media::memory::gpu_memory().map(|memory| {
        [
            memory.limit(),
            memory.used,
            memory.beside.unwrap_or_default(),
        ]
    });
    #[cfg(not(feature = "media"))]
    let memory = None;
    let memory = memory.unwrap_or([4 << 30, 0, 0]);
    *last = Some((Instant::now(), memory));
    memory
}

/// Texels of a page of masks. More on a card with memory of its own, as far as it has
/// room now: what BAE may use and does not, and the `idle` bytes it has ready for textures;
/// an eighth of all at most, as a frame ([`Budget::of`]).
pub(super) fn mask_page(gpu: &bae_gpu::GpuContext, idle: u64) -> u64 {
    // (Tests draw small frames in parts.)
    if let Some(bytes) = crate::testing::frame_budget() {
        return (bytes / 24).clamp(256 * 256, PAGE_TEXELS);
    }
    if gpu.adapter_info().device_type != wgpu::DeviceType::DiscreteGpu {
        return PAGE_TEXELS;
    }
    let [limit, used, _] = gpu_memory();
    page_texels((limit + idle).saturating_sub(used).min(limit / 8))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIB: u64 = 1 << 20;

    /// A Mac's textures for the next frame give way to what else BAE needs.
    #[test]
    fn an_export_keeps_less_the_more_it_uses_of_a_shared_memory() {
        let gib = 1024 * MIB;
        for (rest, spare) in [(0, 2048), (5 * gib, 2048), (6 * gib, 1024), (9 * gib, 512)] {
            assert_eq!(spare_beside(2 * gib, 16 * gib, rest), spare * MIB, "{rest}");
        }
        assert_eq!(spare_beside(8 * gib, 64 * gib, 20 * gib), 8 * gib);
        assert_eq!(spare_beside(0, 16 * gib, 0), 0);
    }

    #[test]
    fn a_card_with_its_own_memory_draws_more_in_one_go() {
        // A 4K image, a 1080p one.
        let (large, small) = (64 * MIB, 16 * MIB);
        let shared = Budget::of(9700 * MIB, false, 0);
        assert_eq!(shared.for_images(large), (512 * MIB, 512 * MIB));
        assert_eq!(shared.for_images(small), (512 * MIB, 256 * MIB));
        let card = Budget::of(28 * 1024 * MIB, true, 0);
        assert_eq!(card.for_images(large), (3584 * MIB, 3584 * MIB));
        // Little memory: never less than four images.
        assert_eq!(
            Budget::of(1024 * MIB, false, 0).for_images(large).1,
            256 * MIB
        );
        assert_eq!(
            Budget::of(800 * MIB, true, 0).for_images(large).0,
            256 * MIB
        );
    }

    #[test]
    fn the_environment_sets_or_lifts_it() {
        assert_eq!(set_budget("256"), Some(256 * MIB));
        assert_eq!(set_budget("off"), Some(u64::MAX));
        assert_eq!(set_budget(""), None);
        assert_eq!(set_budget("lots"), None);
    }
}

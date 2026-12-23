//! Undo and redo of random histories: of one person's alone, any way up and
//! down leads through the same states; with somebody else editing the same
//! places, both see the same after every exchange, and nobody's undo takes away
//! what the other made.

use bae_model::{AuthorId, CommandRegistry, PrimPath, Stage, SublayerId};
use serde_json::{Value as Json, json};

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Rng(0x9e37_79b9_7f4a_7c15u64.wrapping_mul(seed))
    }

    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

fn root() -> SublayerId {
    SublayerId::root()
}

struct Person {
    stage: Stage,
    reg: CommandRegistry,
    who: AuthorId,
}

impl Person {
    fn new(name: &str) -> Self {
        Person {
            stage: Stage::new(),
            reg: CommandRegistry::with_builtins(),
            who: AuthorId::new(&format!("user:{name}")).unwrap(),
        }
    }

    fn run(&mut self, id: &str, params: Json) -> bool {
        let done = self.reg.execute(&mut self.stage, &self.who, id, params);
        done.is_ok()
    }

    /// One random edit; few names, so they meet. Whether it was possible.
    fn edit(&mut self, rng: &mut Rng) -> bool {
        let paths: Vec<PrimPath> = self
            .stage
            .sublayer(&root())
            .unwrap()
            .paths()
            .cloned()
            .collect();
        let name = ["a", "b", "c", "d"][rng.below(4)];
        let pick = (!paths.is_empty()).then(|| paths[rng.below(paths.len())].clone());
        let place = |rng: &mut Rng| match &pick {
            Some(path) if rng.below(3) > 0 => format!("{path}/{name}"),
            _ => format!("/{name}"),
        };
        match (rng.below(12), &pick) {
            (0..=4, _) | (_, None) => {
                let ty = ["Layer", "Folder", "Mask"][rng.below(3)];
                let path = place(rng);
                self.run("prim.create", json!({"path": path, "prim_type": ty}))
            }
            (5..=6, Some(path)) => self.run("prim.delete", json!({"path": path})),
            (7, Some(path)) => self.run("prim.rename", json!({"path": path, "name": name})),
            (8..=9, Some(from)) => {
                let into = &paths[rng.below(paths.len())];
                let to = format!("{into}/{}", from.name());
                self.run(
                    "prim.move",
                    json!({"from": from, "to": to, "index": rng.below(3)}),
                )
            }
            (_, Some(path)) => {
                let value = json!({"type": "float", "value": rng.below(1000)});
                let attr = ["opacity", "x"][rng.below(2)];
                self.run(
                    "attr.set",
                    json!({"path": path, "attr": attr, "value": value}),
                )
            }
        }
    }

    fn state(&self) -> String {
        serde_json::to_string(&self.stage.sublayer(&root()).unwrap().to_trees()).unwrap()
    }

    fn takes(&mut self, other: &Person) {
        let has = self.stage.sublayer(&root()).unwrap().version();
        let layer = other.stage.sublayer(&root()).unwrap();
        let update = layer.export_updates(&has).unwrap();
        self.stage.import_updates(&root(), &update).unwrap();
    }
}

/// `state` as somebody who opens the project sees it.
fn read_anew(who: &Person) -> String {
    let layer = who.stage.sublayer(&root()).unwrap();
    let mut fresh = Person::new("fresh");
    let all = layer.export_snapshot().unwrap();
    fresh.stage.import_updates(&root(), &all).unwrap();
    fresh.state()
}

#[test]
fn one_persons_history_leads_through_the_same_states() {
    for seed in 1..=150 {
        let mut rng = Rng::new(seed);
        let mut me = Person::new("me");
        let mut states = vec![me.state()];
        for _ in 0..25 {
            let before = me.state();
            if me.edit(&mut rng) && me.state() != before {
                states.push(me.state());
            } else {
                assert_eq!(me.state(), before);
            }
        }
        // Down once: a step that changed nothing to be seen is one, too.
        let mut all = vec![me.state()];
        while me.stage.undo(&me.who.clone()).is_some() {
            all.push(me.state());
        }
        all.reverse();
        let mut seen = all.clone();
        seen.dedup();
        assert_eq!(seen, states, "seed {seed}");
        let states = all;
        let mut at = 0;
        for step in 0..120 {
            // Mostly on in one direction, at times the other.
            let up = (step / 20 % 2 == 1) == (rng.below(5) > 0);
            let moved = if up {
                me.stage.undo(&me.who.clone())
            } else {
                me.stage.redo(&me.who.clone())
            };
            match moved {
                Some(_) if up => at -= 1,
                Some(_) => at += 1,
                None => assert_eq!(at, if up { 0 } else { states.len() - 1 }),
            }
            assert_eq!(me.state(), states[at], "seed {seed}, step {step}, at {at}");
        }
        assert_eq!(read_anew(&me), me.state(), "seed {seed}");
    }
}

#[test]
fn two_people_see_the_same_whatever_they_undo() {
    for seed in 1..=150 {
        let mut rng = Rng::new(seed);
        let mut both = [Person::new("a"), Person::new("b")];
        for round in 0..25 {
            for me in &mut both {
                for _ in 0..rng.below(4) {
                    match rng.below(6) {
                        0..=1 => _ = me.stage.undo(&me.who.clone()),
                        2 => _ = me.stage.redo(&me.who.clone()),
                        _ => _ = me.edit(&mut rng),
                    }
                }
            }
            // One hears of the other's, or both do.
            let [a, b] = &mut both;
            match rng.below(3) {
                0 => a.takes(b),
                1 => b.takes(a),
                _ => {
                    a.takes(b);
                    b.takes(a);
                    a.takes(b);
                    b.takes(a);
                    assert_eq!(a.state(), b.state(), "seed {seed}, round {round}");
                    assert_eq!(read_anew(a), a.state(), "seed {seed}, round {round}");
                }
            }
        }
    }
}

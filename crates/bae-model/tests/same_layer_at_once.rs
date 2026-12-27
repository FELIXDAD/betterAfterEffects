//! Several programs have one project open at once and write into one sublayer: agents that
//! go by the same name (`agent/claude-code` for every session of Claude Code). Each saves what
//! it did, and nothing of it is lost: not when the others save after it, not when they have
//! had the project open for hours, not when one is gone before it saw what the others did.

use std::path::{Path, PathBuf};

use bae_model::{AuthorId, CommandRegistry, PrimPath, Project, SublayerId};
use serde_json::{Value as Json, json};

fn at(path: &str) -> PrimPath {
    PrimPath::new(path).unwrap()
}

/// A program with the project open.
struct Program {
    project: Project,
    author: AuthorId,
}

impl Program {
    /// Opens the project like `bae mcp`: what people who are gone left there twice is one.
    fn open(path: &Path) -> Self {
        let mut project = Project::open(path).unwrap();
        project.stage.join_left_twins();
        project.stage.set_names_apart(true);
        let author = AuthorId::new("agent:claude-code").unwrap();
        Program { project, author }
    }

    fn run(&mut self, command: &str, params: Json) {
        let layer = SublayerId::new("agent/claude-code").unwrap();
        let stage = &mut self.project.stage;
        if stage.sublayer(&layer).is_none() {
            stage.create_sublayer(layer.clone(), 0).unwrap();
        }
        stage.set_edit_target(&layer).unwrap();
        CommandRegistry::with_builtins()
            .execute(stage, &self.author, command, params)
            .unwrap_or_else(|e| panic!("{command}: {e}"));
    }

    /// Makes the comp `name` with a layer in it, and saves.
    fn comp(&mut self, name: &str) {
        let comp = format!("/comps/{name}");
        self.run("prim.create", json!({"path": comp, "prim_type": "Comp"}));
        let layer = format!("{comp}/layer");
        self.run("prim.create", json!({"path": layer, "prim_type": "Layer"}));
        self.project.save().unwrap();
    }

    /// Puts the layer `name` into a comp that was there before, and saves.
    fn layer(&mut self, name: &str) {
        let path = format!("/comps/old/{name}");
        self.run("prim.create", json!({"path": path, "prim_type": "Layer"}));
        self.project.save().unwrap();
    }

    fn sees(&self, path: &str) -> bool {
        self.project.stage.has_prim(&at(path))
    }
}

/// A project with the comp `old`, in a sublayer of a person.
fn film(dir: &Path) -> PathBuf {
    let path = dir.join("Film.bae");
    let mut project = Project::new();
    let user = AuthorId::new("user:a").unwrap();
    for (path, prim_type) in [("/comps", "Folder"), ("/comps/old", "Comp")] {
        CommandRegistry::with_builtins()
            .execute(
                &mut project.stage,
                &user,
                "prim.create",
                json!({"path": path, "prim_type": prim_type}),
            )
            .unwrap();
    }
    project.save_as(&path).unwrap();
    path
}

/// Whoever opens the file sees each of `made`, and nothing beside it.
fn assert_all(path: &Path, made: &[String], when: &str) {
    let now = Program::open(path);
    for prim in made {
        assert!(now.sees(prim), "{prim} is gone {when}");
    }
    let stage = &now.project.stage;
    assert_eq!(stage.children(&PrimPath::root()), [at("/comps")], "{when}");
    let comps = made.iter().filter(|p| p.matches('/').count() == 2).count();
    assert_eq!(stage.children(&at("/comps")).len(), comps + 1, "{when}");
    assert!(!stage.has_twins(), "{when}");
}

#[test]
fn two_programs_each_make_something_and_close() {
    // Whose `/comps` comes first is up to their documents' numbers.
    for round in 0..10 {
        let tmp = tempfile::tempdir().unwrap();
        let path = film(tmp.path());
        let (mut a, mut b) = (Program::open(&path), Program::open(&path));
        a.comp("of_a");
        b.comp("of_b");
        drop((a, b));
        let made = ["/comps/of_a/layer", "/comps/of_b/layer"].map(str::to_owned);
        let made = [&made[..], &["/comps/of_a".into(), "/comps/of_b".into()]].concat();
        assert_all(&path, &made, &format!("in round {round}"));
    }
}

/// What a save took in is in the file as one, whoever reads it: a version of BAE that does
/// not put it together, too.
#[test]
fn the_file_has_it_as_one() {
    for round in 0..10 {
        let tmp = tempfile::tempdir().unwrap();
        let path = film(tmp.path());
        let (mut a, mut b) = (Program::open(&path), Program::open(&path));
        a.comp("of_a");
        b.comp("of_b");
        let as_it_is = Project::open(&path).unwrap().stage;
        for comp in ["/comps/of_a", "/comps/of_b"] {
            assert!(as_it_is.has_prim(&at(comp)), "{comp} in round {round}");
        }
    }
}

/// One has the project open all the time, and goes on in what it made for its first comp
/// after another put that into its own.
#[test]
fn the_one_that_was_open_all_the_time_goes_on() {
    for round in 0..10 {
        let tmp = tempfile::tempdir().unwrap();
        let path = film(tmp.path());
        let mut made = Vec::new();
        let (mut a, mut b) = (Program::open(&path), Program::open(&path));
        a.comp("a0");
        a.layer("la0");
        b.comp("b0");
        b.layer("lb0");
        drop(b);
        let mut c = Program::open(&path);
        c.comp("c0");
        a.comp("a1");
        a.layer("la1");
        c.layer("lc0");
        for name in ["a0", "b0", "c0", "a1"] {
            made.extend([format!("/comps/{name}"), format!("/comps/{name}/layer")]);
        }
        made.extend(["la0", "lb0", "la1", "lc0"].map(|l| format!("/comps/old/{l}")));
        assert_all(&path, &made, &format!("in round {round}"));
    }
}

/// Numbers that look random, the same in every run.
struct Dice(u64);

impl Dice {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

/// Up to four at once open the project, make things, and close it or are gone without a word,
/// in any order. After every save the file has all of it.
#[test]
fn whatever_they_do_nothing_is_lost() {
    for seed in 1..=60u64 {
        let tmp = tempfile::tempdir().unwrap();
        let path = film(tmp.path());
        let mut dice = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        // (All of them before the first has written into the sublayer.)
        let mut open: Vec<Program> = (0..3).map(|_| Program::open(&path)).collect();
        let mut made: Vec<String> = Vec::new();
        for step in 0..24 {
            match dice.below(6) {
                0 if open.len() < 4 => open.push(Program::open(&path)),
                1 if open.len() > 1 => drop(open.swap_remove(dice.below(open.len()))),
                _ if open.is_empty() => open.push(Program::open(&path)),
                what => {
                    let who = dice.below(open.len());
                    let name = format!("n{step}");
                    if what % 2 == 0 {
                        open[who].comp(&name);
                        made.extend([format!("/comps/{name}"), format!("/comps/{name}/layer")]);
                    } else {
                        open[who].layer(&name);
                        made.push(format!("/comps/old/{name}"));
                    }
                    assert_all(&path, &made, &format!("after step {step}, seed {seed}"));
                }
            }
        }
    }
}

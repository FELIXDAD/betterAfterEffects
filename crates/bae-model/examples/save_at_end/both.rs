//! `both`: every test of `save_at_end` on two computers at once. They meet in
//! a folder of their own on the share, tell each other there how far they are,
//! print the same table at the end and remove the folder.

use std::io::{BufRead as _, BufReader, Lines};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};

use super::*;
use bae_model::project::team_folder;

const FOLDER: &str = "bae-save-at-the-end";
/// In the folder: it is this test's.
const ABOUT: &str = "about.txt";
const GIGABYTES: u64 = 2;
/// Edits of each side with BAE itself.
const EDITS: usize = 10;

/// To build this on the other computer.
const FIRST_WAIT: Duration = Duration::from_secs(60 * 60);
const WAIT: Duration = Duration::from_secs(10 * 60);

#[derive(Serialize, Deserialize)]
struct Row {
    test: String,
    on: String,
    result: String,
    found: String,
}

struct Side<'a> {
    me: &'a str,
    other: &'a str,
    dir: PathBuf,
    file: PathBuf,
    rows: Vec<Row>,
}

pub fn run(share: &Path, me: &str, bae: Option<&Path>) -> Result {
    let other = match me {
        "mac" => "win",
        "win" => "mac",
        _ => return Err("the name is mac on one computer, win on the other".into()),
    };
    if let Some(bae) = bae.filter(|bae| !bae.is_file()) {
        return Err(format!("no BAE at {}", bae.display()).into());
    }
    let dir = share.join(FOLDER);
    let mut side = Side {
        me,
        other,
        file: dir.join("Test.baez"),
        dir,
        rows: Vec::new(),
    };
    side.begin()?;
    let stopped = side.tests(bae).err();
    side.end(stopped)
}

impl Side<'_> {
    /// `mac` makes the folder.
    fn makes_it(&self) -> bool {
        self.me == "mac"
    }

    // ---- telling each other ----

    fn say(&self, point: &str, text: &str) -> Result {
        let path = self.dir.join(format!("{}.{point}", self.me));
        let new = self.dir.join(format!("{}.{point}.new", self.me));
        std::fs::write(&new, text)?;
        std::fs::rename(new, path)?;
        Ok(())
    }

    fn heard(&self, who: &str, point: &str) -> Option<String> {
        std::fs::read_to_string(self.dir.join(format!("{who}.{point}"))).ok()
    }

    /// Says it, and waits until the other one does.
    fn meet(&self, point: &str, text: &str) -> Result<String> {
        self.say(point, text)?;
        let started = Instant::now();
        while started.elapsed() < WAIT {
            if let Some(text) = self.heard(self.other, point) {
                return Ok(text);
            }
            if let Some(why) = self.heard(self.other, "stopped") {
                return Err(format!("the other computer stopped: {why}").into());
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        Err(format!("nothing from the other computer ({point})").into())
    }

    fn row(&mut self, test: &str, found: Result<String>) {
        let (result, found) = match found {
            Ok(found) => ("ok", found),
            Err(error) => ("FAILED", error.to_string()),
        };
        println!("{test}: {result}, {found}");
        self.rows.push(Row {
            test: test.to_owned(),
            on: self.me.to_owned(),
            result: result.to_owned(),
            found,
        });
    }

    // ---- the folder ----

    fn begin(&self) -> Result {
        println!("waiting for the other computer (either may be started first)");
        let started = Instant::now();
        if self.makes_it() {
            if self.dir.exists() {
                self.clear()?;
            }
            std::fs::create_dir(&self.dir)?;
            let about = "Made by the test save_at_end of BAE. It removes this folder itself; \
                         if it is still here when no test runs, it can be deleted.\n";
            std::fs::write(self.dir.join(ABOUT), about)?;
            while started.elapsed() < FIRST_WAIT {
                if let Some(id) = self.heard(self.other, "hello") {
                    return self.say("hello", &id);
                }
                std::thread::sleep(Duration::from_secs(1));
            }
            self.clear()?;
        } else {
            // What an earlier test left there may be answered or removed
            // meanwhile: only the answer to this one counts.
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?;
            let id = format!("{} {}", std::process::id(), now.as_millis());
            while started.elapsed() < FIRST_WAIT {
                if self.dir.join(ABOUT).exists()
                    && self.heard(self.me, "hello").as_ref() != Some(&id)
                {
                    let _ = self.say("hello", &id);
                }
                if self.heard(self.other, "hello").as_ref() == Some(&id) {
                    return Ok(());
                }
                std::thread::sleep(Duration::from_secs(1));
            }
        }
        Err("the other computer did not come".into())
    }

    fn clear(&self) -> Result {
        if !self.dir.join(ABOUT).exists() {
            return Err(format!("{} is not from this test", self.dir.display()).into());
        }
        for _ in 0..20 {
            if std::fs::remove_dir_all(&self.dir).is_ok() || !self.dir.exists() {
                return Ok(());
            }
            std::thread::sleep(Duration::from_secs(1));
        }
        Err(format!("please delete {}", self.dir.display()).into())
    }

    fn end(mut self, stopped: Option<Box<dyn std::error::Error>>) -> Result {
        if let Some(why) = stopped {
            let _ = self.say("stopped", &why.to_string());
            self.row("the test itself", Err(why));
        }
        let _ = self.say("rows", &serde_json::to_string(&self.rows)?);
        let until = |mut done: Box<dyn FnMut() -> bool + '_>, wait: Duration| {
            let started = Instant::now();
            while !done() && started.elapsed() < wait {
                std::thread::sleep(Duration::from_millis(500));
            }
        };
        let mut theirs = None;
        until(
            Box::new(|| {
                theirs = self.heard(self.other, "rows");
                theirs.is_some()
            }),
            WAIT,
        );
        let mut rows = std::mem::take(&mut self.rows);
        match &theirs {
            Some(theirs) => rows.extend(serde_json::from_str::<Vec<Row>>(theirs)?),
            None => println!("(without the rows of the other computer)"),
        }
        println!("\n{:<44} {:<4} {:<9} found", "test", "on", "result");
        for row in &rows {
            let Row {
                test,
                on,
                result,
                found,
            } = row;
            println!("{test:<44} {on:<4} {result:<9} {found}");
        }
        // The one who made the folder removes it, once the other has read it.
        let _ = self.say("bye", "");
        let two_minutes = Duration::from_secs(120);
        if self.makes_it() {
            until(
                Box::new(|| self.heard(self.other, "bye").is_some()),
                two_minutes,
            );
        } else {
            until(Box::new(|| !self.dir.exists()), two_minutes * 2);
        }
        if self.dir.exists() {
            self.clear()?;
        }
        println!("\nthe folder is removed");
        match rows.iter().any(|row| row.result == "FAILED") {
            true => Err("something failed".into()),
            false => Ok(()),
        }
    }

    // ---- the tests ----

    fn tests(&mut self, bae: Option<&Path>) -> Result {
        if self.makes_it() {
            let made = make(&self.file, GIGABYTES)
                .map(|took| format!("{took}: at least what every save took before"));
            self.row("the file is written as a whole", made);
        }
        self.meet("made", "")?;
        self.share();
        let made = megabytes(&self.file);
        for (holder, point) in [("mac", "lock-1"), ("win", "lock-2")] {
            self.lock(holder, point)?;
        }

        let open = self.open_as_in_the_app()?;
        let mut alone = Vec::new();
        for (who, point) in [("mac", "alone-1"), ("win", "alone-2")] {
            self.meet(point, "")?;
            if self.me == who {
                let mut project = Project::open(&self.file)?;
                for i in 0..5 {
                    mark(&mut project, &format!("{who}Alone_{i}"))?;
                    let started = Instant::now();
                    project.save()?;
                    alone.push(started.elapsed());
                }
            }
        }
        self.meet("alone", "")?;
        let mine = saves(&self.file, self.me, self.other);
        let done = mine.as_ref().map_or(0, |saves| saves.took.len());
        let theirs: usize = self.meet("saved", &done.to_string())?.parse()?;
        std::fs::remove_file(open)?;
        self.meet("nobody", "")?;
        let found = mine.and_then(|saves| {
            let there = counts(&Project::open(&self.file)?);
            let of = |who: &str| there.get(who).copied().unwrap_or_default();
            if of(self.me) < done || of(self.other) < theirs {
                return Err(format!("lost: {there:?} of {done} here, {theirs} there").into());
            }
            if saves.others == 0 {
                return Err("the two did not save at the same time".into());
            }
            read_all(&self.file)?;
            let others = saves.others;
            let (took, alone) = (times(saves.took), times(alone));
            Ok(format!(
                "{done} saves, {took} (one after the other: {alone}); {others} times with new \
                 ones of the other; all there"
            ))
        });
        self.row("both save at once", found);

        for (cutter, point) in [("mac", "cut-1"), ("win", "cut-2")] {
            self.interrupted(cutter, point)?;
        }
        for (reader, point) in [("win", "read-1"), ("mac", "read-2")] {
            self.read_meanwhile(reader, point, made)?;
        }
        self.with_bae(bae)?;

        self.meet("last", "")?;
        if self.makes_it() {
            // (What was open when it was deleted goes a moment later.)
            let _ = self.save_once();
            let started = Instant::now();
            let mut left = self.left_next_to_it();
            while left.is_err() && started.elapsed() < Duration::from_secs(20) {
                std::thread::sleep(Duration::from_millis(500));
                left = self.left_next_to_it();
            }
            self.row("nothing is left next to the file", left);
        }
        Ok(())
    }

    /// The folder next to the file is there as long as somebody has the project
    /// open: what says so of this one.
    fn open_as_in_the_app(&self) -> Result<PathBuf> {
        let folder = team_folder(&self.file);
        let _ = std::fs::create_dir(&folder);
        let open = folder.join(format!("open-{}", self.me));
        std::fs::write(&open, "")?;
        Ok(open)
    }

    /// How long this share takes for what a save is made of.
    fn share(&mut self) {
        let found = (|| {
            let path = self.dir.join(format!("{}.speed", self.me));
            let mut took = [const { Vec::new() }; 4];
            for _ in 0..10 {
                let mut then = Instant::now();
                let mut lap = || std::mem::replace(&mut then, Instant::now()).elapsed();
                let mut file = std::fs::File::create_new(&path)?;
                file.write_all(&[7; 4096])?;
                drop(file);
                took[0].push(lap());
                let file = std::fs::File::options().write(true).open(&path)?;
                (&file).write_all(&[8; 4096])?;
                lap();
                bae_model::durable::sync_file(&file)?;
                took[1].push(lap());
                drop(file);
                lap();
                let mut read = Vec::new();
                bae_model::durable::open_uncached(&path)?.read_to_end(&mut read)?;
                took[2].push(lap());
                std::fs::remove_file(&path)?;
                took[3].push(lap());
            }
            let [make, sync, read, remove] = took.map(times);
            Ok(format!(
                "a file made {make}; synced {sync}; read {read}; removed {remove}"
            ))
        })();
        self.row("how long the share takes", found);
    }

    /// Whether a lock that `holder` has keeps the other one out on this share.
    /// Saving does not depend on it: a file is only ever made by one, also there.
    fn lock(&mut self, holder: &str, point: &str) -> Result {
        let path = self.dir.join(format!("{holder}.probe"));
        let tried = format!("{point}-tried");
        if self.me == holder {
            let file = std::fs::File::create_new(&path)?;
            let locked = file.try_lock().is_ok();
            self.meet(point, if locked { "locked" } else { "" })?;
            self.meet(&tried, "")?;
            return Ok(());
        }
        let locked = self.meet(point, "")?;
        let found = (|| {
            let made = std::fs::File::create_new(&path);
            if !made.is_err_and(|e| e.kind() == std::io::ErrorKind::AlreadyExists) {
                return Err("both can make the same file: nothing keeps them apart".into());
            }
            let file = std::fs::File::options().write(true).open(&path)?;
            Ok(match (locked.is_empty(), file.try_lock()) {
                (true, _) => "there are no locks here, only the note",
                (_, Err(std::fs::TryLockError::WouldBlock)) => "yes",
                (_, Ok(())) => "NO, we got it too: only the note does",
                (_, Err(std::fs::TryLockError::Error(e))) => {
                    return Ok(format!("an error ({e}): the note does"));
                }
            }
            .to_owned())
        })();
        self.meet(&tried, "")?;
        self.row("the other one's lock keeps us out", found);
        Ok(())
    }

    /// `cutter` ends in the middle of a save; the other one keeps opening the
    /// file, then saves into it.
    fn interrupted(&mut self, cutter: &str, point: &str) -> Result {
        self.meet(point, "")?;
        let (ended, saved) = (format!("{point}-ended"), format!("{point}-saved"));
        if self.me == cutter {
            let cut = self.cut();
            self.meet(&ended, "")?;
            self.meet(&saved, "")?;
            let found =
                cut.and_then(
                    |cut| match Project::open(&self.file)?.had_unfinished_save() {
                        true => Err("still not in order after the other one saved".into()),
                        false => Ok(format!("{cut}; in order after the other one saved")),
                    },
                );
            self.row("ends in the middle of a save", found);
        } else {
            let seen = self.watch(&ended);
            self.say(&ended, "")?;
            let found = seen.and_then(|seen| {
                let took = self.save_once()?;
                Ok(format!("{seen}; in order with the next save ({took})"))
            });
            self.meet(&saved, "")?;
            self.row("the other one ends in the middle of a save", found);
        }
        Ok(())
    }

    fn cut(&self) -> Result<String> {
        let out = Command::new(std::env::current_exe()?)
            .arg("cut")
            .arg(&self.file)
            .arg(self.me)
            .output()?;
        match out.status.code() {
            Some(CUT) => Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned()),
            _ => Err(String::from_utf8_lossy(&out.stderr).into_owned().into()),
        }
    }

    /// Opens the file again and again until the other one has `ended` and it
    /// says so: always what was in it before.
    fn watch(&self, ended: &str) -> Result<String> {
        let before = counts(&Project::open(&self.file)?);
        let (mut opened, mut during) = (0, 0);
        let mut since = None;
        loop {
            if since.is_none() && self.heard(self.other, ended).is_some() {
                since = Some(Instant::now());
            }
            during += usize::from(SavingLock::is_held(&self.file));
            let project = Project::open(&self.file)?;
            opened += 1;
            let now = counts(&project);
            if now != before {
                return Err(format!("{now:?} in it, not {before:?}").into());
            }
            if since.is_some() && project.had_unfinished_save() {
                return Ok(format!(
                    "opened {opened} times ({during} while it was written), always whole; \
                     says it was interrupted"
                ));
            }
            if since.is_some_and(|since| since.elapsed() > Duration::from_secs(90)) {
                return Err("it does not say that the last save was interrupted".into());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// One more save, and everything is in the file.
    fn save_once(&self) -> Result<String> {
        let mut project = Project::open(&self.file)?;
        let mut there = counts(&project);
        let name = format!("{}_{}", self.me, marks(&project, self.me));
        mark(&mut project, &name)?;
        *there.entry(self.me.to_owned()).or_default() += 1;
        let started = Instant::now();
        project.save()?;
        let took = started.elapsed();
        let again = Project::open(&self.file)?;
        if again.had_unfinished_save() || counts(&again) != there {
            return Err(format!("{:?} in it after a save, not {there:?}", counts(&again)).into());
        }
        read_all(&self.file)?;
        Ok(format!("{:.2} s", took.as_secs_f64()))
    }

    /// `reader` reads the footage all the time. The other one replaces some of
    /// it with every save, until the file is due to be put in order: right
    /// away, or if it cannot be replaced while it is read, afterwards.
    fn read_meanwhile(&mut self, reader: &str, point: &str, made: f64) -> Result {
        self.meet(point, "")?;
        let [saved, closed, end] = ["saved", "closed", "end"].map(|s| format!("{point}-{s}"));
        let open = self.open_as_in_the_app()?;
        if self.me == reader {
            let read = self.keep_reading(&saved);
            std::fs::remove_file(open)?;
            self.meet(&closed, "")?;
            self.meet(&end, "")?;
            self.row("reads while the other one saves", read);
            return Ok(());
        }
        let part = made / 10.0;
        let replaced = self.replace_footage(part);
        std::fs::remove_file(open)?;
        self.say(&saved, "")?;
        self.meet(&closed, "")?;
        let found = replaced.and_then(|replaced| {
            let most = (made + part) * 1.25 + 50.0;
            let during = megabytes(&self.file);
            // As whoever closes the project last does.
            let started = Instant::now();
            let tidied = bae_model::project::tidy(&self.file, None, None)?;
            let tidy = started.elapsed().as_secs_f64();
            let took = self.save_once()?;
            let after = megabytes(&self.file);
            if after > most {
                let folder = in_folder(&team_folder(&self.file));
                return Err(format!("{replaced}; still {after:.0} MB afterwards; {folder}").into());
            }
            Ok(format!(
                "{replaced}; {during:.0} MB, {after:.0} MB once nobody read ({tidied}, \
                 {tidy:.0} s; the next save {took})"
            ))
        });
        self.meet(&end, "")?;
        self.row("saves footage while the other one reads", found);
        Ok(())
    }

    fn keep_reading(&self, until: &str) -> Result<String> {
        let held = std::fs::File::open(&self.file)?;
        let started = Instant::now();
        let (mut times, mut bytes, mut loose) = (0, 0, Vec::new());
        while times == 0 || self.heard(self.other, until).is_none() {
            match read_all(&self.file) {
                Ok(entries) => {
                    bytes += entries.iter().map(|(_, size)| size).sum::<u64>();
                    times += 1;
                }
                // As BAE does: the file is opened again.
                Err(error) if loose.len() < 50 && came_loose(&*error) => {
                    loose.push(format!("{:.0} s: {error}", started.elapsed().as_secs_f64()));
                    std::thread::sleep(Duration::from_millis(500));
                }
                Err(error) => {
                    return Err(
                        format!("after reading it {times} times: {error}; {loose:?}").into(),
                    );
                }
            }
        }
        drop(held);
        let speed = bytes as f64 / 1e6 / started.elapsed().as_secs_f64();
        let again = match loose.first() {
            Some(first) => format!(", opened again {} times (first at {first})", loose.len()),
            None => String::new(),
        };
        Ok(format!("{times} times all of it, {speed:.0} MB/s{again}"))
    }

    fn replace_footage(&self, part: f64) -> Result<String> {
        let mut project = Project::open(&self.file)?;
        let mut took = Vec::new();
        for i in 0..5 {
            let more = footage("part.bin", (part * 1e6) as u64, 10 + i)?;
            let source = more.source.clone();
            let started = Instant::now();
            let contents = project.contents().embed(vec![more]);
            let saved = contents.write(&self.file, WriteJob::default());
            took.push(started.elapsed());
            std::fs::remove_file(source)?;
            project.saved(&saved?);
        }
        let each: Vec<_> = took
            .iter()
            .map(|t| format!("{:.1}", t.as_secs_f64()))
            .collect();
        Ok(format!("{part:.0} MB each: {} s", each.join(", ")))
    }

    fn left_next_to_it(&self) -> Result<String> {
        let mut left = Vec::new();
        for entry in std::fs::read_dir(&self.dir)? {
            let name = entry?.file_name().to_string_lossy().into_owned();
            let ours = [ABOUT, "Test.baez", ".DS_Store"].contains(&&*name)
                || ["mac.", "win.", "._"].iter().any(|p| name.starts_with(p));
            if !ours {
                left.push(format!("{name} with {}", in_folder(&self.dir.join(&name))));
            }
        }
        match left.is_empty() {
            true => Ok(format!("{:.0} MB at the end", megabytes(&self.file))),
            false => Err(left.join(", ").into()),
        }
    }

    // ---- with BAE itself (`bae mcp`, no window) ----

    fn with_bae(&mut self, bae: Option<&Path>) -> Result {
        const TEST: &str = "BAE opens, draws, edits and saves it";
        let has = if bae.is_some() { "yes" } else { "no" };
        let theirs = self.meet("bae", has)?;
        let Some(bae) = bae.filter(|_| theirs == "yes") else {
            self.rows.push(Row {
                test: TEST.to_owned(),
                on: self.me.to_owned(),
                result: "left out".to_owned(),
                found: "it needs BAE on both computers (the last argument)".to_owned(),
            });
            return Ok(());
        };
        let comp = match self.makes_it() {
            true => self.add_picture(bae),
            false => Ok(String::new()),
        };
        // (An empty name where that failed: the rest fails too, on both.)
        let told = self.meet("picture", comp.as_deref().unwrap_or_default())?;
        let comp = comp.map(|comp| if comp.is_empty() { told } else { comp });
        let edited = comp.and_then(|comp| Ok((self.edit(bae, &comp)?, comp)));
        self.meet("edited", "")?;
        let found = edited.and_then(|(edited, comp)| {
            let there = counts(&Project::open(&self.file)?);
            for who in ["mac", "win"] {
                if there.get(&format!("{who}App")) != Some(&EDITS) {
                    return Err(format!("edits are missing: {there:?}").into());
                }
            }
            let mut app = Bae::start(bae, &self.file, self.me)?;
            app.draw(&comp)?;
            app.end()?;
            Ok(format!("{edited}; all {} edits there", 2 * EDITS))
        });
        self.row(TEST, found);
        Ok(())
    }

    /// A composition with a picture of 64 MB: only in the file afterwards.
    fn add_picture(&self, bae: &Path) -> Result<String> {
        const SIDE: u64 = 4096;
        let noise = footage("pixels.bin", SIDE * SIDE * 4, 3)?.source;
        let mut pixels = std::fs::read(&noise)?;
        std::fs::remove_file(&noise)?;
        for pixel in pixels.as_chunks_mut::<4>().0 {
            // (Not what starts a compressed line.)
            pixel[0] |= 4;
            pixel[3] = 128;
        }
        let picture = noise.with_extension("hdr");
        let mut file =
            format!("#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y {SIDE} +X {SIDE}\n").into_bytes();
        file.append(&mut pixels);
        std::fs::write(&picture, file)?;
        let added = (|| {
            let mut app = Bae::start(bae, &self.file, self.me)?;
            let made = app.edit(
                "comp_create",
                json!({"name": "Both", "duration": 705_600_000}),
            )?;
            let comp = made["path"].as_str().ok_or("no composition")?.to_owned();
            let size = json!({"type": "int", "value": SIDE});
            let attrs = json!({"width": size, "height": size});
            let files = json!({"files": [{"path": picture, "attrs": attrs}]});
            let item = app.edit("item_import", files)?["items"][0].clone();
            let layer = json!({"comp": comp, "kind": "footage", "source": item});
            app.edit("layer_create", layer)?;
            app.end()?;
            Ok(comp)
        })();
        std::fs::remove_file(picture)?;
        added
    }

    /// Edits it in BAE while the other one does. Every edit is saved.
    fn edit(&self, bae: &Path, comp: &str) -> Result<String> {
        let mut app = Bae::start(bae, &self.file, self.me)?;
        let drawn = app.draw(comp)?;
        let mut took = Vec::new();
        for i in 0..EDITS {
            let path = format!("/{}App_{i}", self.me);
            let started = Instant::now();
            app.edit("prim_create", json!({"path": path, "prim_type": "Comp"}))?;
            took.push(started.elapsed());
            app.draw(comp)?;
        }
        app.end()?;
        Ok(format!("picture in {drawn}, edits {}", times(took)))
    }
}

/// What is in the folder at `path`, with ages in seconds.
fn in_folder(path: &Path) -> String {
    let mut found = Vec::new();
    let mut folders = vec![path.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
            let name = entry.path();
            let name = name
                .strip_prefix(path)
                .unwrap_or(&name)
                .display()
                .to_string();
            let age = entry.metadata().and_then(|m| m.modified()).ok();
            let age = age.and_then(|at| at.elapsed().ok()).unwrap_or_default();
            found.push(format!("{name} {}", age.as_secs()));
            if entry.path().is_dir() {
                folders.push(entry.path());
            }
        }
    }
    match (path.exists(), found.is_empty()) {
        (false, _) => "no folder".to_owned(),
        (_, true) => "an empty folder".to_owned(),
        _ => format!("in the folder: {}", found.join(", ")),
    }
}

fn came_loose(error: &(dyn std::error::Error + 'static)) -> bool {
    let io = |e: &std::io::Error| bae_model::durable::came_loose(e);
    match error.downcast_ref::<std::io::Error>() {
        Some(e) => io(e),
        None => error
            .downcast_ref::<bae_model::ProjectError>()
            .and_then(|e| e.io())
            .is_some_and(io),
    }
}

/// Saves of `me`, for half a minute.
struct Saves {
    took: Vec<Duration>,
    /// How many brought something new of the other one.
    others: usize,
}

fn saves(path: &Path, me: &str, other: &str) -> Result<Saves> {
    let mut project = Project::open(path)?;
    let mut saves = Saves {
        took: Vec::new(),
        others: 0,
    };
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(30) {
        mark(&mut project, &format!("{me}_{}", saves.took.len()))?;
        let before = marks(&project, other);
        let start = Instant::now();
        project.save()?;
        saves.took.push(start.elapsed());
        saves.others += usize::from(marks(&project, other) > before);
        std::thread::sleep(Duration::from_millis(200));
    }
    Ok(saves)
}

fn times(mut took: Vec<Duration>) -> String {
    took.sort();
    let at = |i: usize| took.get(i).map_or(0.0, Duration::as_secs_f64);
    let (usual, slowest) = (at(took.len() / 2), at(took.len().saturating_sub(1)));
    format!("{usual:.2} s each, {slowest:.2} s at most")
}

/// BAE without a window, answering on its standard output.
struct Bae {
    child: Child,
    input: Option<ChildStdin>,
    output: Lines<BufReader<ChildStdout>>,
    asked: u64,
    log: PathBuf,
}

impl Bae {
    fn start(bae: &Path, project: &Path, me: &str) -> Result<Self> {
        let log = std::env::temp_dir().join(format!("bae-{}-audit.jsonl", std::process::id()));
        let mut child = Command::new(bae)
            .args(["--safe-mode", "--log", "error", "mcp"])
            .arg(project)
            .args(["--name", me, "--audit-log"])
            .arg(&log)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let output = child.stdout.take().ok_or("no output")?;
        let mut bae = Bae {
            input: child.stdin.take(),
            output: BufReader::new(output).lines(),
            child,
            asked: 0,
            log,
        };
        let hello = json!({
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": {"name": me, "version": "1"},
        });
        bae.ask("initialize", hello)?;
        bae.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))?;
        Ok(bae)
    }

    fn send(&mut self, message: &Json) -> Result {
        let input = self.input.as_mut().ok_or("BAE has ended")?;
        writeln!(input, "{message}")?;
        input.flush()?;
        Ok(())
    }

    fn ask(&mut self, method: &str, params: Json) -> Result<Json> {
        self.asked += 1;
        let id = self.asked;
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))?;
        loop {
            let line = self.output.next().ok_or("BAE ended without an answer")??;
            let mut answer: Json = serde_json::from_str(&line)?;
            if answer["id"] == id {
                return match answer.get("error") {
                    Some(error) => Err(error.to_string().into()),
                    None => Ok(answer["result"].take()),
                };
            }
        }
    }

    fn call(&mut self, tool: &str, arguments: Json) -> Result<Json> {
        let result = self.ask("tools/call", json!({"name": tool, "arguments": arguments}))?;
        match result["isError"] == true {
            true => Err(format!("{tool}: {}", result["content"]).into()),
            false => Ok(result),
        }
    }

    /// An edit, saved at once: what it answers.
    fn edit(&mut self, tool: &str, arguments: Json) -> Result<Json> {
        let mut result = self.call(tool, arguments)?["structuredContent"].take();
        match result["saved"] == true {
            true => Ok(result["output"].take()),
            false => Err(format!("{tool}: not saved: {}", result["saved"]).into()),
        }
    }

    /// The noise of the picture does not compress; what is drawn instead of
    /// missing footage does.
    fn draw(&mut self, comp: &str) -> Result<String> {
        let started = Instant::now();
        let result = self.call("render_frame", json!({"comp": comp}))?;
        let image = result["content"]
            .as_array()
            .and_then(|parts| parts.iter().find_map(|part| part["data"].as_str()))
            .ok_or("no picture")?;
        match image.len() > 300_000 {
            true => Ok(format!("{:.1} s", started.elapsed().as_secs_f64())),
            false => Err(format!("the footage is not in the picture ({})", image.len()).into()),
        }
    }

    fn end(&mut self) -> Result {
        self.input = None;
        let status = self.child.wait()?;
        match status.success() {
            true => Ok(()),
            false => Err(format!("BAE ended with {status}").into()),
        }
    }
}

impl Drop for Bae {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_file(&self.log);
    }
}

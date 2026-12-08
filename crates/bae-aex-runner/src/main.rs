//! `bae-aex-runner`: serves one AE plug-in to BAE over stdin/stdout
//! (`bae_aex_host::ipc`). `bae-aex-runner describe <plugin>` prints what a
//! plug-in's effects are and the parameters they set up; `bae-aex-runner
//! scan`, the effects BAE finds in AE's plug-in folders.

use std::collections::HashMap;
#[cfg(unix)]
use std::fs::File;
use std::io;
use std::path::Path;
use std::process::ExitCode;

use bae_aex_host::ipc::{EffectInfo, Reply, Request};
use bae_aex_runner::host::{Instance, Module, World, read_plugin};
use bae_ipc::shm::Mapping;
use bae_ipc::{protocol_output, read_message, write_message};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match &args[..] {
        [] => serve(),
        [command, plugin] if command == "describe" => describe_cli(Path::new(plugin)),
        [command] if command == "scan" => scan_cli(),
        _ => {
            eprintln!("usage: bae-aex-runner [describe <plugin> | scan]");
            ExitCode::FAILURE
        }
    }
}

fn info(module: &Module) -> EffectInfo {
    let d = &module.descriptor;
    EffectInfo {
        name: d.name.clone(),
        category: d.category.clone(),
        match_name: d.match_name.as_str().to_owned(),
        caps: module.caps(),
        params: module.params(),
    }
}

fn describe(path: &Path) -> Result<Vec<Result<EffectInfo, String>>, String> {
    let file = read_plugin(path).map_err(|e| e.to_string())?;
    Ok((0..file.effects.len())
        .map(|i| {
            Module::load(path, i)
                .map(|m| info(&m))
                .map_err(|e| e.to_string())
        })
        .collect())
}

fn describe_cli(path: &Path) -> ExitCode {
    match describe(path) {
        Ok(effects) => {
            for e in effects {
                match e {
                    Ok(e) => {
                        println!("{} ({}) in {}", e.name, e.match_name, e.category);
                        for p in e.params {
                            println!("  {} {:?}", p.name.as_str(), p.kind);
                        }
                    }
                    Err(e) => println!("{e}"),
                }
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

/// The effects BAE finds in AE's plug-in folders.
fn scan_cli() -> ExitCode {
    let folders = bae_aex_host::scan::ae_folders();
    let (found, skipped) = bae_aex_host::scan::scan(&folders);
    for f in &folders {
        println!("folder {}", f.display());
    }
    for e in &found {
        let d = &e.descriptor;
        println!(
            "{} | {} | {} | {}#{}",
            d.match_name.as_str(),
            d.name,
            d.category,
            e.path.display(),
            e.effect
        );
    }
    for s in &skipped {
        println!("skipped {s}");
    }
    ExitCode::SUCCESS
}

/// The loaded effect, its instances and the frame memory.
#[derive(Default)]
struct State {
    module: Option<Module>,
    instances: HashMap<u64, Instance>,
    shm: Option<Mapping>,
}

impl State {
    fn handle(&mut self, request: Request) -> Reply {
        match request {
            Request::Describe { plugin } => match describe(&plugin) {
                Ok(e) => Reply::Described(e),
                Err(e) => Reply::Failed(e),
            },
            Request::Load { plugin, effect } => match Module::load(&plugin, effect as usize) {
                Ok(m) => {
                    let reply = Reply::Loaded(info(&m));
                    self.module = Some(m);
                    reply
                }
                Err(e) => Reply::Failed(e.to_string()),
            },
            Request::Render {
                instance,
                at,
                values,
                frame,
                shm,
            } => {
                if let Some(spec) = shm {
                    match spec.open() {
                        Ok(m) => self.shm = Some(m),
                        Err(e) => return Reply::Failed(format!("cannot map frame memory: {e}")),
                    }
                }
                let (Some(module), Some(mem)) = (self.module.as_ref(), self.shm.as_mut()) else {
                    return Reply::Failed("no effect loaded or no frame memory".into());
                };
                let len = frame.len();
                if mem.len() < 2 * len {
                    return Reply::Failed("the frame does not fit the frame memory".into());
                }
                let instance = match self.instances.entry(instance) {
                    std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                    std::collections::hash_map::Entry::Vacant(e) => match module.instance() {
                        Ok(i) => e.insert(i),
                        Err(err) => return Reply::Failed(err.to_string()),
                    },
                };
                let (input, rest) = mem.split_at_mut(len);
                let world = |pixels| World {
                    width: frame.width,
                    height: frame.height,
                    depth: frame.depth,
                    pixels,
                };
                match module.render(
                    instance,
                    at,
                    frame.scale,
                    &values,
                    &mut world(input),
                    &mut world(&mut rest[..len]),
                ) {
                    Ok(()) => Reply::Rendered,
                    Err(e) => Reply::Failed(e.to_string()),
                }
            }
            Request::Forget { instance } => {
                if let (Some(module), Some(i)) =
                    (self.module.as_ref(), self.instances.remove(&instance))
                {
                    module.forget(i);
                }
                Reply::Done
            }
        }
    }
}

impl Drop for State {
    fn drop(&mut self) {
        // Every instance's sequence setdown before the global setdown.
        if let Some(module) = self.module.as_ref() {
            for (_, i) in self.instances.drain() {
                module.forget(i);
            }
        }
    }
}

fn serve() -> ExitCode {
    let mut output = match protocol_output() {
        Ok(f) => f,
        Err(e) => {
            eprintln!("bae-aex-runner: {e}");
            return ExitCode::FAILURE;
        }
    };
    // Unix also carries the frame memory's descriptor on stdin: read exactly
    // the message, so a buffered read cannot take the descriptor's byte.
    #[cfg(unix)]
    let mut input = {
        use std::os::fd::AsFd;
        match io::stdin().as_fd().try_clone_to_owned() {
            Ok(fd) => File::from(fd),
            Err(_) => return ExitCode::FAILURE,
        }
    };
    #[cfg(windows)]
    let mut input = io::stdin().lock();
    let mut state = State::default();
    loop {
        let Ok(bytes) = read_message(&mut input) else {
            return ExitCode::SUCCESS;
        };
        let request: Request = match serde_json::from_slice(&bytes) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("bae-aex-runner: bad request: {e}");
                return ExitCode::FAILURE;
            }
        };
        let reply = state.handle(request);
        if write_message(&mut output, &reply).is_err() {
            return ExitCode::SUCCESS;
        }
    }
}

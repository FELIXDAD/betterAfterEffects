//! Films that wait for their turn, one after the other while the user goes on working, and what
//! became of each: the Progress panel. Each is of the project as it was when it was put here.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use bae_ui::{PanelContext, tr};
use bae_ui_panels::table::{Cell, Is, Listed, Part, Row, Side, Step, Value};

use super::{EXPORTS, End, Exports, Running};

pub(crate) const PROGRESS: &str = "pr.progress";

pub(super) type Work = Box<dyn FnOnce(&Arc<AtomicBool>, &AtomicUsize) -> End + Send>;

struct Job {
    number: u64,
    name: String,
    /// How far it is; it has begun once there is no `work` any more.
    running: Running,
    work: Option<Work>,
}

#[derive(Default)]
struct State {
    jobs: Vec<Job>,
    /// A thread goes through them.
    works: bool,
    count: u64,
}

#[derive(Clone, Default)]
pub(super) struct Queue(Arc<Mutex<State>>);

/// How a job is.
#[derive(Clone, Debug, PartialEq)]
enum Now {
    Waits,
    /// Percent.
    Goes(u32),
    Over(End),
}

impl Job {
    fn end(&self) -> Option<End> {
        let end = self.running.end.lock();
        end.unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn now(&self) -> Now {
        if let Some(end) = self.end() {
            return Now::Over(end);
        }
        if self.work.is_some() {
            return Now::Waits;
        }
        let done = self.running.done.load(Ordering::Relaxed) as f64;
        Now::Goes((100.0 * done / self.running.frames.max(1) as f64) as u32)
    }
}

impl Queue {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn put(&self, name: String, file: PathBuf, frames: usize, work: Work) {
        let mut state = self.lock();
        state.count += 1;
        let running = Running {
            words: EXPORTS,
            file,
            frames,
            done: Arc::default(),
            stop: Arc::default(),
            began: Instant::now(),
            end: Arc::default(),
        };
        let number = state.count;
        state.jobs.push(Job {
            number,
            name,
            running,
            work: Some(work),
        });
    }

    /// Whether one that is not over is going to write this file.
    pub fn has(&self, file: &Path) -> bool {
        let state = self.lock();
        let mut open = state.jobs.iter().filter(|j| j.end().is_none());
        open.any(|j| j.running.file == file)
    }

    /// Goes through all that wait, on a thread of its own. `false`: nothing waits.
    pub fn start(&self) -> Result<bool, std::io::Error> {
        let mut state = self.lock();
        let waits = state.jobs.iter().any(|j| j.work.is_some());
        if state.works || !waits {
            return Ok(waits);
        }
        let (own, seen) = (self.clone(), self.clone());
        let thread = || std::thread::Builder::new().name("export-queue".into());
        thread().spawn(move || while own.next() {})?;
        // (How far it is is looked at twice a second.)
        thread().spawn(move || {
            while seen.lock().works {
                bae_gpu::warm_up::request_redraw();
                std::thread::sleep(Duration::from_millis(500));
            }
            bae_gpu::warm_up::request_redraw();
        })?;
        state.works = true;
        Ok(true)
    }

    /// Makes the next one. `false`: there is none.
    fn next(&self) -> bool {
        let (work, done, stop, end) = {
            let mut state = self.lock();
            let next = state.jobs.iter_mut().find(|j| j.work.is_some());
            let Some((job, work)) = next.and_then(|j| {
                let work = j.work.take()?;
                Some((j, work))
            }) else {
                state.works = false;
                return false;
            };
            job.running.began = Instant::now();
            let own = &job.running;
            (work, own.done.clone(), own.stop.clone(), own.end.clone())
        };
        let how = catch_unwind(AssertUnwindSafe(|| work(&stop, &done)));
        let how = how.unwrap_or_else(|_| {
            let text = tr("The exporter stopped working.");
            End::Failed(text.to_owned())
        });
        *end.lock().unwrap_or_else(PoisonError::into_inner) = Some(how);
        true
    }

    /// Those that wait are gone, the one that is made is to stop.
    fn cancel(&self) {
        let mut state = self.lock();
        state.jobs.retain(|j| j.work.is_none());
        for job in state.jobs.iter().filter(|j| j.end().is_none()) {
            job.running.stop.store(true, Ordering::Release);
        }
    }

    fn clear(&self) {
        self.lock().jobs.retain(|j| j.end().is_none());
    }

    fn all(&self) -> Vec<(u64, String, Now)> {
        let state = self.lock();
        let one = |j: &Job| (j.number, j.name.clone(), j.now());
        state.jobs.iter().map(one).collect()
    }
}

/// The Progress panel.
pub(crate) struct Progress {
    queue: Queue,
    chosen: Option<u64>,
}

impl Progress {
    pub fn new(exports: &Exports) -> Self {
        Progress {
            queue: exports.queue.clone(),
            chosen: None,
        }
    }
}

impl Side for Progress {
    fn is(&self, _: &PanelContext<'_>, control: &Part) -> Is {
        let all = self.queue.all();
        let can = match control.id {
            "tasks" => true,
            "start_queue" => {
                let waits = all.iter().any(|(.., now)| *now == Now::Waits);
                waits && !self.queue.lock().works
            }
            "clear_done" => all.iter().any(|(.., now)| matches!(now, Now::Over(_))),
            "cancel_all" => all.iter().any(|(.., now)| !matches!(now, Now::Over(_))),
            _ => return Is::NotDone,
        };
        match can {
            true => Is::Now(Value::On(false)),
            false => Is::Idle(None),
        }
    }

    fn set(&mut self, _: &mut PanelContext<'_>, _: &Part, _: Value, _: Step) {}

    fn press(&mut self, cx: &mut PanelContext<'_>, control: &Part) {
        match control.id {
            "start_queue" => {
                if let Err(why) = self.queue.start() {
                    cx.notice(why.to_string());
                }
            }
            "clear_done" => self.queue.clear(),
            "cancel_all" => self.queue.cancel(),
            _ => {}
        }
    }

    fn rows(&self, _: &PanelContext<'_>, _: &Part) -> usize {
        self.queue.all().len()
    }

    fn row(&self, _: &PanelContext<'_>, _: &Part, i: usize) -> Row {
        // (Another thread may have taken some out since they were counted.)
        let Some((number, name, now)) = self.queue.all().into_iter().nth(i) else {
            return Row::default();
        };
        let state = match &now {
            Now::Waits => tr("Waiting").to_owned(),
            Now::Goes(part) => format!("{part} %"),
            Now::Over(End::Made(missing)) if missing.is_empty() => tr("Completed").to_owned(),
            Now::Over(End::Made(missing)) => missing.join(" "),
            Now::Over(End::Stopped) => tr("Cancelled").to_owned(),
            Now::Over(End::Failed(why)) => why.clone(),
        };
        let made = matches!(now, Now::Over(End::Made(_)));
        Row {
            id: number.to_string(),
            cells: vec![Cell::On(made), name.into(), state.into()],
            selected: self.chosen == Some(number),
            ..Row::default()
        }
    }

    fn listed(&mut self, _: &mut PanelContext<'_>, _: &Part, did: Listed) {
        if let Listed::Select(own) = did {
            self.chosen = own.last().and_then(|n| n.parse().ok());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(queue: &Queue) -> Vec<(String, Now)> {
        let all = queue.all().into_iter();
        all.map(|(_, name, now)| (name, now)).collect()
    }

    fn wait(queue: &Queue, until: impl Fn(&[(String, Now)]) -> bool) {
        for _ in 0..1000 {
            if until(&names(queue)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("{:?}", names(queue));
    }

    /// One after the other; what fails or falls over does not keep the next one; the one that
    /// goes can be stopped, and then nothing else is made.
    #[test]
    fn one_after_the_other() {
        let queue = Queue::default();
        let put = |name: &str, work: Work| {
            let file = PathBuf::from(name);
            queue.put(name.to_owned(), file, 4, work);
        };
        put(
            "first",
            Box::new(|_, done| {
                done.store(4, Ordering::Relaxed);
                End::Made(Vec::new())
            }),
        );
        put("second", Box::new(|_, _| panic!("this is meant")));
        put("third", Box::new(|_, _| End::Failed("no".into())));
        assert!(names(&queue).iter().all(|(_, now)| *now == Now::Waits));
        assert!(queue.has(Path::new("second")) && !queue.has(Path::new("other")));
        queue.start().unwrap();
        wait(&queue, |all| {
            all.iter().all(|(_, now)| matches!(now, Now::Over(_)))
        });
        let all = names(&queue);
        assert_eq!(all[0].1, Now::Over(End::Made(Vec::new())));
        assert!(matches!(all[1].1, Now::Over(End::Failed(_))));
        assert_eq!(all[2].1, Now::Over(End::Failed("no".into())));
        assert!(!queue.has(Path::new("second")));
        queue.clear();
        wait(&queue, |_| !queue.lock().works);

        put(
            "long",
            Box::new(|stop, done| {
                done.store(1, Ordering::Relaxed);
                while !stop.load(Ordering::Acquire) {
                    std::thread::sleep(Duration::from_millis(1));
                }
                End::Stopped
            }),
        );
        put("never", Box::new(|_, _| End::Made(Vec::new())));
        queue.start().unwrap();
        wait(&queue, |all| all[0].1 == Now::Goes(25));
        queue.cancel();
        wait(&queue, |all| all[0].1 == Now::Over(End::Stopped));
        assert_eq!(names(&queue).len(), 1);
    }
}

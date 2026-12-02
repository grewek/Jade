//! The writer thread: saves notes off the main thread, one at a time, in the
//! order they were asked for, so a disk flush never costs a frame (#238).

use std::collections::VecDeque;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;

/// What became of one save. `tag` is the caller's, to tell which text was
/// written; a save replaced by a newer one before it started gets none.
#[derive(Debug)]
pub struct Outcome {
    pub path: PathBuf,
    pub tag: u64,
    pub result: io::Result<()>,
}

/// Writes `text` to `path`; the real one is [`crate::Note::save_path`].
pub type WriteFn = Box<dyn Fn(&Path, &str) -> io::Result<()> + Send + 'static>;

struct Job {
    path: PathBuf,
    text: String,
    tag: u64,
}

#[derive(Default)]
struct State {
    queue: VecDeque<Job>,
    running: Option<PathBuf>,
    done: Vec<Outcome>,
    dead: bool,
    closing: bool,
}

struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

impl Shared {
    /// A panic never happens while the lock is held (writing is outside it),
    /// but a poisoned lock is still taken: the state is consistent.
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

pub struct Writer {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

/// Fails what is left when the writer thread dies, so no save is lost silently.
struct Reaper(Arc<Shared>);

impl Drop for Reaper {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            return;
        }
        let mut state = self.0.lock();
        state.dead = true;
        let lost = state
            .running
            .take()
            .into_iter()
            .map(|path| (path, 0))
            .chain(
                std::mem::take(&mut state.queue)
                    .into_iter()
                    .map(|job| (job.path, job.tag)),
            );
        let outcomes: Vec<Outcome> = lost.map(|(path, tag)| died(path, tag)).collect();
        state.done.extend(outcomes);
        self.0.changed.notify_all();
    }
}

fn died(path: PathBuf, tag: u64) -> Outcome {
    let result = Err(io::Error::other("the save thread stopped"));
    Outcome { path, tag, result }
}

impl Writer {
    /// `on_done` runs on the writer thread after each finished save, to wake
    /// whoever collects the outcomes.
    pub fn new(write: WriteFn, on_done: impl Fn() + Send + 'static) -> io::Result<Self> {
        let shared = Arc::new(Shared {
            state: Mutex::default(),
            changed: Condvar::new(),
        });
        let thread = {
            let shared = Arc::clone(&shared);
            std::thread::Builder::new()
                .name("jade-save".into())
                .spawn(move || run(&shared, &write, &on_done))?
        };
        Ok(Self {
            shared,
            thread: Some(thread),
        })
    }

    /// Queues `text` for `path`. A save of the same note that has not started
    /// yet is replaced: only the newest text is ever written.
    pub fn submit(&self, path: PathBuf, text: String, tag: u64) {
        let mut state = self.shared.lock();
        if state.dead {
            state.done.push(died(path, tag));
        } else if let Some(job) = state.queue.iter_mut().find(|job| job.path == path) {
            job.text = text;
            job.tag = tag;
        } else {
            state.queue.push_back(Job { path, text, tag });
        }
        self.shared.changed.notify_all();
    }

    /// Blocks until no save of `path` is queued or running.
    pub fn wait_path(&self, path: &Path) {
        let mut state = self.shared.lock();
        while busy(&state, Some(path)) {
            state = self.wait(state);
        }
    }

    /// Blocks until nothing is queued or running.
    pub fn wait_idle(&self) {
        let mut state = self.shared.lock();
        while busy(&state, None) {
            state = self.wait(state);
        }
    }

    fn wait<'a>(&self, state: MutexGuard<'a, State>) -> MutexGuard<'a, State> {
        self.shared
            .changed
            .wait(state)
            .unwrap_or_else(|e| e.into_inner())
    }

    /// What finished since the last call, for `path` only or for all.
    pub fn take_done(&self, path: Option<&Path>) -> Vec<Outcome> {
        let mut state = self.shared.lock();
        let (taken, kept) = std::mem::take(&mut state.done)
            .into_iter()
            .partition(|outcome| path.is_none_or(|path| outcome.path == path));
        state.done = kept;
        taken
    }
}

fn busy(state: &State, path: Option<&Path>) -> bool {
    if state.dead {
        return false;
    }
    let is = |other: &Path| path.is_none_or(|path| path == other);
    state.running.as_deref().is_some_and(is) || state.queue.iter().any(|job| is(&job.path))
}

impl Drop for Writer {
    /// What is queued is still written before the thread ends.
    fn drop(&mut self) {
        self.shared.lock().closing = true;
        self.shared.changed.notify_all();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn run(shared: &Arc<Shared>, write: &WriteFn, on_done: &dyn Fn()) {
    let _reaper = Reaper(Arc::clone(shared));
    loop {
        let job = {
            let mut state = shared.lock();
            loop {
                if let Some(job) = state.queue.pop_front() {
                    state.running = Some(job.path.clone());
                    break job;
                }
                if state.closing {
                    return;
                }
                state = shared
                    .changed
                    .wait(state)
                    .unwrap_or_else(|e| e.into_inner());
            }
        };
        let result = write(&job.path, &job.text);
        {
            let mut state = shared.lock();
            state.running = None;
            state.done.push(Outcome {
                path: job.path,
                tag: job.tag,
                result,
            });
            shared.changed.notify_all();
        }
        on_done();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    fn path(name: &str) -> PathBuf {
        PathBuf::from(name)
    }

    /// A writer that records what it writes and waits for `gate` before each.
    type Log = Arc<Mutex<Vec<(PathBuf, String)>>>;

    fn held() -> (Writer, mpsc::Sender<()>, Log) {
        let (open, gate) = mpsc::channel::<()>();
        let gate = Mutex::new(gate);
        let log = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&log);
        let write: WriteFn = Box::new(move |path, text| {
            gate.lock().unwrap().recv().ok();
            seen.lock()
                .unwrap()
                .push((path.to_path_buf(), text.to_string()));
            Ok(())
        });
        (Writer::new(write, || {}).unwrap(), open, log)
    }

    #[test]
    fn submit_returns_while_the_writer_is_held() {
        let (writer, open, log) = held();
        writer.submit(path("a"), "one".into(), 1);
        assert!(log.lock().unwrap().is_empty(), "nothing written yet");
        open.send(()).unwrap();
        writer.wait_idle();
        assert_eq!(log.lock().unwrap().len(), 1);
    }

    #[test]
    fn a_save_that_has_not_started_is_replaced() {
        let (writer, open, log) = held();
        writer.submit(path("busy"), "x".into(), 1);
        // "busy" is now running or about to; "a" queues behind it.
        writer.submit(path("a"), "old".into(), 2);
        writer.submit(path("a"), "new".into(), 3);
        open.send(()).unwrap();
        open.send(()).unwrap();
        writer.wait_idle();
        let log = log.lock().unwrap();
        let wrote: Vec<_> = log.iter().filter(|(p, _)| p == &path("a")).collect();
        assert_eq!(wrote.len(), 1);
        assert_eq!(wrote[0].1, "new");
        let done = writer.take_done(Some(&path("a")));
        assert_eq!(done.len(), 1);
        assert_eq!(done[0].tag, 3);
    }

    #[test]
    fn saves_of_different_notes_are_written_in_order() {
        let (writer, open, log) = held();
        for (i, name) in ["a", "b", "c"].into_iter().enumerate() {
            writer.submit(path(name), name.into(), i as u64);
            open.send(()).unwrap();
        }
        writer.wait_idle();
        let order: Vec<_> = log.lock().unwrap().iter().map(|(p, _)| p.clone()).collect();
        assert_eq!(order, [path("a"), path("b"), path("c")]);
    }

    #[test]
    fn a_failed_write_is_reported_with_its_tag() {
        let write: WriteFn = Box::new(|_, _| Err(io::Error::other("disk full")));
        let writer = Writer::new(write, || {}).unwrap();
        writer.submit(path("a"), "t".into(), 7);
        writer.wait_path(&path("a"));
        let done = writer.take_done(None);
        assert_eq!((done[0].tag, done[0].result.is_err()), (7, true));
        assert!(writer.take_done(None).is_empty(), "taken once");
    }

    #[test]
    fn a_writer_that_panics_fails_the_save_and_every_later_one() {
        let write: WriteFn = Box::new(|_, _| panic!("writer bug"));
        let writer = Writer::new(write, || {}).unwrap();
        writer.submit(path("a"), "t".into(), 1);
        writer.submit(path("b"), "t".into(), 2);
        writer.wait_idle();
        writer.submit(path("c"), "t".into(), 3);
        let done = writer.take_done(None);
        let mut paths: Vec<_> = done.iter().map(|o| o.path.clone()).collect();
        paths.sort();
        assert_eq!(paths, [path("a"), path("b"), path("c")]);
        assert!(done.iter().all(|o| o.result.is_err()));
    }

    #[test]
    fn waiting_for_one_note_leaves_the_others_alone() {
        let (writer, open, _log) = held();
        writer.submit(path("a"), "t".into(), 1);
        open.send(()).unwrap();
        writer.wait_path(&path("a"));
        writer.wait_path(&path("never-saved"));
        assert_eq!(writer.take_done(Some(&path("b"))).len(), 0);
        assert_eq!(writer.take_done(Some(&path("a"))).len(), 1);
    }

    #[test]
    fn dropping_the_writer_writes_what_is_queued() {
        let (writer, open, log) = held();
        writer.submit(path("a"), "t".into(), 1);
        open.send(()).unwrap();
        drop(writer);
        assert_eq!(log.lock().unwrap().len(), 1);
    }
}

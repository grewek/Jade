//! The writer thread: saves notes off the main thread, one at a time, in the
//! order they were asked for, so a disk flush never costs a frame (#238).

use std::collections::VecDeque;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;

use crate::links::link_targets;

/// What became of one save. `tag` is the caller's, to tell which text was
/// written; a save replaced by a newer one before it started gets none.
#[derive(Debug)]
pub struct Outcome {
    pub path: PathBuf,
    pub tag: u64,
    pub result: io::Result<()>,
    request: u64,
}

/// Writes `text` to `path`; the real one is [`crate::Note::save_path`].
pub type WriteFn = Box<dyn Fn(&Path, &str) -> io::Result<()> + Send + 'static>;

/// One request, from [`Writer::submit`] to its [`Outcome`].
struct Save {
    path: PathBuf,
    tag: u64,
    /// Unique per writer, unlike the caller's tag.
    request: u64,
}

impl Save {
    fn finish(self, result: io::Result<()>) -> Outcome {
        Outcome {
            path: self.path,
            tag: self.tag,
            result,
            request: self.request,
        }
    }

    fn lost(self) -> Outcome {
        self.finish(Err(io::Error::other("the save thread stopped")))
    }
}

/// The link targets of a text that was written, scanned by the writer from the
/// copy it holds (#242).
pub struct Scan {
    pub path: PathBuf,
    pub links: Box<[Box<str>]>,
}

struct Job {
    save: Save,
    text: Arc<String>,
}

#[derive(Default)]
struct State {
    queue: VecDeque<Job>,
    running: Option<Save>,
    requests: u64,
    done: Vec<Outcome>,
    /// In request order: the writer is one thread.
    scans: Vec<Scan>,
    dead: bool,
    closing: bool,
}

struct Shared {
    state: Mutex<State>,
    changed: Condvar,
    on_done: Box<dyn Fn() + Send + Sync>,
}

impl Shared {
    /// Runs `on_done`; call without the lock. A panic in it is contained: this
    /// runs while the writer thread unwinds, where a second one would abort.
    fn announce(&self) {
        let _ = catch_unwind(AssertUnwindSafe(|| (self.on_done)()));
    }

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
        {
            let mut state = self.0.lock();
            state.dead = true;
            let queued = std::mem::take(&mut state.queue);
            let lost: Vec<Outcome> = state
                .running
                .take()
                .into_iter()
                .chain(queued.into_iter().map(|job| job.save))
                .map(Save::lost)
                .collect();
            state.done.extend(lost);
            self.0.changed.notify_all();
        }
        self.0.announce();
    }
}

impl Writer {
    /// `on_done` runs after each finished or failed save, to wake whoever
    /// collects the outcomes: on the writer thread, or in [`Self::submit`]
    /// once that thread is dead.
    pub fn new(write: WriteFn, on_done: impl Fn() + Send + Sync + 'static) -> io::Result<Self> {
        let shared = Arc::new(Shared {
            state: Mutex::default(),
            changed: Condvar::new(),
            on_done: Box::new(on_done),
        });
        let thread = {
            let shared = Arc::clone(&shared);
            std::thread::Builder::new()
                .name("jade-save".into())
                .spawn(move || run(&shared, &write))?
        };
        Ok(Self {
            shared,
            thread: Some(thread),
        })
    }

    /// Queues `text` for `path` and returns the request's number. A save of
    /// the same note that has not started yet is replaced: only the newest
    /// text is ever written.
    pub fn submit(&self, path: PathBuf, text: Arc<String>, tag: u64) -> u64 {
        let mut state = self.shared.lock();
        state.requests += 1;
        let request = state.requests;
        let save = Save { path, tag, request };
        let dead = state.dead;
        if dead {
            state.done.push(save.lost());
        } else if let Some(job) = state.queue.iter_mut().find(|j| j.save.path == save.path) {
            *job = Job { save, text };
        } else {
            state.queue.push_back(Job { save, text });
        }
        self.shared.changed.notify_all();
        drop(state);
        if dead {
            self.shared.announce();
        }
        request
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

    /// Whether nothing is queued or running (a dead writer counts as idle).
    pub fn is_idle(&self) -> bool {
        !busy(&self.shared.lock(), None)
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

    /// The scans that finished since the last call, oldest first. A save
    /// counts as pending until its scan is here, so a barrier never misses one.
    pub fn take_scans(&self) -> Vec<Scan> {
        std::mem::take(&mut self.shared.lock().scans)
    }

    /// The outcome of one request, if it has finished.
    pub fn take_request(&self, request: u64) -> Option<Outcome> {
        let mut state = self.shared.lock();
        let index = state.done.iter().position(|o| o.request == request)?;
        Some(state.done.remove(index))
    }
}

fn busy(state: &State, path: Option<&Path>) -> bool {
    if state.dead {
        return false;
    }
    let is = |other: &Path| path.is_none_or(|path| path == other);
    state.running.as_ref().is_some_and(|save| is(&save.path))
        || state.queue.iter().any(|job| is(&job.save.path))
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

fn run(shared: &Arc<Shared>, write: &WriteFn) {
    let _reaper = Reaper(Arc::clone(shared));
    loop {
        let (path, text) = {
            let mut state = shared.lock();
            loop {
                if let Some(Job { save, text }) = state.queue.pop_front() {
                    let path = save.path.clone();
                    state.running = Some(save);
                    break (path, text);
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
        let result = write(&path, &text);
        // After the write, off the main thread, from the copy already held.
        let links = result.is_ok().then(|| link_targets(&text));
        drop(text);
        {
            let mut state = shared.lock();
            if let Some(links) = links {
                state.scans.push(Scan {
                    path: path.clone(),
                    links,
                });
            }
            if let Some(save) = state.running.take() {
                state.done.push(save.finish(result));
            }
            shared.changed.notify_all();
        }
        (shared.on_done)();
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
        writer.submit(path("a"), Arc::new("one".into()), 1);
        assert!(log.lock().unwrap().is_empty(), "nothing written yet");
        open.send(()).unwrap();
        writer.wait_idle();
        assert_eq!(log.lock().unwrap().len(), 1);
    }

    #[test]
    fn a_save_that_has_not_started_is_replaced() {
        let (writer, open, log) = held();
        writer.submit(path("busy"), Arc::new("x".into()), 1);
        // "busy" is now running or about to; "a" queues behind it.
        writer.submit(path("a"), Arc::new("old".into()), 2);
        writer.submit(path("a"), Arc::new("new".into()), 3);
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
            writer.submit(path(name), Arc::new(name.into()), i as u64);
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
        writer.submit(path("a"), Arc::new("t".into()), 7);
        writer.wait_path(&path("a"));
        let done = writer.take_done(None);
        assert_eq!((done[0].tag, done[0].result.is_err()), (7, true));
        assert!(writer.take_done(None).is_empty(), "taken once");
    }

    #[test]
    fn a_writer_that_panics_fails_the_save_and_every_later_one() {
        let (open, gate) = mpsc::channel::<()>();
        let gate = Mutex::new(gate);
        let write: WriteFn = Box::new(move |_, _| {
            gate.lock().unwrap().recv().ok();
            panic!("writer bug")
        });
        let (woke, wakes) = mpsc::channel();
        let writer = Writer::new(write, move || woke.send(()).unwrap()).unwrap();
        writer.submit(path("a"), Arc::new("t".into()), 1);
        writer.submit(path("b"), Arc::new("t".into()), 2);
        open.send(()).unwrap();
        let patience = std::time::Duration::from_secs(10);
        wakes
            .recv_timeout(patience)
            .expect("told of the lost saves");
        writer.submit(path("c"), Arc::new("t".into()), 3);
        wakes.try_recv().expect("told of a later save at once");
        let done = writer.take_done(None);
        let lost: Vec<_> = done.iter().map(|o| (o.path.clone(), o.tag)).collect();
        assert_eq!(lost, [(path("a"), 1), (path("b"), 2), (path("c"), 3)]);
        assert!(done.iter().all(|o| o.result.is_err()));
    }

    #[test]
    fn a_written_text_is_scanned_in_request_order() {
        let (writer, open, _log) = held();
        writer.submit(path("a"), Arc::new("[[one]]".into()), 1);
        writer.submit(path("b"), Arc::new("[[two]]".into()), 2);
        assert!(writer.take_scans().is_empty(), "nothing written yet");
        open.send(()).unwrap();
        open.send(()).unwrap();
        writer.wait_idle();
        let scans = writer.take_scans();
        let seen: Vec<_> = scans
            .iter()
            .map(|s| (s.path.clone(), &*s.links[0]))
            .collect();
        assert_eq!(seen, [(path("a"), "one"), (path("b"), "two")]);
    }

    #[test]
    fn a_failed_write_is_not_scanned() {
        let write: WriteFn = Box::new(|_, _| Err(io::Error::other("disk full")));
        let writer = Writer::new(write, || {}).unwrap();
        writer.submit(path("a"), Arc::new("[[x]]".into()), 1);
        writer.wait_idle();
        assert!(writer.take_scans().is_empty());
    }

    #[test]
    fn waiting_for_one_note_leaves_the_others_alone() {
        let (writer, open, _log) = held();
        writer.submit(path("a"), Arc::new("t".into()), 1);
        open.send(()).unwrap();
        writer.wait_path(&path("a"));
        writer.wait_path(&path("never-saved"));
        assert_eq!(writer.take_done(Some(&path("b"))).len(), 0);
        assert_eq!(writer.take_done(Some(&path("a"))).len(), 1);
    }

    #[test]
    fn dropping_the_writer_writes_what_is_queued() {
        let (writer, open, log) = held();
        writer.submit(path("a"), Arc::new("t".into()), 1);
        open.send(()).unwrap();
        drop(writer);
        assert_eq!(log.lock().unwrap().len(), 1);
    }
}

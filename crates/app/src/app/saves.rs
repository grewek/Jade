//! Saving open notes: the main thread asks, the vault's writer thread writes
//! (#238), and what became of each save comes back here.

use std::future::poll_fn;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Poll, Waker};

use jade_core::{Note, Outcome, REWRITE_TAG, Vault};

use super::tabs::Notice;
use super::*;

/// The notes whose save failed, and the system's error for the first, for the
/// action the failure refused.
#[derive(Default)]
pub(super) struct SaveFailure {
    pub(super) titles: Vec<String>,
    pub(super) error: String,
}

impl SaveFailure {
    fn add(&mut self, title: String, error: String) {
        if self.titles.is_empty() {
            self.error = error;
        }
        self.titles.push(title);
    }

    fn merge(&mut self, other: Self) {
        if self.titles.is_empty() {
            self.error = other.error;
        }
        self.titles.extend(other.titles);
    }

    fn into_result(self) -> Result<(), Self> {
        if self.titles.is_empty() {
            Ok(())
        } else {
            Err(self)
        }
    }
}

/// What the user asked for when a failed save stopped it: done if they choose
/// to lose the text.
#[derive(Clone)]
pub(super) enum Closing {
    /// Close the tab of this note.
    Tab(String),
    /// Show note `to` in the tab of note `from`.
    Replace { from: String, to: String },
    /// Close the window, which quits.
    Quit,
}

/// Wakes the main thread when the writer has finished a save.
#[derive(Default)]
pub(super) struct Signal {
    raised: AtomicBool,
    waker: Mutex<Option<Waker>>,
}

impl Signal {
    fn raise(&self) {
        self.raised.store(true, Ordering::Release);
        let waker = self.waker.lock().ok().and_then(|mut w| w.take());
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    /// Ready once raised since the last time it was ready.
    async fn raised(&self) {
        poll_fn(|task| {
            if self.raised.swap(false, Ordering::AcqRel) {
                return Poll::Ready(());
            }
            if let Ok(mut waker) = self.waker.lock() {
                *waker = Some(task.waker().clone());
            }
            // Raised between the check and the store: nobody would wake us.
            if self.raised.swap(false, Ordering::AcqRel) {
                Poll::Ready(())
            } else {
                Poll::Pending
            }
        })
        .await;
    }
}

/// Makes `vault` write through the fault hook and wake `signal` after each save.
pub(super) fn install_save_hooks(vault: &mut Vault, signal: &Arc<Signal>) {
    let signal = Arc::clone(signal);
    vault.set_save_hooks(
        Box::new(|path, text| match debug_server::faults::save_error() {
            Some(error) => Err(error),
            None => Note::save_path(path, text),
        }),
        move || signal.raise(),
    );
}

impl JadeApp {
    /// Starts collecting the outcomes of saves the writer finishes on its own
    /// (the autosave's).
    pub(super) fn watch_saves(signal: Arc<Signal>, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            loop {
                signal.raised().await;
                if this.update(cx, |this, cx| this.collect_saves(cx)).is_err() {
                    break;
                }
            }
        })
    }

    pub(super) fn collect_saves(&mut self, cx: &mut Context<Self>) {
        let outcomes = self.vault.take_save_outcomes(None);
        self.apply_outcomes(outcomes, Notice::OncePerRun, cx);
        cx.notify();
    }

    /// Waits for every save to be written, then takes in what became of them.
    /// For the debug harness, so a check of the disk sees the autosave.
    #[cfg(any(test, feature = "debug-socket"))]
    pub(crate) fn settle_saves(&mut self, cx: &mut Context<Self>) {
        self.vault.wait_for_saves();
        self.collect_saves(cx);
    }

    /// Hands the tab's text to the writer. Takes the one copy a save costs
    /// (#239); the vault's links follow once the writer has scanned it. `Err`
    /// is the error when the request itself failed.
    pub(super) fn request_save(
        &mut self,
        ix: usize,
        notice: Notice,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let tab = &self.tabs[ix];
        let text = debug_server::faults::saved(tab.editor.read(cx).buffer().snapshot());
        let (id, tag) = (tab.note_id.clone(), tab.edits);
        debug_assert_ne!(
            tag, REWRITE_TAG,
            "a tab's edit count is never a rewrite's tag"
        );
        match self.vault.request_save(&id, text, tag) {
            Ok(()) => {
                self.content_generation += 1;
                Ok(())
            }
            Err(error) => {
                let error = error.to_string();
                self.tabs[ix].dirty = true;
                let told = std::mem::replace(&mut self.tabs[ix].save_failed, true);
                if notice == Notice::OncePerRun && !told {
                    Self::tell_save_failed(vec![self.tab_title(ix)], error.clone(), cx);
                }
                Err(error)
            }
        }
    }

    fn tab_title(&self, ix: usize) -> String {
        let id = &self.tabs[ix].note_id;
        self.vault
            .note(id)
            .map_or_else(|| id.clone(), |note| note.title.clone())
    }

    /// The tab's save, written before this returns: for the actions that must
    /// know the result (switching the tab's note, closing it). On `Err` the
    /// caller says why, or asks.
    pub(super) fn persist_tab(
        &mut self,
        ix: usize,
        notice: Notice,
        cx: &mut Context<Self>,
    ) -> Result<(), SaveFailure> {
        if let Err(error) = self.request_save(ix, notice, cx) {
            let mut failure = SaveFailure::default();
            failure.add(self.tab_title(ix), error);
            return Err(failure);
        }
        let id = self.tabs[ix].note_id.clone();
        self.vault.wait_for_save_of(&id);
        let outcomes = self.vault.take_save_outcomes(Some(&id));
        self.apply_outcomes(outcomes, notice, cx).into_result()
    }

    /// Saves every open note and waits for all of them, even when one fails:
    /// before vault operations that change note ids, and at quit. Unlike the
    /// autosave this does not rely on `dirty`, which is set by an event that
    /// can still be queued. `Err` names every note whose save failed.
    pub(super) fn persist_all_tabs(
        &mut self,
        notice: Notice,
        cx: &mut Context<Self>,
    ) -> Result<(), SaveFailure> {
        let mut failure = SaveFailure::default();
        for ix in 0..self.tabs.len() {
            if let Err(error) = self.request_save(ix, notice, cx) {
                failure.add(self.tab_title(ix), error);
            }
        }
        self.vault.wait_for_saves();
        let outcomes = self.vault.take_save_outcomes(None);
        failure.merge(self.apply_outcomes(outcomes, notice, cx));
        failure.into_result()
    }

    /// Persists the dirty tabs, and re-renders so e.g. the backlinks panel
    /// reflects newly-typed wikilinks. Only dirty ones: a background tab
    /// holding a huge note must not be rewritten for every edit elsewhere.
    /// Does not wait: the results arrive through [`Self::collect_saves`].
    pub(super) fn save_dirty_tabs(&mut self, cx: &mut Context<Self>) {
        self.tabs.set_autosave(None);
        for ix in 0..self.tabs.len() {
            if self.tabs[ix].dirty {
                let _ = self.request_save(ix, Notice::OncePerRun, cx);
            }
        }
        cx.notify();
    }

    /// A save that worked clears the tab's `dirty` unless it was edited since
    /// the text was taken (`tag` is its edit count then); one that failed
    /// leaves it dirty and tells the user once per run, or never when `notice`
    /// says the caller will. Search and backlink contexts read the disk, so
    /// they go stale only now. A failure that a later save of the same note
    /// followed is passed over: that one's result says whether the text is on
    /// disk. Returns the open notes whose save failed; a failed link rewrite
    /// is told with the other rewrites instead.
    pub(super) fn apply_outcomes(
        &mut self,
        outcomes: Vec<Outcome>,
        notice: Notice,
        cx: &mut Context<Self>,
    ) -> SaveFailure {
        let mut failure = SaveFailure::default();
        let mut outcomes = outcomes.into_iter();
        while let Some(outcome) = outcomes.next() {
            let mut later = outcomes.as_slice().iter();
            if outcome.result.is_err() && later.any(|next| next.path == outcome.path) {
                continue;
            }
            let ix = self.tabs.iter().position(|tab| {
                self.vault
                    .note(&tab.note_id)
                    .is_some_and(|note| note.path == outcome.path)
            });
            match outcome.result {
                Ok(()) => {
                    self.search.mark_stale();
                    self.content_generation += 1;
                    if let Some(tab) = ix.map(|ix| &mut self.tabs[ix]) {
                        tab.save_failed = false;
                        tab.dirty &= tab.edits != outcome.tag;
                    }
                }
                Err(error) => {
                    let error = error.to_string();
                    if outcome.tag == REWRITE_TAG {
                        let name = outcome.path.file_stem().unwrap_or_default();
                        self.failed_rewrites
                            .push((name.to_string_lossy().into_owned(), error));
                        // Told with the rest of the rewrites, not as a save.
                        if let Some(ix) = ix {
                            self.tabs[ix].dirty = true;
                        }
                        continue;
                    }
                    let Some(ix) = ix else { continue };
                    self.tabs[ix].dirty = true;
                    let told = std::mem::replace(&mut self.tabs[ix].save_failed, true);
                    let title = self.tab_title(ix);
                    if notice == Notice::OncePerRun && !told {
                        Self::tell_save_failed(vec![title.clone()], error.clone(), cx);
                    }
                    failure.add(title, error);
                }
            }
        }
        self.tell_failed_rewrites(cx);
        failure
    }

    /// Queues the rewrites that could not be handed to the writer for
    /// [`Self::tell_failed_rewrites`].
    pub(super) fn tell_rewrites_failed(
        &mut self,
        ids: &[String],
        error: &str,
        cx: &mut Context<Self>,
    ) {
        for id in ids {
            let name = id.rsplit('/').next().unwrap_or(id);
            self.failed_rewrites
                .push((name.to_string(), error.to_string()));
        }
        self.tell_failed_rewrites(cx);
    }

    /// One dialog for the failed rewrites of a run, once the writer is idle:
    /// outcomes arrive in batches, and every rewrite of the run has reported
    /// by then. Failures of an earlier rename join the run.
    fn tell_failed_rewrites(&mut self, cx: &mut Context<Self>) {
        if self.failed_rewrites.is_empty() || !self.vault.saves_idle() {
            return;
        }
        let failed = std::mem::take(&mut self.failed_rewrites);
        let error = failed[0].1.clone();
        let titles = failed.into_iter().map(|(title, _)| title).collect();
        Self::show_rewrites_failed(titles, error, cx);
    }
}

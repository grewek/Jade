//! A vault's saves: requested on the main thread, written by the writer
//! thread (#238). The cached links follow the write: the writer scans the text it
//! wrote, and the main thread applies the scan.

use std::path::Path;
use std::sync::Arc;

use super::{Vault, not_found};
use crate::note::Note;
use crate::writer::{Outcome, WriteFn, Writer};

type OnDone = Box<dyn Fn() + Send + Sync>;

#[derive(Default)]
pub(super) struct Saves {
    hooks: Option<(WriteFn, OnDone)>,
    writer: Option<Writer>,
}

impl Saves {
    pub(super) fn wait_path(&self, path: &Path) {
        if let Some(writer) = &self.writer {
            writer.wait_path(path);
        }
    }

    pub(super) fn is_idle(&self) -> bool {
        self.writer.as_ref().is_none_or(Writer::is_idle)
    }

    pub(super) fn wait_idle(&self) {
        if let Some(writer) = &self.writer {
            writer.wait_idle();
        }
    }
}

impl Vault {
    /// Replaces how saves are written and what runs after each finished or
    /// failed one: on the writer thread, or on the caller's once that thread
    /// is dead. Only before the first save.
    pub fn set_save_hooks(&mut self, write: WriteFn, on_done: impl Fn() + Send + Sync + 'static) {
        assert!(self.saves.writer.is_none(), "the writer already runs");
        self.saves.hooks = Some((write, Box::new(on_done)));
    }

    /// Queues `text` as the note's content. The writer scans it for links once
    /// it is written; they reach the cache by [`Self::take_save_outcomes`], in request
    /// order. `tag` comes back with the [`Outcome`].
    pub fn request_save(&mut self, id: &str, text: Arc<String>, tag: u64) -> std::io::Result<()> {
        self.queue_save(id, text, tag).map(drop)
    }

    /// [`Self::request_save`], returning the writer's request number.
    fn queue_save(&mut self, id: &str, text: Arc<String>, tag: u64) -> std::io::Result<u64> {
        let path = self
            .notes
            .get(id)
            .ok_or_else(|| not_found(id))?
            .path
            .clone();
        if self.saves.writer.is_none() {
            let (write, on_done) = self
                .saves
                .hooks
                .take()
                .unwrap_or_else(|| (Box::new(Note::save_path), Box::new(|| {})));
            self.saves.writer = Some(Writer::new(write, on_done)?);
        }
        let Some(writer) = &self.saves.writer else {
            return Err(std::io::Error::other("no save thread"));
        };
        Ok(writer.submit(path, text, tag))
    }

    /// Blocks until every queued save is written and scanned, and applies the
    /// links. The outcomes stay for [`Self::take_save_outcomes`].
    pub fn wait_for_saves(&mut self) {
        self.wait_until_saved();
        self.apply_scans();
    }

    /// [`Self::wait_for_saves`] for a reader of the files only, not the links.
    pub(crate) fn wait_until_saved(&self) {
        self.saves.wait_idle();
    }

    /// Moves the links the writer has scanned into the cache and drops the
    /// backlink index. Call before reading `wikilinks` after a wait, and
    /// before notes move. Scans of a note that is gone are dropped.
    pub(super) fn apply_scans(&mut self) {
        let scans = self.saves.writer.as_ref().map(Writer::take_scans);
        for scan in scans.into_iter().flatten() {
            let id = self.notes.values().find(|n| n.path == scan.path);
            if let Some(id) = id.map(|n| n.id.clone()) {
                self.wikilinks.insert(id, scan.links);
                self.backlink_index.take();
            }
        }
    }

    /// Whether the writer has nothing queued or running: every outcome of an
    /// earlier request is then ready to be taken.
    pub fn saves_idle(&self) -> bool {
        self.saves.is_idle()
    }

    /// Blocks until the note's queued save, if any, is written.
    pub fn wait_for_save_of(&self, id: &str) {
        if let Some(note) = self.notes.get(id) {
            self.saves.wait_path(&note.path);
        }
    }

    /// The saves that finished since the last call, of one note or of all.
    pub fn take_save_outcomes(&mut self, id: Option<&str>) -> Vec<Outcome> {
        let path = id.and_then(|id| self.notes.get(id)).map(|n| n.path.clone());
        let taken = match (&self.saves.writer, id.is_some() == path.is_some()) {
            (Some(writer), true) => writer.take_done(path.as_deref()),
            _ => Vec::new(),
        };
        // After taking: a save's scan is queued with its outcome, so every
        // outcome taken has its links applied here.
        self.apply_scans();
        taken
    }

    /// Writes `text` and waits for it: for callers with nothing else to do.
    /// Outcomes of other requests stay for [`Self::take_save_outcomes`].
    pub fn save_note(&mut self, id: &str, text: &str) -> std::io::Result<()> {
        // An earlier save still queued would be replaced and report nothing.
        self.wait_for_save_of(id);
        let request = self.queue_save(id, Arc::new(text.to_string()), 0)?;
        self.wait_for_save_of(id);
        self.apply_scans();
        let writer = self.saves.writer.as_ref();
        match writer.and_then(|writer| writer.take_request(request)) {
            Some(outcome) => outcome.result,
            None => Err(std::io::Error::other("the save reported no result")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn temp_vault() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    #[test]
    fn save_note_persists_to_disk() {
        let dir = temp_vault();
        std::fs::write(dir.path().join("Note.md"), "old content").unwrap();
        let mut vault = Vault::open(dir.path()).unwrap();

        vault.save_note("Note", "new content").unwrap();

        assert_eq!(vault.read_note("Note").unwrap(), "new content");
        let on_disk = std::fs::read_to_string(dir.path().join("Note.md")).unwrap();
        assert_eq!(on_disk, "new content");
    }

    #[test]
    fn creating_a_note_does_not_wait_for_pending_saves() {
        let dir = temp_vault();
        std::fs::write(dir.path().join("A.md"), "old").unwrap();
        let (mut vault, open) = held_vault(dir.path());
        vault.request_save("A", Arc::new("new".into()), 1).unwrap();

        vault.create_note("B", None).unwrap();

        assert!(vault.take_save_outcomes(None).is_empty(), "still held");
        open.send(()).unwrap();
    }

    #[test]
    fn a_save_refreshes_the_cached_links_from_the_given_text() {
        let dir = temp_vault();
        std::fs::write(dir.path().join("A.md"), "no links").unwrap();
        std::fs::write(dir.path().join("B.md"), "b").unwrap();
        let mut vault = Vault::open(dir.path()).unwrap();
        assert!(!vault.backlinks().contains_key("B"));

        vault.save_note("A", "now links to [[B]]").unwrap();
        assert_eq!(vault.backlinks().get("B"), Some(&vec!["A".to_string()]));
        vault.save_note("A", "link removed").unwrap();
        assert!(!vault.backlinks().contains_key("B"));
    }

    /// A vault whose writer waits for the test before each write.
    fn held_vault(dir: &Path) -> (Vault, std::sync::mpsc::Sender<()>) {
        let (open, gate) = std::sync::mpsc::channel::<()>();
        let gate = std::sync::Mutex::new(gate);
        let mut vault = Vault::open(dir).unwrap();
        vault.set_save_hooks(
            Box::new(move |path, text| {
                gate.lock().unwrap().recv().ok();
                Note::save_path(path, text)
            }),
            || {},
        );
        (vault, open)
    }

    #[test]
    fn a_save_hands_the_writer_the_text_it_was_given_without_copying_it() {
        let dir = temp_vault();
        std::fs::write(dir.path().join("A.md"), "old").unwrap();
        let text = Arc::new("new text".to_string());
        let seen = Arc::new(std::sync::Mutex::new(None));
        let mut vault = Vault::open(dir.path()).unwrap();
        let record = Arc::clone(&seen);
        vault.set_save_hooks(
            Box::new(move |path, text| {
                *record.lock().unwrap() = Some(text.as_ptr() as usize);
                Note::save_path(path, text)
            }),
            || {},
        );

        vault.request_save("A", Arc::clone(&text), 1).unwrap();
        vault.wait_for_saves();

        assert_eq!(*seen.lock().unwrap(), Some(text.as_ptr() as usize));
        assert_eq!(Arc::strong_count(&text), 1, "the writer let go of it");
    }

    #[test]
    fn a_request_neither_waits_for_the_disk_nor_scans_and_the_links_follow_the_write() {
        let dir = temp_vault();
        std::fs::write(dir.path().join("A.md"), "old").unwrap();
        std::fs::write(dir.path().join("B.md"), "b").unwrap();
        let (mut vault, open) = held_vault(dir.path());

        vault
            .request_save("A", Arc::new("links to [[B]]".into()), 1)
            .unwrap();

        assert_eq!(
            std::fs::read_to_string(dir.path().join("A.md")).unwrap(),
            "old"
        );
        assert!(!vault.backlinks().contains_key("B"), "not scanned yet");
        open.send(()).unwrap();
        vault.wait_for_saves();
        assert_eq!(
            std::fs::read_to_string(dir.path().join("A.md")).unwrap(),
            "links to [[B]]"
        );
        assert_eq!(vault.backlinks().get("B"), Some(&vec!["A".to_string()]));
    }

    #[test]
    fn taking_the_outcomes_applies_the_links_of_the_finished_saves() {
        let dir = temp_vault();
        std::fs::write(dir.path().join("A.md"), "old").unwrap();
        std::fs::write(dir.path().join("B.md"), "b").unwrap();
        let (mut vault, open) = held_vault(dir.path());
        vault
            .request_save("A", Arc::new("[[B]]".into()), 1)
            .unwrap();
        open.send(()).unwrap();
        vault.wait_for_save_of("A");

        assert_eq!(vault.take_save_outcomes(None).len(), 1);

        assert_eq!(vault.backlinks().get("B"), Some(&vec!["A".to_string()]));
    }

    #[test]
    fn renaming_the_note_right_after_its_save_keeps_its_new_links() {
        let dir = temp_vault();
        std::fs::write(dir.path().join("A.md"), "old").unwrap();
        std::fs::write(dir.path().join("B.md"), "b").unwrap();
        let (mut vault, open) = held_vault(dir.path());
        vault
            .request_save("A", Arc::new("see [[B]]".into()), 1)
            .unwrap();
        open.send(()).unwrap();

        let new_id = vault.rename_note("A", "Z").unwrap();

        assert_eq!(vault.backlinks().get("B"), Some(&vec![new_id]));
    }

    #[test]
    fn two_saves_in_a_row_end_with_the_links_of_the_second_text() {
        let dir = temp_vault();
        for name in ["A", "B", "C"] {
            std::fs::write(dir.path().join(format!("{name}.md")), "x").unwrap();
        }
        let (mut vault, open) = held_vault(dir.path());
        vault
            .request_save("A", Arc::new("[[B]]".into()), 1)
            .unwrap();
        vault
            .request_save("A", Arc::new("[[C]]".into()), 2)
            .unwrap();
        (0..2).for_each(|_| open.send(()).unwrap());

        vault.wait_for_saves();

        assert!(!vault.backlinks().contains_key("B"));
        assert_eq!(vault.backlinks().get("C"), Some(&vec!["A".to_string()]));
    }

    #[test]
    fn a_rename_right_after_a_save_that_adds_a_link_sees_the_link() {
        let dir = temp_vault();
        std::fs::write(dir.path().join("A.md"), "old").unwrap();
        std::fs::write(dir.path().join("B.md"), "b").unwrap();
        let (mut vault, open) = held_vault(dir.path());
        vault
            .request_save("A", Arc::new("see [[B]]".into()), 1)
            .unwrap();
        let release = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(50));
            open.send(()).unwrap();
        });

        let new_id = vault.rename_note_updating_links("B", "C").unwrap();

        release.join().unwrap();
        vault.wait_for_saves();
        assert_eq!(new_id.new_id, "C");
        let text = std::fs::read_to_string(dir.path().join("A.md")).unwrap();
        assert_eq!(text, "see [[C]]");
        assert_eq!(vault.backlinks().get("C"), Some(&vec!["A".to_string()]));
    }

    #[test]
    fn a_rename_does_not_wait_for_the_writer_to_rewrite_the_links() {
        let dir = temp_vault();
        std::fs::write(dir.path().join("A.md"), "see [[B]]").unwrap();
        std::fs::write(dir.path().join("D.md"), "and [[B]]").unwrap();
        std::fs::write(dir.path().join("B.md"), "b").unwrap();
        let (mut vault, open) = held_vault(dir.path());

        let done = vault.rename_note_updating_links("B", "C").unwrap();

        assert_eq!(
            (done.rewritten, done.failed),
            (["A", "D"].map(String::from).to_vec(), vec![])
        );
        let on_disk = std::fs::read_to_string(dir.path().join("A.md")).unwrap();
        assert_eq!(on_disk, "see [[B]]", "the writer has not run yet");
        open.send(()).unwrap();
        open.send(()).unwrap();
        vault.wait_for_saves();
        for (file, text) in [("A.md", "see [[C]]"), ("D.md", "and [[C]]")] {
            assert_eq!(
                std::fs::read_to_string(dir.path().join(file)).unwrap(),
                text
            );
        }
        assert_eq!(vault.backlinks().get("C").map(Vec::len), Some(2));
    }

    #[test]
    fn a_failed_rewrite_is_reported_and_leaves_the_note_as_it_was() {
        let dir = temp_vault();
        std::fs::write(dir.path().join("A.md"), "see [[B]]").unwrap();
        std::fs::write(dir.path().join("D.md"), "and [[B]]").unwrap();
        std::fs::write(dir.path().join("B.md"), "b").unwrap();
        let mut vault = Vault::open(dir.path()).unwrap();
        vault.set_save_hooks(
            Box::new(|path, text| {
                if path.ends_with("A.md") {
                    return Err(std::io::Error::other("disk full"));
                }
                Note::save_path(path, text)
            }),
            || {},
        );

        let done = vault.rename_note_updating_links("B", "C").unwrap();
        vault.wait_for_saves();

        assert_eq!(done.rewritten, ["A", "D"]);
        let outcomes = vault.take_save_outcomes(None);
        let failed: Vec<_> = outcomes.iter().filter(|o| o.result.is_err()).collect();
        assert_eq!(failed.len(), 1);
        assert!(failed[0].path.ends_with("A.md") && failed[0].tag == crate::REWRITE_TAG);
        let read = |file| std::fs::read_to_string(dir.path().join(file)).unwrap();
        assert_eq!(
            (read("A.md"), read("D.md")),
            ("see [[B]]".into(), "and [[C]]".into())
        );
    }

    #[test]
    fn a_newer_save_after_a_rename_is_not_overwritten_by_the_rewrite() {
        let dir = temp_vault();
        std::fs::write(dir.path().join("A.md"), "see [[B]]").unwrap();
        std::fs::write(dir.path().join("B.md"), "b").unwrap();
        let (mut vault, open) = held_vault(dir.path());
        vault.rename_note_updating_links("B", "C").unwrap();

        vault
            .request_save("A", Arc::new("newer [[C]]".into()), 1)
            .unwrap();
        open.send(()).unwrap();
        vault.wait_for_saves();

        let text = std::fs::read_to_string(dir.path().join("A.md")).unwrap();
        assert_eq!(text, "newer [[C]]");
    }

    #[test]
    fn reading_a_note_waits_for_its_pending_save() {
        let dir = temp_vault();
        std::fs::write(dir.path().join("A.md"), "old").unwrap();
        let (mut vault, open) = held_vault(dir.path());
        vault.request_save("A", Arc::new("new".into()), 1).unwrap();
        let release = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(50));
            open.send(()).unwrap();
        });

        assert_eq!(vault.read_note("A").unwrap(), "new");
        release.join().unwrap();
    }

    #[test]
    fn save_note_leaves_the_outcome_of_an_earlier_request_to_its_caller() {
        let dir = temp_vault();
        std::fs::write(dir.path().join("A.md"), "old").unwrap();
        std::fs::write(dir.path().join("Busy.md"), "old").unwrap();
        let (open, gate) = std::sync::mpsc::channel::<()>();
        let gate = std::sync::Mutex::new(gate);
        let mut vault = Vault::open(dir.path()).unwrap();
        vault.set_save_hooks(
            Box::new(move |path, text| {
                gate.lock().unwrap().recv().ok();
                match text {
                    "refused" => Err(std::io::Error::other("disk full")),
                    _ => Note::save_path(path, text),
                }
            }),
            || {},
        );
        // The writer is held on "Busy", so the save of "A" is still queued.
        vault
            .request_save("Busy", Arc::new("busy".into()), 6)
            .unwrap();
        vault
            .request_save("A", Arc::new("refused".into()), 7)
            .unwrap();
        let release = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(50));
            (0..3).for_each(|_| open.send(()).unwrap());
        });

        vault.save_note("A", "new").unwrap();

        release.join().unwrap();
        let left = vault.take_save_outcomes(Some("A"));
        assert_eq!(left.len(), 1);
        assert_eq!((left[0].tag, left[0].result.is_err()), (7, true));
    }

    #[test]
    fn deleting_a_note_waits_for_its_pending_save_so_it_is_not_written_back() {
        let dir = temp_vault();
        std::fs::write(dir.path().join("A.md"), "old").unwrap();
        let (mut vault, open) = held_vault(dir.path());
        vault.request_save("A", Arc::new("new".into()), 1).unwrap();
        let release = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(50));
            open.send(()).unwrap();
        });

        vault.delete_note("A").unwrap();

        assert!(!dir.path().join("A.md").exists());
        release.join().unwrap();
    }
}

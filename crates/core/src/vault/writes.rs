//! A vault's saves: requested on the main thread, written by the writer
//! thread (#238). The cached links follow the request, not the disk.

use std::path::Path;

use super::{Vault, not_found};
use crate::links::link_targets;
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

    /// Queues `text` as the note's content and refreshes its cached wikilinks
    /// from it at once. `tag` comes back with the [`Outcome`].
    pub fn request_save(&mut self, id: &str, text: String, tag: u64) -> std::io::Result<()> {
        self.queue_save(id, text, tag).map(drop)
    }

    /// [`Self::request_save`], returning the writer's request number.
    fn queue_save(&mut self, id: &str, text: String, tag: u64) -> std::io::Result<u64> {
        let path = self
            .notes
            .get(id)
            .ok_or_else(|| not_found(id))?
            .path
            .clone();
        self.backlink_index.take();
        self.wikilinks.insert(id.to_string(), link_targets(&text));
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

    /// Blocks until every queued save is written. The outcomes stay for
    /// [`Self::take_save_outcomes`].
    pub fn wait_for_saves(&self) {
        self.saves.wait_idle();
    }

    /// Blocks until the note's queued save, if any, is written.
    pub fn wait_for_save_of(&self, id: &str) {
        if let Some(note) = self.notes.get(id) {
            self.saves.wait_path(&note.path);
        }
    }

    /// The saves that finished since the last call, of one note or of all.
    pub fn take_save_outcomes(&self, id: Option<&str>) -> Vec<Outcome> {
        let path = id
            .and_then(|id| self.notes.get(id))
            .map(|n| n.path.as_path());
        match (&self.saves.writer, id.is_some() == path.is_some()) {
            (Some(writer), true) => writer.take_done(path),
            _ => Vec::new(),
        }
    }

    /// Writes `text` and waits for it: for callers with nothing else to do.
    /// Outcomes of other requests stay for [`Self::take_save_outcomes`].
    pub fn save_note(&mut self, id: &str, text: &str) -> std::io::Result<()> {
        // An earlier save still queued would be replaced and report nothing.
        self.wait_for_save_of(id);
        let request = self.queue_save(id, text.to_string(), 0)?;
        self.wait_for_save_of(id);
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
        vault.request_save("A", "new".into(), 1).unwrap();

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
    fn a_request_does_not_wait_for_the_disk_but_the_links_follow_at_once() {
        let dir = temp_vault();
        std::fs::write(dir.path().join("A.md"), "old").unwrap();
        std::fs::write(dir.path().join("B.md"), "b").unwrap();
        let (mut vault, open) = held_vault(dir.path());

        vault.request_save("A", "links to [[B]]".into(), 1).unwrap();

        assert_eq!(
            std::fs::read_to_string(dir.path().join("A.md")).unwrap(),
            "old"
        );
        assert_eq!(vault.backlinks().get("B"), Some(&vec!["A".to_string()]));
        open.send(()).unwrap();
        vault.wait_for_saves();
        assert_eq!(
            std::fs::read_to_string(dir.path().join("A.md")).unwrap(),
            "links to [[B]]"
        );
    }

    #[test]
    fn reading_a_note_waits_for_its_pending_save() {
        let dir = temp_vault();
        std::fs::write(dir.path().join("A.md"), "old").unwrap();
        let (mut vault, open) = held_vault(dir.path());
        vault.request_save("A", "new".into(), 1).unwrap();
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
        vault.request_save("Busy", "busy".into(), 6).unwrap();
        vault.request_save("A", "refused".into(), 7).unwrap();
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
        vault.request_save("A", "new".into(), 1).unwrap();
        let release = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(50));
            open.send(()).unwrap();
        });

        vault.delete_note("A").unwrap();

        assert!(!dir.path().join("A.md").exists());
        release.join().unwrap();
    }
}

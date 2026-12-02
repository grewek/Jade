//! A vault's saves: requested on the main thread, written by the writer
//! thread (#238). The cached links follow the request, not the disk.

use std::path::Path;

use super::{Vault, not_found};
use crate::links::link_targets;
use crate::note::Note;
use crate::writer::{Outcome, WriteFn, Writer};

#[derive(Default)]
pub(super) struct Saves {
    hooks: Option<(WriteFn, Box<dyn Fn() + Send>)>,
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
    /// Replaces how saves are written and what runs after each (on the writer
    /// thread). Only before the first save.
    pub fn set_save_hooks(&mut self, write: WriteFn, on_done: impl Fn() + Send + 'static) {
        assert!(self.saves.writer.is_none(), "the writer already runs");
        self.saves.hooks = Some((write, Box::new(on_done)));
    }

    /// Queues `text` as the note's content and refreshes its cached wikilinks
    /// from it at once. `tag` comes back with the [`Outcome`].
    pub fn request_save(&mut self, id: &str, text: String, tag: u64) -> std::io::Result<()> {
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
        writer.submit(path, text, tag);
        Ok(())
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
    pub fn save_note(&mut self, id: &str, text: &str) -> std::io::Result<()> {
        self.request_save(id, text.to_string(), 0)?;
        self.wait_for_save_of(id);
        let done = self.take_save_outcomes(Some(id));
        done.into_iter().try_for_each(|outcome| outcome.result)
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

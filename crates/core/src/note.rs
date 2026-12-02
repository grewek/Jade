use std::path::{Path, PathBuf};

/// `path` relative to `vault_root`, `/`-separated, extension untouched.
pub fn relative_path_id(vault_root: &Path, path: &Path) -> String {
    let relative = path.strip_prefix(vault_root).unwrap_or(path);
    relative.to_string_lossy().replace('\\', "/")
}

/// The id a note at `path` would have, relative to `vault_root` (no extension, `/`-separated).
pub fn relative_id(vault_root: &Path, path: &Path) -> String {
    relative_path_id(vault_root, &path.with_extension(""))
}

/// A note's identity and location. Deliberately holds no text: note text
/// lives on disk (read on demand) and, while a note is open, in the editor,
/// so there is only ever one in-memory copy.
#[derive(Debug, Clone)]
pub struct Note {
    pub id: String,
    pub path: PathBuf,
    pub title: String,
}

impl Note {
    /// The note at `path`, without touching the filesystem.
    pub fn new(vault_root: &Path, path: PathBuf) -> Self {
        let id = relative_id(vault_root, &path);
        let title = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| id.clone());
        Self { id, path, title }
    }

    /// Reads the note's current text from disk.
    pub fn read_content(&self) -> std::io::Result<String> {
        std::fs::read_to_string(&self.path)
    }

    /// Like [`Self::read_content`], into a caller-owned buffer (cleared
    /// first) so scanning many notes reuses one allocation.
    pub fn read_content_into(&self, buf: &mut String) -> std::io::Result<()> {
        use std::io::Read;
        buf.clear();
        std::fs::File::open(&self.path)?.read_to_string(buf)?;
        Ok(())
    }

    /// Replaces the note's content with `text`, whole or not at all: the text
    /// goes to a temporary file next to the note, which is then renamed over
    /// it. A symlinked note keeps its link (the target is replaced) and the
    /// file keeps its permissions.
    pub fn save(&self, text: &str) -> std::io::Result<()> {
        save_atomically(&self.path, text, || Ok(()))
    }

    /// [`Self::save`] for a path alone, for the writer thread, which holds no `Note`.
    pub fn save_path(path: &Path, text: &str) -> std::io::Result<()> {
        save_atomically(path, text, || Ok(()))
    }
}

/// A note with several hard links is saved whole too, but the rename breaks
/// the link: the other names keep the old text (maintainer decision, #200).
///
/// `before_rename` runs after the temporary file is complete and before it
/// replaces the note; tests use it to simulate an interruption there.
pub(crate) fn save_atomically(
    path: &Path,
    text: &str,
    before_rename: impl FnOnce() -> std::io::Result<()>,
) -> std::io::Result<()> {
    use std::io::Write;
    // Renaming over a symlink would replace the link itself. A dangling link
    // is not resolved and gets replaced by a regular file.
    let target = match std::fs::canonicalize(path) {
        Ok(resolved) => resolved,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => path.to_path_buf(),
        Err(e) => return Err(e),
    };
    let name = target.file_name().ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "note path has no file name",
        )
    })?;
    let mut tmp_name = std::ffi::OsString::from(".");
    tmp_name.push(name);
    tmp_name.push(".jade-tmp");
    let tmp = target.with_file_name(tmp_name);

    let result = (|| {
        let mut file = std::fs::File::create(&tmp)?;
        // Before the first byte: a private note's text is never readable by others.
        if let Ok(meta) = std::fs::metadata(&target) {
            file.set_permissions(meta.permissions())?;
        }
        file.write_all(text.as_bytes())?;
        // Without the flush, a power loss after the rename can leave an empty note.
        file.sync_all()?;
        drop(file);
        before_rename()?;
        std::fs::rename(&tmp, &target)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_replaces_content_and_keeps_permissions() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.md");
        std::fs::write(&path, "old").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o640)).unwrap();
        }
        let note = Note::new(dir.path(), path.clone());
        note.save("new").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "new");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o640);
        }
        assert_eq!(
            std::fs::read_dir(dir.path()).unwrap().count(),
            1,
            "no temp file left"
        );
    }

    #[test]
    fn save_creates_missing_note() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("new.md");
        Note::new(dir.path(), path.clone()).save("text").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "text");
    }

    #[test]
    fn interrupted_save_leaves_old_text() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.md");
        std::fs::write(&path, "old").unwrap();
        let err = save_atomically(&path, "new", || {
            Err(std::io::Error::other("simulated crash before rename"))
        });
        assert!(err.is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "old");
        assert_eq!(
            std::fs::read_dir(dir.path()).unwrap().count(),
            1,
            "temp file cleaned up"
        );
    }

    #[cfg(unix)]
    #[test]
    fn save_through_symlink_keeps_link() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real.md");
        let link = dir.path().join("link.md");
        std::fs::write(&real, "old").unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        Note::new(dir.path(), link.clone()).save("new").unwrap();
        assert!(
            std::fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(std::fs::read_to_string(&real).unwrap(), "new");
    }
}

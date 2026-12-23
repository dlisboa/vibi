//! Crash recovery: keep the unsaved text when vibi panics.
//!
//! ```text
//! after each event   snapshot(editor)  → SNAPSHOT (unsaved buffers)
//! on a panic         rescue()          → one recovery file per buffer
//! at the next open   find(dir, path)   → Document::recovery, `:recover`
//! ```
//!
//! The panic hook cannot use the `Editor`: the thread that panics can have
//! it borrowed, and its state can be half changed. Thus the hook reads
//! `SNAPSHOT`, a copy from the end of the last event. A copy is cheap: a
//! clone of a rope shares its nodes. The text that the failed event
//! changed is not in it.
//!
//! The files are in `~/Library/Application Support/vibi/recovery`. A name
//! is `{hash of the path}-{milliseconds}-{file name}`. Two crashes give
//! two files, so a crash never replaces older text. vibi never writes to
//! the file of the user here. See ADR 0019.

use std::ffi::OsStr;
use std::fmt::Write as _;
use std::fs;
use std::io::{self, Write as _};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use ropey::Rope;

use super::Editor;
use super::document::{DocId, Document};
use crate::core::changeset::{ChangeSet, Edit};
use crate::core::line_ending::{self, LineEnding};
use crate::core::position::clamp_normal;

/// The message for a buffer that has recovered text.
const OFFER: &str = "Unsaved text from a crash: :recover loads it, :recover! deletes it";

/// The error of `:recover` in a buffer without a recovery file.
const NOTHING: &str = "No recovered text for this buffer";

/// The most bytes of the user's file name in the name of a recovery file.
/// A file name has a limit of 255.
const MAX_NAME: usize = 150;

/// The unsaved buffers at the end of the last event, for the panic hook.
static SNAPSHOT: Mutex<Snapshot> = Mutex::new(Snapshot {
    dir: None,
    buffers: Vec::new(),
});

#[derive(Debug)]
struct Snapshot {
    dir: Option<PathBuf>,
    buffers: Vec<Buffer>,
}

/// The recovery file of a document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recovery {
    /// The file with the text.
    pub file: PathBuf,
    /// True after `:recover`. Then a save of the document deletes `file`.
    pub loaded: bool,
}

/// The text of one unsaved buffer.
#[derive(Debug, Clone)]
pub struct Buffer {
    id: DocId,
    path: Option<PathBuf>,
    text: Rope,
    line_ending: LineEnding,
    /// The recovery file that the user loaded into the buffer. The new
    /// file has its text and the later changes, so it replaces this one.
    replaces: Option<PathBuf>,
}

/// The directory of the recovery files, or `None` without `HOME`.
pub fn default_dir() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(PathBuf::from(home).join("Library/Application Support/vibi/recovery"))
}

/// The buffers of `editor` with text that is not in their files.
pub fn unsaved(editor: &Editor) -> Vec<Buffer> {
    let docs = editor.docs.values().filter(|d| d.has_unsaved_text());
    docs.map(|doc| Buffer {
        id: doc.id,
        path: doc.path.clone(),
        text: doc.text.clone(),
        line_ending: doc.line_ending,
        replaces: doc
            .recovery
            .as_ref()
            .filter(|r| r.loaded)
            .map(|r| r.file.clone()),
    })
    .collect()
}

/// Copy the unsaved buffers of `editor` for `rescue`.
pub fn snapshot(editor: &Editor) {
    let new = Snapshot {
        dir: editor.recovery_dir.clone(),
        buffers: unsaved(editor),
    };
    // Hold the lock only for the swap. A panic with the lock held would
    // block the panic hook.
    let old = std::mem::replace(&mut *lock(), new);
    drop(old);
}

/// Forget the snapshot. After a normal quit, the user does not want the
/// unsaved text.
pub fn clear() {
    lock().buffers.clear();
}

/// Save the snapshot. Return the report for the user, empty if there was
/// nothing to save. Only the panic hook calls this.
///
/// It keeps the lock during the save. If a second thread panics, that
/// thread waits here, and its abort does not stop the save.
pub fn rescue() -> String {
    let mut snapshot = lock();
    let buffers = std::mem::take(&mut snapshot.buffers);
    match &snapshot.dir {
        Some(dir) if !buffers.is_empty() => report(&buffers, &save(dir, &buffers)),
        _ => String::new(),
    }
}

fn lock() -> MutexGuard<'static, Snapshot> {
    SNAPSHOT.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Write each buffer to a new recovery file in `dir`. Return the result
/// for each buffer, in order.
pub fn save(dir: &Path, buffers: &[Buffer]) -> Vec<io::Result<PathBuf>> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    buffers
        .iter()
        .map(|buffer| {
            let file = dir.join(file_name(buffer, now));
            write_new(dir, &file, buffer)?;
            if let Some(old) = &buffer.replaces {
                let _ = fs::remove_file(old);
            }
            Ok(file)
        })
        .collect()
}

/// The newest recovery file in `dir` for the file at `path`.
pub fn find(dir: &Path, path: &Path) -> Option<PathBuf> {
    let prefix = path_key(path);
    let names = fs::read_dir(dir).ok()?.flatten().map(|e| e.file_name());
    names
        .filter(|name| name.as_bytes().starts_with(prefix.as_bytes()))
        // The key is the same, so the time selects the name.
        .max()
        .map(|name| dir.join(name))
}

fn file_name(buffer: &Buffer, now: u128) -> String {
    let Some(path) = &buffer.path else {
        return format!("unnamed-{now:013}-{}.txt", buffer.id.0);
    };
    let name = path.file_name().map(OsStr::to_string_lossy);
    let name = name.as_deref().unwrap_or_default();
    let mut start = name.len().saturating_sub(MAX_NAME);
    while !name.is_char_boundary(start) {
        start += 1;
    }
    format!("{}{now:013}-{}", path_key(path), &name[start..])
}

/// The first part of the names of the recovery files for `path`: a hash
/// (FNV-1a) of its real path, and `-`. The hashes of the standard library
/// can change between Rust versions, and a new vibi must find old files.
fn path_key(path: &Path) -> String {
    let real = real_path(path);
    let hash = real
        .as_os_str()
        .as_bytes()
        .iter()
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
        });
    format!("{hash:016x}-")
}

/// `path` as an absolute path without symlinks. The file does not have to
/// exist.
fn real_path(path: &Path) -> PathBuf {
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    if let Ok(real) = fs::canonicalize(&absolute) {
        return real;
    }
    match (
        absolute.parent().map(fs::canonicalize),
        absolute.file_name(),
    ) {
        (Some(Ok(parent)), Some(name)) => parent.join(name),
        _ => absolute,
    }
}

/// Write `buffer` to the new file `file`. Only the user can read the file
/// and `dir`: the text can come from a private file.
fn write_new(dir: &Path, file: &Path, buffer: &Buffer) -> io::Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    let mut out = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(file)?;
    let text = line_ending::apply(buffer.line_ending, &String::from(&buffer.text));
    let result = out.write_all(text.as_bytes()).and_then(|()| out.sync_all());
    if result.is_err() {
        // Half a text must not look like the recovered text.
        let _ = fs::remove_file(file);
    }
    result
}

/// What the user reads in the shell after a crash.
fn report(buffers: &[Buffer], results: &[io::Result<PathBuf>]) -> String {
    let mut out = String::from("\nvibi crashed. The unsaved text:\n");
    for (buffer, result) in buffers.iter().zip(results) {
        // The full path: the user reads this in the shell, and `:cd` can
        // give vibi another working directory.
        let name = buffer.path.as_ref().map_or_else(
            || "[No Name]".to_string(),
            |p| {
                std::path::absolute(p)
                    .unwrap_or_else(|_| p.clone())
                    .display()
                    .to_string()
            },
        );
        let _ = match (result, &buffer.path) {
            (Ok(_), Some(_)) => {
                writeln!(out, "  {name}: saved. Open the file and type :recover")
            }
            (Ok(file), None) => writeln!(out, "  {name}: saved in {}", file.display()),
            (Err(e), _) => writeln!(out, "  {name}: NOT saved: {e}"),
        };
    }
    out
}

/// Find the recovery file of `doc` in `dir` and store it in the document.
/// Return the offer of `:recover` if there is one, else `message`.
pub(super) fn offer(doc: &mut Document, dir: Option<&Path>, message: String) -> String {
    let file = dir
        .zip(doc.path.as_deref())
        .and_then(|(dir, path)| find(dir, path));
    doc.recovery = file.map(|file| Recovery {
        file,
        loaded: false,
    });
    if doc.recovery.is_some() {
        OFFER.to_string()
    } else {
        message
    }
}

impl Editor {
    /// Replace the text of the current buffer with its recovered text, as
    /// one undo step. The recovery file stays until a save of the buffer.
    ///
    /// # Errors
    ///
    /// Returns a message if there is no recovered text, or if vibi cannot
    /// read it.
    pub fn recover(&mut self) -> Result<String, String> {
        let (view, doc) = self.current_mut();
        let recovery = doc.recovery.as_mut().ok_or(NOTHING)?;
        let text = fs::read_to_string(&recovery.file)
            .map_err(|e| format!("\"{}\" {e}", recovery.file.display()))?;
        recovery.loaded = true;
        let text = match doc.line_ending {
            LineEnding::Cr => line_ending::normalize_cr_to_lf(text),
            LineEnding::Lf | LineEnding::Crlf => line_ending::normalize_to_lf(text),
        };
        let pos = view.cursors.primary().pos;
        let len = doc.text.len_chars();
        let edit = Edit {
            start: 0,
            end: len,
            text: Some(text),
        };
        doc.apply(ChangeSet::from_edits(len, [edit]), &mut view.cursors);
        view.cursors.collapse_to_primary();
        for cursor in view.cursors.iter_mut() {
            cursor.pos = clamp_normal(&doc.text, pos.min(doc.text.len_chars()));
        }
        Ok("Recovered text loaded: :w keeps it, u goes back".to_string())
    }

    /// Delete the recovery file of the current buffer. If an older file
    /// exists, offer that one.
    ///
    /// # Errors
    ///
    /// Returns a message if there is no recovered text, or if vibi cannot
    /// delete the file.
    pub fn discard_recovery(&mut self) -> Result<String, String> {
        let dir = self.recovery_dir.clone();
        let doc = self.current_mut().1;
        let recovery = doc.recovery.as_ref().ok_or(NOTHING)?;
        fs::remove_file(&recovery.file)
            .map_err(|e| format!("\"{}\" {e}", recovery.file.display()))?;
        let message = "Recovered text deleted".to_string();
        Ok(offer(doc, dir.as_deref(), message))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn buffer(path: Option<&str>) -> Buffer {
        Buffer {
            id: DocId(3),
            path: path.map(PathBuf::from),
            text: Rope::from_str("x"),
            line_ending: LineEnding::Lf,
            replaces: None,
        }
    }

    #[test]
    fn the_report_tells_how_to_get_each_text_back() {
        let buffers = [
            buffer(Some("/w/a.rs")),
            buffer(None),
            buffer(Some("rel.rs")),
        ];
        let results = [
            Ok(PathBuf::from("/r/1-a.rs")),
            Ok(PathBuf::from("/r/unnamed-1-3.txt")),
            Err(io::Error::other("disk full")),
        ];
        let text = report(&buffers, &results);
        let cwd = std::env::current_dir().expect("a working directory");
        assert!(text.contains("/w/a.rs: saved. Open the file and type :recover"));
        assert!(text.contains("[No Name]: saved in /r/unnamed-1-3.txt"));
        let failed = format!("{}/rel.rs: NOT saved: disk full", cwd.display());
        assert!(text.contains(&failed), "{text}");
    }

    #[test]
    fn the_key_of_a_path_never_changes() {
        // Old recovery files need the same key in each version of vibi.
        assert_eq!(path_key(Path::new("/no/such/a.rs")), "ab19e26b293ba1fe-");
    }
}

//! The argument list: the files of the command line (`vibi a b c`) or of
//! the last `:args {file ...}`.
//!
//! `Editor::open_args` loads each file as a buffer, in the given order, so
//! the buffer numbers follow the list. The first file that opens shows in
//! the focused window. With a split direction (`-O`, `-o`), each file
//! that opens gets its own window, in list order: left to right or top
//! to bottom. `Layout::split` puts the new window after the focused one
//! and the focus moves to it, so each split goes after the last one.
//! `Layout::equalize` then gives the windows equal sizes, and the focus
//! goes back to the first window.

use std::path::{Path, PathBuf};

use super::Editor;
use super::layout::Dir;
use super::view::ViewId;

impl Editor {
    /// Make `paths` the argument list and open each file as a buffer. A
    /// file that does not exist opens as a new buffer. The first file
    /// that opens shows in the focused window. With `split`, each other
    /// file shows in a new window in that direction, and all windows get
    /// equal sizes.
    ///
    /// # Errors
    ///
    /// Returns the first error of `Document::open`. The other files open
    /// all the same.
    pub fn open_args(&mut self, paths: &[PathBuf], split: Option<Dir>) -> Result<String, String> {
        self.arglist = paths.to_vec();
        let mut first: Option<(ViewId, String)> = None;
        let mut error = None;
        for path in paths {
            let opened = if first.is_none() {
                self.open_path(path).map(|m| first = Some((self.focus, m)))
            } else {
                self.load_doc(path).map(|doc| {
                    if let Some(dir) = split {
                        self.split(dir, Some(doc));
                    }
                })
            };
            if let Err(e) = opened {
                error.get_or_insert(e);
            }
        }
        if split.is_some() {
            self.layout.equalize();
        }
        let message = first.map(|(view, message)| {
            self.set_focus(view);
            message
        });
        match (error, message) {
            (Some(e), _) => Err(e),
            (None, message) => Ok(message.unwrap_or_default()),
        }
    }

    /// Make each relative path that the editor holds absolute from `dir`,
    /// the working directory that it was relative to. `:cd` calls this:
    /// without it, `:w` writes a new file in the new directory.
    pub fn anchor_paths(&mut self, dir: &Path) {
        let docs = self.docs.values_mut().filter_map(|doc| doc.path.as_mut());
        let items = self.quickfix.items.iter_mut().map(|item| &mut item.path);
        for path in docs.chain(items).chain(&mut self.arglist) {
            if path.is_relative() {
                *path = dir.join(path.as_path());
            }
        }
    }

    /// The argument list for `:args`: the names, with the current buffer's
    /// file in brackets. `None` if the list is empty.
    pub fn arglist_line(&self) -> Option<String> {
        if self.arglist.is_empty() {
            return None;
        }
        let current = self.current().1.path.as_deref();
        let names: Vec<String> = self
            .arglist
            .iter()
            .map(|path| {
                let name = path.display();
                if current.is_some_and(|c| same_file(c, path)) {
                    format!("[{name}]")
                } else {
                    name.to_string()
                }
            })
            .collect();
        Some(names.join(" "))
    }
}

/// True if `a` and `b` name the same file, also when one is relative.
pub(super) fn same_file(a: &Path, b: &Path) -> bool {
    a == b || std::path::absolute(a).ok() == std::path::absolute(b).ok()
}

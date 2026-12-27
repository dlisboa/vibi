//! Save one document of the editor.
//!
//! `:w` can wait for the language server to format the text. The app then
//! holds the `SaveRequest` until the reply, and ends it as `:w` does
//! (`commands::ex::files::finish_save`).

use std::path::{Path, PathBuf};

use super::Editor;
use super::document::DocId;

/// What `:w`, `:wq` or `:x` must do after the text is formatted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveRequest {
    /// The document.
    pub doc: DocId,
    /// The target path, or `None` for the document's own path.
    pub path: Option<PathBuf>,
    /// Skip the check for a change on disk (`!`).
    pub force: bool,
    /// Close the window after the save (`:wq` and `:x`).
    pub quit: bool,
}

impl Editor {
    /// Save document `id` to `path`, or to its own path. If the focused
    /// view shows it, the cursors follow the trim of trailing whitespace.
    ///
    /// # Errors
    ///
    /// Returns `E86` if there is no such document, or the message of
    /// `Document::save_with_options`.
    pub fn save_doc(
        &mut self,
        id: DocId,
        path: Option<&Path>,
        force: bool,
    ) -> Result<String, String> {
        let use_editorconfig = self.config.options.editorconfig;
        let view = self.views.get_mut(&self.focus).filter(|v| v.doc == id);
        let doc = self
            .docs
            .get_mut(&id)
            .ok_or_else(|| format!("E86: Buffer {} does not exist", id.0))?;
        doc.save_with_options(path, force, use_editorconfig, view.map(|v| &mut v.cursors))
    }
}

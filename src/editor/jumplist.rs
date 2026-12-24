//! The jump list: the places before jumps, for `<C-o>` and `<C-i>`.
//!
//! All jumps record their old place through one function,
//! `Editor::record_jump`. There are two ways to call it:
//!
//! | Call | Use |
//! |---|---|
//! | `push_jump` | before a motion in the buffer: `G`, `/`, `:42` |
//! | `with_jump(f)` | around a change of buffer or help page: `:e`, `:b`, a picker, `<C-]>` |
//!
//! `with_jump` records the old place only if `f` moved to another line or
//! buffer. Thus `:e` on the current file is not a jump.
//!
//! The list works as in vim (without `jumpoptions=stack`), with one
//! change:
//!
//! - A new entry goes at the end. The entries after `jump_index` stay, so
//!   a jump after `<C-o>` does not remove the newer places.
//! - If the last entry is on the same line of the same buffer, the new
//!   entry replaces it. vim removes each older entry for that line. vibi
//!   removes only the last one, so that `G` `gg` `<C-o>` `<C-o>` goes
//!   back to the start of the file, and not only to its end.
//! - The list keeps `JUMPLIST_MAX` entries; the oldest go first.
//! - `Editor::sync_views` maps the positions through each edit, as it
//!   maps the cursors of other views. It runs after each event, but one
//!   event can edit and then jump (`@q`). Thus an entry keeps the length
//!   of the change log when it was made (`Jump::logged`), and the map
//!   skips those changes: the position already includes them.
//!
//! A help page is a new document each time that it shows
//! (`Editor::new_help_doc`). Thus an entry for a help page also names its
//! help file. `jump_doc` finds the document of an entry: the same
//! document, or else a help document of the same file.

use super::Editor;
use super::document::DocId;
use crate::core::change::Change;

/// The most entries in the jump list, as in vim.
pub const JUMPLIST_MAX: usize = 100;

/// A place in the jumplist: a char position in a document. A jump can
/// go to another file, so the entry must name its document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Jump {
    /// The document of the place.
    pub doc: DocId,
    /// The char index in that document.
    pub pos: usize,
    /// For a help page: the path of its help file (`help/` relative).
    /// The help page can show again in a new document from it.
    pub help: Option<String>,
    /// The length of `Document::change_log` when the entry was made. `pos`
    /// already includes those changes. `map_jumps` skips them once.
    logged: usize,
}

impl Editor {
    /// The place of the primary cursor, as a jump list entry.
    pub fn here(&self) -> Jump {
        let (view, doc) = self.current();
        Jump {
            doc: doc.id,
            pos: view.cursors.primary().pos,
            help: doc.help_path.clone(),
            logged: doc.change_log.len(),
        }
    }

    /// Add the primary cursor position to the jumplist, and set the mark
    /// `'` to it. Run this before a jump in the buffer.
    pub fn push_jump(&mut self) {
        self.record_jump(self.here());
    }

    /// Run `f`, a jump that can change the buffer. If the cursor is then on
    /// another line or in another buffer, record the old place.
    pub fn with_jump<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        let from = self.here();
        let result = f(self);
        if !self.same_line(&from, &self.here()) {
            self.record_jump(from);
        }
        result
    }

    /// Add `jump` at the end of the jump list and set the mark `'` of its
    /// document. If the last entry is on the same line, `jump` replaces it.
    pub fn record_jump(&mut self, jump: Jump) {
        if let Some(doc) = self.docs.get_mut(&jump.doc) {
            doc.marks.set('\'', jump.pos);
        }
        if self
            .jumps
            .last()
            .is_some_and(|last| self.same_line(last, &jump))
        {
            self.jumps.pop();
        }
        self.jumps.push(jump);
        let excess = self.jumps.len().saturating_sub(JUMPLIST_MAX);
        self.jumps.drain(..excess);
        self.jump_index = self.jumps.len();
    }

    /// The open document of `jump`: its own document, or else a help
    /// document of the same help file. `None` if neither is open.
    pub fn jump_doc(&self, jump: &Jump) -> Option<DocId> {
        if self.docs.contains_key(&jump.doc) {
            return Some(jump.doc);
        }
        let help = jump.help.as_deref()?;
        self.docs
            .values()
            .find(|d| d.help_path.as_deref() == Some(help))
            .map(|d| d.id)
    }

    /// True if `a` and `b` are on the same line of the same document. Two
    /// documents of the same help file count as the same document.
    fn same_line(&self, a: &Jump, b: &Jump) -> bool {
        let same_doc = a.doc == b.doc || (a.help.is_some() && a.help == b.help);
        if !same_doc {
            return false;
        }
        let doc = self.jump_doc(a).or_else(|| self.jump_doc(b));
        let Some(text) = doc.and_then(|id| self.docs.get(&id)).map(|d| &d.text) else {
            return a.pos == b.pos;
        };
        let line = |pos: usize| text.char_to_line(pos.min(text.len_chars()));
        line(a.pos) == line(b.pos)
    }
}

/// Map the entries of document `id` through the changes in `log`, the
/// change log that `Editor::sync_views` took. Skip the changes that an
/// entry already includes.
pub(super) fn map_jumps(jumps: &mut [Jump], id: DocId, log: &[Change]) {
    for jump in jumps.iter_mut().filter(|j| j.doc == id) {
        for change in log.iter().skip(jump.logged) {
            jump.pos = change.map_mark(jump.pos);
        }
        jump.logged = 0;
    }
}

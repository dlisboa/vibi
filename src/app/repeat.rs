//! Dot repeat (`.`) and macros (`q`, `@`).
//!
//! **Dot repeat.** After each command, `run_resolved` checks whether the
//! command edited the text (`Document::edits_run` moved) or started
//! insert mode. If so, it keeps the `Resolved` command. The history
//! revision cannot tell this: `rx` on an `x` makes no revision, but `.`
//! must repeat it. `u` and `<C-r>` are not edits. If insert mode
//! started, it also keeps every key of the insert session up to `<Esc>`.
//! `.` runs the kept command again, with the new count if one is typed,
//! then types the kept insert keys. Storing the resolved command, not the
//! raw keys, is what makes a new count replace the old one: `d3w` then
//! `2.` is `d2w`.
//!
//! **Macros.** `q{a-z}` records each raw key, in key notation, until `q`
//! in normal mode. The text goes to the register. `@{r}` parses the
//! register and sends each key through `handle_key`, as if typed. If a
//! motion or an operator fails (`Editor::failed`), the rest of the macro
//! and its count stop, as in vi. `@@` plays the last macro again, and `@:`
//! runs the last ex command again.

use super::App;
use crate::commands::{self, normal};
use crate::editor::document::DocId;
use crate::editor::mode::Mode;
use crate::editor::register::Yank;
use crate::input::key::KeyEvent;
use crate::input::notation::parse_keys;
use crate::input::pending::{Resolution, Resolved};
use crate::term::backend::Backend;

/// The deepest that macros may call macros, so that `qa@aq@a` stops.
const MAX_MACRO_DEPTH: usize = 50;

/// A change that `.` can repeat.
#[derive(Debug, Clone)]
pub(super) struct Repeat {
    resolved: Resolved,
    insert_keys: Vec<KeyEvent>,
}

impl<B: Backend> App<B> {
    /// Add `key` to the macro being recorded. Return true if the key is
    /// the `q` that ends the recording: then it must not run.
    pub(super) fn record_key(&mut self, key: KeyEvent) -> bool {
        if self.macro_depth > 0 {
            return false;
        }
        let stops = key == KeyEvent::char('q')
            && self.editor.mode == Mode::Normal
            && self.pending.is_idle();
        let Some((_, keys)) = self.editor.recording.as_mut() else {
            return false;
        };
        if !stops {
            keys.push_str(&key.to_string());
            return false;
        }
        if let Some((register, keys)) = self.editor.recording.take() {
            let macro_keys = Yank::new(keys, false);
            self.editor.registers.set_named(register, macro_keys);
        }
        true
    }

    /// Run a resolved normal-mode command, and keep it for `.` if it
    /// edits the text. `.`, `q` and `@` run here.
    pub(super) fn run_resolved(&mut self, resolved: Resolved) {
        if let Resolution::Command(command) = resolved.what {
            if *command == normal::dot_repeat {
                return self.repeat_change(resolved.count);
            }
            if *command == normal::record_macro {
                self.editor.recording = resolved
                    .char_arg
                    .filter(char::is_ascii_lowercase)
                    .map(|r| (r, String::new()));
                return;
            }
            if *command == normal::play_macro {
                return self.play_macro(resolved.char_arg, resolved.count.unwrap_or(1));
            }
        }
        let from_visual = matches!(self.editor.mode, Mode::Visual(_));
        let before = self.edits_run();
        commands::execute(&mut self.editor, resolved);
        if self.replaying || from_visual {
            return;
        }
        let repeat = Repeat {
            resolved,
            insert_keys: Vec::new(),
        };
        if matches!(self.editor.mode, Mode::Insert | Mode::Replace) {
            self.change_in_progress = Some(repeat);
        } else if self.edited_since(before) {
            self.last_change = Some(repeat);
        }
    }

    /// Keep a key of the insert session for `.`.
    pub(super) fn record_insert_key(&mut self, key: KeyEvent) {
        if !self.replaying
            && let Some(change) = self.change_in_progress.as_mut()
        {
            change.insert_keys.push(key);
        }
    }

    /// The insert session ended: its change is the one `.` repeats.
    pub(super) fn finish_change(&mut self) {
        if let Some(change) = self.change_in_progress.take() {
            self.last_change = Some(change);
        }
    }

    /// The current buffer and its count of edits.
    fn edits_run(&self) -> (DocId, usize) {
        let doc = self.editor.current().1;
        (doc.id, doc.edits_run)
    }

    /// True if the current buffer is the one of `before` and was edited.
    /// A command that only goes to another buffer (`<C-^>`) edits nothing.
    fn edited_since(&self, (doc, edits): (DocId, usize)) -> bool {
        let now = self.edits_run();
        now.0 == doc && now.1 != edits
    }

    /// `.`: run the last change again, with `count` if given.
    fn repeat_change(&mut self, count: Option<usize>) {
        let Some(change) = self.last_change.clone() else {
            return;
        };
        // Refuse before the replay: else the keys of the insert session
        // run as normal-mode keys.
        if !self.editor.check_modifiable() {
            return;
        }
        let mut resolved = change.resolved;
        if count.is_some() {
            resolved.count = count;
        }
        self.replaying = true;
        commands::execute(&mut self.editor, resolved);
        for key in change.insert_keys {
            self.handle_key(key);
        }
        self.replaying = false;
    }

    /// `@{r}`: play register `r` `count` times. Stop when a key fails.
    fn play_macro(&mut self, register: Option<char>, count: usize) {
        let register = match register {
            Some('@') => self.last_macro,
            other => other,
        };
        let Some(register) = register else { return };
        if register == ':' {
            let line = self.editor.registers.last_cmdline.clone();
            for _ in 0..count {
                self.run_ex(&line);
            }
            return;
        }
        self.last_macro = Some(register);
        let Some(keys) = self
            .editor
            .registers
            .get(Some(register))
            .and_then(|y| parse_keys(&y.text).ok())
        else {
            return;
        };
        if self.macro_depth >= MAX_MACRO_DEPTH {
            return;
        }
        self.macro_depth += 1;
        'count: for _ in 0..count {
            for &key in &keys {
                self.editor.failed = false;
                self.handle_key(key);
                if self.editor.failed {
                    break 'count;
                }
            }
        }
        self.macro_depth -= 1;
    }
}

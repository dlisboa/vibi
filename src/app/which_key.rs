//! The which-key timer.
//!
//! After a key leaves `Pending` waiting (a group like `g`, an operator,
//! `"`, a mark key), the app notes the time. If no key arrives within
//! `Options::which_key_delay_ms`, `tick` opens the which-key popup with
//! the keys that can follow. `App::run` waits for the next event or for
//! `next_deadline`, whichever comes first.

use std::time::{Duration, Instant};

use super::App;
use crate::input::keymap::Node;
use crate::input::pending::Waiting;
use crate::term::backend::Backend;
use crate::ui::which_key::WhichKey;

/// The longest text shown for a register.
const PREVIEW: usize = 40;

impl<B: Backend> App<B> {
    /// When the which-key popup must open, if the keys stay pending.
    fn which_key_deadline(&self) -> Option<Instant> {
        let since = self.pending_since?;
        (!self.layers.has("which-key")).then(|| since + self.which_key_delay())
    }

    /// When the spinner of the language servers moves on, if they are busy.
    fn spinner_deadline(&self) -> Option<Instant> {
        let busy = self.editor.lsp_activity.is_busy();
        busy.then(|| self.spinner_since + Duration::from_millis(crate::ui::statusline::SPINNER_MS))
    }

    /// When a pending LSP format-on-save times out.
    fn format_save_deadline(&self) -> Option<Instant> {
        self.lsp.as_ref()?.pending_save.as_ref().map(|s| s.deadline)
    }

    /// The next time that `tick` has work: the which-key popup, the
    /// spinner, a format-on-save timeout, debounced inlay hints, or a layer
    /// (the debounce of live grep).
    pub fn next_deadline(&self) -> Option<Instant> {
        [
            self.which_key_deadline(),
            self.spinner_deadline(),
            self.format_save_deadline(),
            self.inlay_hint_deadline(),
            self.layers.deadline(),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    fn which_key_delay(&self) -> Duration {
        Duration::from_millis(self.editor.config.options.which_key_delay_ms)
    }

    /// Open the which-key popup if its time has come, and poll the layers
    /// (a debounced search may be due). The event loop calls
    /// this when it wakes up without an event; tests call it through
    /// `Harness::tick`.
    pub fn tick(&mut self) {
        let now = self.clock.now();
        if self.spinner_deadline().is_some_and(|d| now >= d) {
            self.editor.lsp_activity.frame = self.editor.lsp_activity.frame.wrapping_add(1);
            self.spinner_since = now;
        } else if !self.editor.lsp_activity.is_busy() {
            self.editor.lsp_activity.frame = 0;
            self.spinner_since = now;
        }
        let due = self.which_key_deadline().is_some_and(|d| now >= d);
        if due && let Some(popup) = self.which_key_content() {
            self.layers.push(Box::new(popup));
        }
        self.check_format_save_timeout(now);
        self.poll_inlay_hints();
        self.layers.poll(now);
    }

    /// The popup for what the pending keys wait for.
    fn which_key_content(&self) -> Option<WhichKey> {
        let visual = matches!(self.editor.mode, crate::editor::mode::Mode::Visual(_));
        match self.pending.waiting(&self.editor.config.keys, visual)? {
            Waiting::Group(label, node) => Some(group_entries(label, node)),
            Waiting::Objects(node) => Some(object_entries(node)),
            Waiting::Register => Some(self.register_entries()),
            Waiting::Mark => Some(self.mark_entries()),
            Waiting::Char => None,
        }
    }

    fn register_entries(&self) -> WhichKey {
        let names = [
            '"', '0', '1', '2', '3', '4', '5', '6', '7', '8', '9', '-', '.', ':', '/',
        ]
        .into_iter()
        .chain('a'..='z');
        let entries = names
            .filter_map(|name| {
                let yank = self.editor.registers.get(Some(name))?;
                Some((format!("\"{name}"), preview(&yank.text)))
            })
            .collect();
        WhichKey {
            title: "registers".to_string(),
            entries,
        }
    }

    fn mark_entries(&self) -> WhichKey {
        let doc = self.editor.current().1;
        let entries = doc
            .marks
            .iter()
            .map(|(name, pos)| {
                let line = doc.text.char_to_line(pos.min(doc.text.len_chars()));
                (
                    format!("'{name}"),
                    format!(
                        "{}: {}",
                        line + 1,
                        preview(&doc.text.line(line).to_string())
                    ),
                )
            })
            .collect();
        WhichKey {
            title: "marks".to_string(),
            entries,
        }
    }
}

/// The entries of a keymap group: each key and its doc, or `+label`.
fn group_entries(label: &'static str, node: &Node) -> WhichKey {
    let Node::Group { children, .. } = node else {
        return WhichKey {
            title: label.to_string(),
            entries: Vec::new(),
        };
    };
    let mut entries: Vec<(String, String)> = children
        .iter()
        .map(|(key, child)| {
            let doc = match child {
                Node::Leaf(action) => action.doc().to_string(),
                Node::Group { label, .. } => {
                    format!("+{}", if label.is_empty() { "more" } else { label })
                }
            };
            (key.to_string(), doc)
        })
        .collect();
    entries.sort_by(|a, b| {
        a.0.to_lowercase()
            .cmp(&b.0.to_lowercase())
            .then_with(|| a.0.cmp(&b.0))
    });
    let title = if label.is_empty() { "keys" } else { label };
    WhichKey {
        title: title.to_string(),
        entries,
    }
}

/// The entries after the surround operator: only the text-object
/// groups `a` (around) and `i` (inner). The other motions work, but the
/// popup does not show them.
fn object_entries(node: &Node) -> WhichKey {
    let mut popup = group_entries("surround", node);
    popup.entries.retain(|(key, _)| key == "a" || key == "i");
    popup
}

/// The first line of `text`, short, with a line break shown as `⏎`.
fn preview(text: &str) -> String {
    let flat = text.trim_end_matches('\n').replace('\n', "⏎");
    let mut short: String = flat.chars().take(PREVIEW).collect();
    if flat.chars().count() > PREVIEW {
        short.push('…');
    }
    short
}

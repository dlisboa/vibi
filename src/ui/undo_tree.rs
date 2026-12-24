//! The `:undo` picker: the undo tree on the left, and on the right the
//! text of the selected revision.
//!
//! ```text
//! ╭─ undo tree ────────────────────────────────────────╮
//! │ @ 3  1m ago       │  1 one                          │
//! │ | * 2  3m ago     │  2▎three        ▎ = changed by  │
//! │ |/                │                   the step      │
//! │ * 1  4m ago saved │                                 │
//! │ * 0  original     │                                 │
//! ╰────────────────────────────────────────────────────╯
//! ```
//!
//! The rows come from `undo_graph::layout`. The preview is
//! `History::text_at` of the selected revision, with the lines of its
//! step marked (`History::changed_lines`). It is built once for each
//! selection and kept in `preview`.
//!
//! The picker does not change the document until `<CR>`. Then it calls
//! `accept`, which the app gives: the jump changes the editor, and the UI
//! only reads it.

use std::cell::{Cell, RefCell};
use std::time::Instant;

use ropey::Rope;

use super::compositor::{Component, EventResult};
use super::list::VisibleRows;
use super::popup::{Anchor, draw_box, pad_x, place};
use super::surface::Surface;
use super::theme::Theme;
use super::undo_graph::{GraphRow, age, layout};
use crate::core::history::History;
use crate::core::rect::Rect;
use crate::editor::Editor;
use crate::editor::document::DocId;
use crate::input::key::{KeyCode, KeyEvent, Mods};

/// The key `<C-{c}>`.
fn ctrl(c: char) -> KeyEvent {
    KeyEvent::new(KeyCode::Char(c), Mods::CTRL)
}

/// The action of `<CR>`: go to revision `usize` of document `DocId`.
pub type Accept = fn(&mut Editor, DocId, usize);

/// The text of one revision, for the preview pane.
#[derive(Debug)]
struct Preview {
    revision: usize,
    text: Rope,
    changed: Vec<usize>,
}

/// The `:undo` picker. See the module doc.
#[derive(Debug)]
pub struct UndoTree {
    doc: DocId,
    /// The graph rows, each with its label.
    rows: Vec<(GraphRow, String)>,
    /// The index in `rows` of each revision row, top first.
    nodes: Vec<usize>,
    /// The selected revision row: an index in `nodes`.
    selected: usize,
    scroll: Cell<usize>,
    accept: Accept,
    preview: RefCell<Option<Preview>>,
}

impl UndoTree {
    /// The picker for document `doc`, with the ages at `now`. The current
    /// revision is selected. Return `None` if the document does not exist.
    pub fn new(editor: &Editor, doc: DocId, now: Instant, accept: Accept) -> Option<Self> {
        let document = editor.docs.get(&doc)?;
        let history = &document.history;
        let saved = document.saved_revision();
        let rows: Vec<(GraphRow, String)> = layout(history)
            .into_iter()
            .map(|row| {
                let label = row
                    .node
                    .map_or_else(String::new, |id| label(history, id, saved, now));
                (row, label)
            })
            .collect();
        let nodes: Vec<usize> = (0..rows.len())
            .filter(|&i| rows[i].0.node.is_some())
            .collect();
        let current = history.revision();
        let selected = nodes
            .iter()
            .position(|&i| rows[i].0.node == Some(current))
            .unwrap_or(0);
        Some(Self {
            doc,
            rows,
            nodes,
            selected,
            scroll: Cell::new(0),
            accept,
            preview: RefCell::new(None),
        })
    }

    /// The selected revision.
    fn revision(&self) -> Option<usize> {
        let row = *self.nodes.get(self.selected)?;
        self.rows[row].0.node
    }

    fn select(&mut self, delta: isize) {
        let last = self.nodes.len().saturating_sub(1);
        self.selected = self.selected.saturating_add_signed(delta).min(last);
    }

    fn draw_list(&self, surface: &mut Surface, area: Rect, theme: &Theme) {
        let selected_row = self.nodes.get(self.selected).copied().unwrap_or(0);
        let rows = VisibleRows::new(area, self.rows.len(), self.scroll.get(), selected_row);
        self.scroll.set(rows.scroll);
        for (i, cells) in rows.iter() {
            let (row, label) = &self.rows[i];
            let style = theme.popup_row(i == selected_row);
            surface.fill(cells, style);
            let text = pad_x(cells, 1);
            let x = surface.set_str(text.x, text.y, &row.graph, style, text.right());
            surface.set_str(x, text.y, label, style, text.right());
        }
        rows.draw_scrollbar(surface, theme);
    }

    fn draw_preview(&self, surface: &mut Surface, area: Rect, editor: &Editor) {
        let (Some(revision), Some(doc)) = (self.revision(), editor.docs.get(&self.doc)) else {
            return;
        };
        let mut cache = self.preview.borrow_mut();
        if cache.as_ref().is_none_or(|p| p.revision != revision) {
            let text = doc.history.text_at(revision, &doc.text).unwrap_or_default();
            let changed = doc.history.changed_lines(revision, &text);
            *cache = Some(Preview {
                revision,
                text,
                changed,
            });
        }
        if let Some(preview) = cache.as_ref() {
            draw_text(surface, pad_x(area, 1), preview, &editor.config.theme);
        }
    }
}

/// `3  5m ago saved`: the number, the age and the saved mark of `id`.
fn label(history: &History, id: usize, saved: usize, now: Instant) -> String {
    let when = if id == 0 {
        "original".to_string()
    } else {
        let secs = history
            .time(id)
            .map_or(0, |t| now.saturating_duration_since(t).as_secs());
        age(secs)
    };
    let mark = if id == saved { "  saved" } else { "" };
    format!("{id}  {when}{mark}")
}

/// Draw the text of `preview` with line numbers. A changed line has a
/// `▎` and the cursor-line background. The first changed line is in view.
fn draw_text(surface: &mut Surface, area: Rect, preview: &Preview, theme: &Theme) {
    let text = &preview.text;
    // A final line break ends the last line: no empty line after it.
    let len = text.len_chars();
    let final_break = len > 0 && text.char(len - 1) == '\n';
    let total = (text.len_lines() - usize::from(final_break)).max(1);
    let vis = usize::from(area.h);
    let first = preview.changed.first().copied().unwrap_or(0);
    let top = first.saturating_sub(vis / 3).min(total.saturating_sub(vis));
    let digits = total.to_string().len();
    let text_x = area.x + u16::try_from(digits + 1).unwrap_or(0);
    for line in top..(top + vis).min(total) {
        let y = area.y + u16::try_from(line - top).unwrap_or(0);
        let changed = preview.changed.binary_search(&line).is_ok();
        let base = if changed {
            theme.popup.patch(theme.popup_cursorline)
        } else {
            theme.popup
        };
        surface.fill(Rect::new(area.x, y, area.w, 1), base);
        let number = format!("{:>digits$}", line + 1);
        surface.set_str(area.x, y, &number, base.patch(theme.gutter), text_x);
        if changed {
            surface.set_str(text_x - 1, y, "▎", base.patch(theme.diff_change), text_x);
        }
        let content: String = text
            .line(line)
            .chars()
            .take_while(|&c| c != '\n')
            .map(|c| if c == '\t' { ' ' } else { c })
            .collect();
        surface.set_str(text_x, y, &content, base, area.right());
    }
}

impl Component for UndoTree {
    fn render(&self, screen: Rect, surface: &mut Surface, editor: &Editor) {
        let theme = &editor.config.theme;
        let w = (screen.w * 85 / 100).max(24).min(screen.w);
        let h = (screen.h * 80 / 100).max(6).min(screen.h.saturating_sub(2));
        let rect = place(Anchor::Center, w, h, screen);
        let body = draw_box(surface, rect, "undo tree", theme.popup_border, theme.popup);
        if body.h < 1 || body.w < 6 {
            return;
        }
        if body.w < 40 {
            return self.draw_list(surface, body, theme);
        }
        let list = Rect::new(body.x, body.y, body.w * 40 / 100, body.h);
        let div_x = list.right();
        for y in body.y..body.bottom() {
            surface.set_str(div_x, y, "│", theme.popup_border, body.right());
        }
        self.draw_list(surface, list, theme);
        let preview = Rect::new(div_x + 1, body.y, body.right() - div_x - 1, body.h);
        self.draw_preview(surface, preview, editor);
    }

    fn handle_key(&mut self, key: KeyEvent, editor: &mut Editor) -> EventResult {
        let (down, up) = (
            matches!(key.code, KeyCode::Down) || key == KeyEvent::char('j') || key == ctrl('n'),
            matches!(key.code, KeyCode::Up) || key == KeyEvent::char('k') || key == ctrl('p'),
        );
        if key.code == KeyCode::Esc || key == KeyEvent::char('q') || key == ctrl('c') {
            return EventResult::Close { pass_on: false };
        }
        if key.code == KeyCode::Enter {
            if let Some(revision) = self.revision() {
                (self.accept)(editor, self.doc, revision);
            }
            return EventResult::Close { pass_on: false };
        }
        if down || up {
            self.select(if down { 1 } else { -1 });
        } else if key.code == KeyCode::Home || key == KeyEvent::char('g') {
            self.selected = 0;
        } else if key.code == KeyCode::End || key.code == KeyCode::Char('G') {
            self.select(isize::MAX);
        }
        EventResult::Consumed
    }

    fn name(&self) -> &'static str {
        "undo-tree"
    }

    fn is_stale(&self, editor: &Editor) -> bool {
        !editor.docs.contains_key(&self.doc)
    }
}

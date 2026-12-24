//! Reusable scrollable menu (`Menu<T: MenuItem>`) and the LSP action/completion
//! menu layer (`ActionMenu`).
//!
//! `Menu<T>` renders a rounded popup with selection, scrolling, a `▐`
//! scrollbar when items overflow, and an optional documentation side panel
//! for the selected item. Command-line completion, LSP code actions and LSP
//! completion all build on `Menu<T>`.

use super::compositor::{Component, EventResult};
use super::popup::{Anchor, draw_box, pad_x, place};
use super::style::Style;
use super::surface::Surface;
use super::theme::Theme;
use crate::core::rect::Rect;
use crate::core::width::char_width;
use crate::editor::Editor;
use crate::editor::lsp_state::LspRequest;
use crate::editor::mode::Mode;
use crate::input::key::{KeyCode, KeyEvent, Mods};

/// The default row limit of a menu.
const DEFAULT_MAX_ROWS: usize = 12;

/// The widest a documentation side panel gets, in cells.
const MAX_DOC_WIDTH: u16 = 48;

/// The narrowest side panel worth drawing, in cells.
const MIN_DOC_WIDTH: u16 = 16;

/// A styled piece of text inside a `Line`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    /// The text.
    pub text: String,
    /// Style patched onto the row's base style.
    pub style: Style,
}

impl Span {
    /// A span with `text` and `style`.
    pub fn new(text: impl Into<String>, style: Style) -> Self {
        Self {
            text: text.into(),
            style,
        }
    }
}

/// A line of styled spans, drawn on one row of a `Menu`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Line {
    /// The spans from left to right.
    pub spans: Vec<Span>,
}

impl Line {
    /// A line with one unstyled span.
    pub fn plain(text: impl Into<String>) -> Self {
        Self {
            spans: vec![Span::new(text, Style::new())],
        }
    }

    /// A line made from `spans`.
    pub fn new(spans: Vec<Span>) -> Self {
        Self { spans }
    }

    /// The display width of the line in cells.
    pub fn width(&self) -> usize {
        self.spans
            .iter()
            .flat_map(|s| s.text.chars())
            .map(|c| char_width(c, 1, 0))
            .sum()
    }

    /// Draw the line from `(x, y)` up to `max_x`, patching each span onto `base`.
    pub fn draw(&self, surface: &mut Surface, mut x: u16, y: u16, base: Style, max_x: u16) {
        for span in &self.spans {
            if x >= max_x {
                break;
            }
            let style = base.patch(span.style);
            x = surface.set_str(x, y, &span.text, style, max_x);
        }
    }
}

/// One entry in a `Menu`.
pub trait MenuItem: std::fmt::Debug {
    /// The styled label for the row.
    fn label(&self) -> Line;

    /// Optional documentation for the side panel when this item is selected.
    fn doc(&self) -> Option<String> {
        None
    }
}

/// A reusable scrollable menu with an optional doc side panel.
#[derive(Debug, Clone)]
pub struct Menu<T: MenuItem> {
    items: Vec<T>,
    selected: usize,
    max_rows: usize,
}

impl<T: MenuItem> Menu<T> {
    /// A menu showing `items`, with item 0 selected.
    pub fn new(items: Vec<T>) -> Self {
        Self {
            items,
            selected: 0,
            max_rows: DEFAULT_MAX_ROWS,
        }
    }

    /// Set the maximum number of visible item rows.
    #[must_use]
    pub fn with_max_rows(mut self, max_rows: usize) -> Self {
        self.max_rows = max_rows.max(1);
        self
    }

    /// Select the item at `index`, or the last item.
    pub fn set_selected(&mut self, index: usize) {
        self.selected = index.min(self.items.len().saturating_sub(1));
    }

    /// The currently selected item, if any.
    pub fn selected_item(&self) -> Option<&T> {
        self.items.get(self.selected)
    }

    /// Draw the menu at `anchor` inside `screen`, plus the doc panel if present.
    pub fn render(&self, anchor: Anchor, screen: Rect, surface: &mut Surface, theme: &Theme) {
        if self.items.is_empty() {
            return;
        }
        let rect = self.box_rect(anchor, screen);
        let inner = draw_box(surface, rect, "", theme.popup_border, theme.popup);
        if inner.is_empty() {
            return;
        }
        let vis = usize::from(inner.h);
        let scroll = clamp_scroll(0, self.selected, self.items.len(), vis);
        let has_bar = self.items.len() > vis && inner.w > 2;
        let row_w = inner.w - u16::from(has_bar);
        self.draw_rows(
            surface,
            Rect::new(inner.x, inner.y, row_w, inner.h),
            scroll,
            theme,
        );
        if has_bar {
            draw_scrollbar(surface, inner, scroll, self.items.len(), theme.popup_border);
        }
        if let Some(doc) = self.selected_item().and_then(MenuItem::doc)
            && !doc.trim().is_empty()
        {
            draw_doc_panel(surface, rect, screen, &doc, theme);
        }
    }

    fn box_rect(&self, anchor: Anchor, screen: Rect) -> Rect {
        let rows = self.items.len().min(self.max_rows);
        let needs_bar = self.items.len() > rows;
        let label_w = self
            .items
            .iter()
            .map(|i| i.label().width())
            .max()
            .unwrap_or(1);
        let content_w = label_w + 2 + usize::from(needs_bar);
        let w = u16::try_from(content_w + 2).unwrap_or(u16::MAX);
        let h = u16::try_from(rows + 2).unwrap_or(u16::MAX);
        place(anchor, w, h, screen)
    }

    fn draw_rows(&self, surface: &mut Surface, area: Rect, scroll: usize, theme: &Theme) {
        let padded = pad_x(area, 1);
        for row in 0..usize::from(area.h) {
            let idx = scroll + row;
            let Some(item) = self.items.get(idx) else {
                break;
            };
            let y = area.y + u16::try_from(row).unwrap_or(0);
            let style = if idx == self.selected {
                theme.popup_selected
            } else {
                theme.popup
            };
            surface.fill(Rect::new(area.x, y, area.w, 1), style);
            item.label()
                .draw(surface, padded.x, y, style, padded.right());
        }
    }
}

/// Keep `scroll` valid for the actual inner height (which may shrink on a tiny
/// terminal).
fn clamp_scroll(scroll: usize, selected: usize, total: usize, vis: usize) -> usize {
    let vis = vis.max(1);
    let mut s = scroll.min(total.saturating_sub(vis));
    if selected < s {
        s = selected;
    } else if selected >= s + vis {
        s = selected + 1 - vis;
    }
    s
}

/// Draw a `▐` scrollbar thumb on the last column of `inner`.
fn draw_scrollbar(surface: &mut Surface, inner: Rect, scroll: usize, total: usize, style: Style) {
    let vis = usize::from(inner.h);
    if total <= vis || vis == 0 {
        return;
    }
    let thumb_len = (vis * vis / total).max(1).min(vis);
    let max_scroll = total - vis;
    let thumb_top = scroll * (vis - thumb_len) / max_scroll;
    let x = inner.right() - 1;
    for row in thumb_top..thumb_top + thumb_len {
        let y = inner.y + u16::try_from(row).unwrap_or(0);
        surface.set_str(x, y, "▐", style, inner.right());
    }
}

/// Draw a documentation box beside `menu_rect` (right if it fits, else left).
fn draw_doc_panel(surface: &mut Surface, menu_rect: Rect, screen: Rect, doc: &str, theme: &Theme) {
    let reserve = if screen.h > 2 { 2 } else { 1 };
    let usable = screen.split_bottom(reserve).0;
    let Some((rect, wrapped)) = doc_panel_layout(menu_rect, usable, doc) else {
        return;
    };
    let inner = draw_box(surface, rect, "", theme.popup_border, theme.popup);
    let padded = pad_x(inner, 1);
    for (i, line) in wrapped.iter().enumerate().take(usize::from(padded.h)) {
        let row_y = padded.y + u16::try_from(i).unwrap_or(0);
        surface.set_str(padded.x, row_y, line, theme.popup, padded.right());
    }
}

/// Place and wrap a documentation side panel next to `menu_rect`.
fn doc_panel_layout(menu_rect: Rect, usable: Rect, doc: &str) -> Option<(Rect, Vec<String>)> {
    let right_space = usable.right().saturating_sub(menu_rect.right());
    let left_space = menu_rect.x.saturating_sub(usable.x);
    let (avail_w, on_right) = if right_space >= MIN_DOC_WIDTH {
        (right_space, true)
    } else if left_space >= MIN_DOC_WIDTH {
        (left_space, false)
    } else {
        return None;
    };
    let max_box_w = avail_w.min(MAX_DOC_WIDTH);
    let wrapped = wrap_doc(doc, usize::from(max_box_w.saturating_sub(4)).max(1));
    let longest = wrapped.iter().map(|l| l.chars().count()).max().unwrap_or(1);
    let box_w = u16::try_from(longest + 4)
        .unwrap_or(max_box_w)
        .min(max_box_w);
    let max_h = usable.bottom().saturating_sub(usable.y).max(3);
    let box_h = u16::try_from(wrapped.len() + 2)
        .unwrap_or(max_h)
        .min(menu_rect.h.max(6))
        .min(max_h);
    let x = if on_right {
        menu_rect.right()
    } else {
        menu_rect.x - box_w
    };
    let y = menu_rect
        .bottom()
        .saturating_sub(box_h)
        .max(usable.y)
        .min(usable.bottom().saturating_sub(box_h));
    Some((Rect::new(x, y, box_w, box_h), wrapped))
}

/// Word-wrap `text` to lines of at most `width` chars.
fn wrap_doc(text: &str, width: usize) -> Vec<String> {
    let mut out = Vec::new();
    for raw in text.lines() {
        if raw.is_empty() {
            out.push(String::new());
            continue;
        }
        let mut current = String::new();
        for word in raw.split_whitespace() {
            let cur_len = current.chars().count();
            let word_len = word.chars().count();
            if cur_len > 0 && cur_len + 1 + word_len > width {
                out.push(std::mem::take(&mut current));
            }
            if !current.is_empty() {
                current.push(' ');
            }
            current.push_str(word);
        }
        if !current.is_empty() {
            out.push(current);
        }
    }
    out
}

/// One LSP completion entry with optional kind badge, detail and documentation.
#[derive(Debug, Clone)]
pub struct CompletionEntry {
    /// Completion label shown in the list.
    pub label: String,
    /// LSP `CompletionItemKind` code (1..=25).
    pub kind: Option<u8>,
    /// Short type/signature detail.
    pub detail: Option<String>,
    /// Full documentation text.
    pub doc: Option<String>,
}

/// Rendered menu item with a pre-built styled `Line` and optional doc.
#[derive(Debug, Clone)]
struct StyledItem {
    line: Line,
    doc: Option<String>,
}

impl MenuItem for StyledItem {
    fn label(&self) -> Line {
        self.line.clone()
    }

    fn doc(&self) -> Option<String> {
        self.doc.clone()
    }
}

/// Single-letter badge and color for an LSP `CompletionItemKind`.
fn kind_badge(kind: Option<u8>, theme: &Theme) -> (&'static str, Style) {
    let p = &theme.palette;
    let fg = |rgb: (u8, u8, u8)| {
        Style::new()
            .fg(super::style::Color::Rgb(rgb.0, rgb.1, rgb.2))
            .bold()
    };
    match kind {
        Some(2..=4) => ("f", fg(p.blue)),
        Some(5 | 6 | 10) => ("v", fg(p.yellow)),
        Some(7 | 8 | 13 | 22 | 25) => ("t", fg(p.cyan)),
        Some(9) => ("m", fg(p.purple)),
        Some(14) => ("k", fg(p.purple)),
        Some(12 | 20 | 21) => ("c", fg(p.orange)),
        Some(15) => ("s", fg(p.green)),
        _ => ("·", fg(p.fg_dim)),
    }
}

/// What an `ActionMenu` is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuKind {
    /// Code actions: numbered, modal.
    CodeActions,
    /// Completion of the word that starts at char `start`.
    Completion {
        /// The first char of the word.
        start: usize,
    },
}

/// The LSP menu layer (code actions and completion), drawn with `Menu`.
#[derive(Debug)]
pub struct ActionMenu {
    kind: MenuKind,
    items: Vec<CompletionEntry>,
    selected: usize,
    anchor: (u16, u16),
}

impl ActionMenu {
    /// A menu of plain `items` at the cell `anchor`.
    pub fn new(kind: MenuKind, items: Vec<String>, anchor: (u16, u16)) -> Self {
        let items = items
            .into_iter()
            .map(|label| CompletionEntry {
                label,
                kind: None,
                detail: None,
                doc: None,
            })
            .collect();
        Self {
            kind,
            items,
            selected: 0,
            anchor,
        }
    }

    /// A completion menu with kind badges and docs at `anchor`.
    pub fn completion(start: usize, items: Vec<CompletionEntry>, anchor: (u16, u16)) -> Self {
        Self {
            kind: MenuKind::Completion { start },
            items,
            selected: 0,
            anchor,
        }
    }

    /// The indices of the items to show: all code actions, or the
    /// completions that start with the typed word.
    fn visible(&self, editor: &Editor) -> Vec<usize> {
        let MenuKind::Completion { start } = self.kind else {
            return (0..self.items.len()).collect();
        };
        let (view, doc) = editor.current();
        let cursor = view.cursors.primary().pos.min(doc.text.len_chars());
        let prefix = doc
            .text
            .slice(start.min(cursor)..cursor)
            .to_string()
            .to_lowercase();
        let matches = |i: &usize| self.items[*i].label.to_lowercase().starts_with(&prefix);
        (0..self.items.len()).filter(matches).collect()
    }

    /// Move the selection by one step, with wrap-around.
    fn step(&mut self, count: usize, forward: bool) {
        if count > 0 {
            self.selected = if forward {
                (self.selected + 1) % count
            } else {
                (self.selected + count - 1) % count
            };
        }
    }

    fn styled_item(&self, i: usize, row: usize, theme: &Theme) -> StyledItem {
        let entry = &self.items[i];
        match self.kind {
            MenuKind::CodeActions => StyledItem {
                line: Line::plain(format!("{}. {}", row + 1, entry.label)),
                doc: None,
            },
            MenuKind::Completion { .. } => {
                let (badge, badge_style) = kind_badge(entry.kind, theme);
                let line = Line::new(vec![
                    Span::new(badge, badge_style),
                    Span::new(" ", Style::new()),
                    Span::new(&entry.label, Style::new()),
                ]);
                let doc = match (&entry.detail, &entry.doc) {
                    (Some(det), Some(doc)) => Some(format!("{det}\n\n{doc}")),
                    (Some(det), None) => Some(det.clone()),
                    (None, Some(doc)) => Some(doc.clone()),
                    (None, None) => None,
                };
                StyledItem { line, doc }
            }
        }
    }

    fn pick(&self, editor: &mut Editor, item: usize) -> EventResult {
        let request = match self.kind {
            MenuKind::CodeActions => LspRequest::PickCodeAction(item),
            MenuKind::Completion { .. } => LspRequest::AcceptCompletion(item),
        };
        editor.lsp_requests.push(request);
        EventResult::Close { pass_on: false }
    }
}

impl Component for ActionMenu {
    fn render(&self, screen: Rect, surface: &mut Surface, editor: &Editor) {
        let visible = self.visible(editor);
        if visible.is_empty() {
            return;
        }
        let theme = &editor.config.theme;
        let entries: Vec<StyledItem> = visible
            .iter()
            .enumerate()
            .map(|(r, &i)| self.styled_item(i, r, theme))
            .collect();
        let mut menu = Menu::new(entries);
        menu.set_selected(self.selected);
        menu.render(
            Anchor::Cursor(self.anchor.0, self.anchor.1),
            screen,
            surface,
            theme,
        );
    }

    fn handle_key(&mut self, key: KeyEvent, editor: &mut Editor) -> EventResult {
        let visible = self.visible(editor);
        let modal = self.kind == MenuKind::CodeActions;
        self.selected = self.selected.min(visible.len().saturating_sub(1));
        match (key.code, key.mods) {
            (KeyCode::Esc, _) => EventResult::Close { pass_on: !modal },
            (KeyCode::Enter, _) => match visible.get(self.selected) {
                Some(&item) => self.pick(editor, item),
                None => EventResult::Close { pass_on: true },
            },
            (KeyCode::Down | KeyCode::Tab, _) | (KeyCode::Char('n'), Mods::CTRL) => {
                self.step(visible.len(), true);
                EventResult::Consumed
            }
            (KeyCode::Up | KeyCode::BackTab, _) | (KeyCode::Char('p'), Mods::CTRL) => {
                self.step(visible.len(), false);
                EventResult::Consumed
            }
            (KeyCode::Char(c @ ('j' | 'k')), Mods::NONE) if modal => {
                self.step(visible.len(), c == 'j');
                EventResult::Consumed
            }
            (KeyCode::Char(c @ '1'..='9'), Mods::NONE) if modal => {
                let row = c
                    .to_digit(10)
                    .and_then(|d| usize::try_from(d).ok())
                    .unwrap_or(1)
                    - 1;
                visible
                    .get(row)
                    .map_or(EventResult::Consumed, |&item| self.pick(editor, item))
            }
            _ if modal => EventResult::Consumed,
            _ => EventResult::Ignored,
        }
    }

    fn name(&self) -> &'static str {
        "menu"
    }

    fn is_stale(&self, editor: &Editor) -> bool {
        match self.kind {
            MenuKind::CodeActions => false,
            MenuKind::Completion { start } => {
                let cursor = editor.current().0.cursors.primary().pos;
                editor.mode != Mode::Insert || cursor < start || self.visible(editor).is_empty()
            }
        }
    }
}

//! Fuzzy picker overlay: centered list + live filter + syntax-highlighted preview.
//!
//! Keys inside the picker:
//! - Printable chars: append to query (incremental re-filter over prior matches)
//! - `<BS>` / `<C-u>`: edit or clear the query
//! - `<C-n>` / `<Down>`, `<C-p>` / `<Up>`: move selection
//! - `<CR>`: accept in current window
//! - `<C-s>`: accept in a horizontal split
//! - `<C-v>`: accept in a vertical split
//! - `<C-c>`: stop the background job (listing or search)
//! - `<Esc>`: close (dropping the picker cancels its job)
//!
//! The picker keeps and draws at most `MAX_ROWS` rows (`picker_matches`).
//! Items can arrive from a background job (`picker_source`, `job`): the
//! app calls `Component::poll`, and the picker merges each batch.

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use ropey::Rope;

use super::compositor::{Component, EventResult};
pub use super::picker_matches::MAX_ROWS;
use super::picker_matches::Matches;
pub use super::picker_source::DEBOUNCE;
use super::picker_source::{Polled, Source};
use super::popup::{Anchor, draw_box, pad_x, place};
use super::style::{Modifiers, Style};
use super::surface::Surface;
use super::theme::Theme;
use crate::config::filetypes::Filetypes;
use crate::core::rect::Rect;
use crate::editor::Editor;
use crate::editor::language::detect;
use crate::editor::lsp_state::Severity;
use crate::input::key::{KeyCode, KeyEvent, Mods};
use crate::job::Job;
use crate::syntax::Syntax;

/// How an accepted picker item should open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Open {
    /// Open in the focused window.
    Current,
    /// Open in a horizontal split (`<C-s>`).
    Split,
    /// Open in a vertical split (`<C-v>`).
    VSplit,
}

/// Content shown in the picker's right-hand preview pane.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreviewTarget {
    /// A file on disk, centered around 0-based `line`.
    File {
        /// Path to read.
        path: PathBuf,
        /// 0-based line to highlight and center.
        line: usize,
    },
    /// Plain text (for example ex command documentation).
    Text(String),
}

/// One candidate inside a `Picker`.
pub trait PickerItem: std::fmt::Debug {
    /// Text matched by the fuzzy query and displayed in the list.
    fn text(&self) -> Cow<'_, str>;

    /// Optional preview for the right pane when selected.
    fn preview(&self) -> Option<PreviewTarget> {
        None
    }

    /// The severity of a diagnostic item. The row gets the color of it.
    fn severity(&self) -> Option<Severity> {
        None
    }

    /// How many chars at the start of the text are a location
    /// (`path:line:col`). The list draws them muted, like a comment, so
    /// the text after them stands out. 0 for no muted part.
    fn muted_len(&self) -> usize {
        0
    }

    /// Action when the user accepts this item.
    fn on_accept(&self, ed: &mut Editor, how: Open);
}

/// How many columns `<Left>` and `<Right>` scroll the list.
const HSTEP: isize = 8;

/// Cached syntax-highlighted file loaded for the preview pane.
#[derive(Debug)]
struct CachedFile {
    path: PathBuf,
    text: Rope,
    syntax: Option<Syntax>,
}

/// Fuzzy picker modal component.
#[derive(Debug)]
pub struct Picker<T: PickerItem> {
    title: String,
    items: Vec<T>,
    query: String,
    matches: Matches,
    selected: usize,
    scroll: usize,
    /// Columns that the list is scrolled to the right (`<Right>`).
    hscroll: usize,
    /// The width of the list the last time it was drawn, to limit `hscroll`.
    list_width: Cell<u16>,
    preview: bool,
    cache: RefCell<Option<CachedFile>>,
    /// The background job that sends items: a listing, or the search of
    /// a live picker (live grep), whose query is not a fuzzy filter.
    source: Option<Source<T>>,
}

impl<T: PickerItem> Picker<T> {
    /// Create a picker with `title` and `items`.
    pub fn new(title: impl Into<String>, items: Vec<T>) -> Self {
        let matches = Matches::new(&items, "");
        Self {
            title: title.into(),
            items,
            query: String::new(),
            matches,
            selected: 0,
            scroll: 0,
            hscroll: 0,
            list_width: Cell::new(0),
            preview: true,
            cache: RefCell::new(None),
            source: None,
        }
    }

    /// A picker whose items come from `job`, a listing that runs in the
    /// background. The query filters the items that have arrived.
    pub fn with_job(title: impl Into<String>, job: Job<T>) -> Self {
        let mut picker = Self::new(title, Vec::new());
        picker.source = Some(Source::listing(job));
        picker
    }

    /// A live picker, as for grep. `search` starts a job for a query; its
    /// items are the rows, in its order: the picker does not filter them.
    /// A change of the query cancels the job, and the next search starts
    /// `DEBOUNCE` after the last change. The query starts as `query`; if
    /// it is not empty, the first search starts at the first poll.
    pub fn live(
        title: impl Into<String>,
        query: &str,
        search: impl FnMut(&str) -> Job<T> + 'static,
    ) -> Self {
        let mut picker = Self::new(title, Vec::new());
        picker.source = Some(Source::live(Box::new(search), query));
        picker.query = query.to_string();
        picker
    }

    /// Enable or disable the preview pane.
    #[must_use]
    pub fn with_preview(mut self, preview: bool) -> Self {
        self.preview = preview;
        self
    }

    /// The current filter query.
    pub fn query(&self) -> &str {
        &self.query
    }

    /// The number of items that have arrived.
    pub fn item_count(&self) -> usize {
        self.items.len()
    }

    /// True for a live picker: the query is a search, not a filter.
    fn is_live(&self) -> bool {
        self.source.as_ref().is_some_and(Source::is_live)
    }

    /// The query changed. A live picker starts a new search (after the
    /// debounce). Else recompute `matches`: when `incremental` is true,
    /// only score again the items that match now.
    fn query_changed(&mut self, incremental: bool) {
        if let Some(source) = self.source.as_mut().filter(|s| s.is_live()) {
            source.query_changed();
            return;
        }
        self.matches = if incremental {
            self.matches.narrow(&self.items, &self.query)
        } else {
            Matches::new(&self.items, &self.query)
        };
        self.reset_view();
    }

    fn reset_view(&mut self) {
        self.selected = 0;
        self.scroll = 0;
        self.hscroll = 0;
    }

    /// Add a batch of items from the job. The selected item stays
    /// selected if it is still in the rows.
    fn add_items(&mut self, batch: Vec<T>) {
        let selected = self.matches.rows().get(self.selected).map(|r| r.0);
        let start = self.items.len();
        self.items.extend(batch);
        let query = if self.is_live() { "" } else { &self.query };
        self.matches
            .extend(&self.items, query, start..self.items.len());
        let rows = self.matches.rows();
        self.selected = selected
            .and_then(|s| rows.iter().position(|r| r.0 == s))
            .unwrap_or_else(|| self.selected.min(rows.len().saturating_sub(1)));
    }

    /// Scroll the list `delta` columns to the right (left if negative).
    /// The last char of the longest label stays in view at the end.
    fn scroll_x(&mut self, delta: isize) {
        let longest = self
            .matches
            .rows()
            .iter()
            .map(|&(i, _, _)| self.items[i].text().chars().count())
            .max()
            .unwrap_or(0);
        let width = usize::from(self.list_width.get().saturating_sub(2));
        let max = if width == 0 {
            longest
        } else {
            longest.saturating_sub(width)
        };
        self.hscroll = self.hscroll.saturating_add_signed(delta).min(max);
    }

    fn step(&mut self, forward: bool) {
        let n = self.matches.rows().len();
        if n == 0 {
            return;
        }
        self.selected = if forward {
            (self.selected + 1) % n
        } else {
            (self.selected + n - 1) % n
        };
    }

    fn accept(&self, editor: &mut Editor, how: Open) -> EventResult {
        if let Some(&(idx, _, _)) = self.matches.rows().get(self.selected)
            && let Some(item) = self.items.get(idx)
        {
            item.on_accept(editor, how);
        }
        EventResult::Close { pass_on: false }
    }

    fn draw_prompt(&self, surface: &mut Surface, inner: Rect, theme: &Theme) {
        let prompt_row = pad_x(Rect::new(inner.x, inner.y, inner.w, 1), 1);
        // `+`: the job still sends items.
        let loading = if self.is_loading() { "+" } else { "" };
        let count = format!("{}/{}{loading}", self.matches.count(), self.items.len());
        let count_w = u16::try_from(count.chars().count()).unwrap_or(0);
        let text_max = prompt_row.right().saturating_sub(count_w + 1);
        let x = surface.set_str(
            prompt_row.x,
            prompt_row.y,
            "> ",
            theme.which_key_key,
            text_max,
        );
        surface.set_str(x, prompt_row.y, &self.query, theme.popup, text_max);
        if prompt_row.w > count_w + 2 {
            let cx = prompt_row.right() - count_w;
            surface.set_str(cx, prompt_row.y, &count, theme.gutter, prompt_row.right());
        }
        if inner.h >= 2 {
            let rule_y = inner.y + 1;
            for rx in inner.x..inner.right() {
                surface.set_str(rx, rule_y, "─", theme.popup_border, inner.right());
            }
        }
    }

    fn draw_list(&self, surface: &mut Surface, area: Rect, theme: &Theme) {
        let vis = usize::from(area.h);
        if vis == 0 {
            return;
        }
        let rows = self.matches.rows();
        let scroll = keep_visible(self.scroll, self.selected, rows.len(), vis);
        let has_bar = rows.len() > vis && area.w > 2;
        let list_w = area.w - u16::from(has_bar);
        self.list_width.set(list_w);
        let padded = pad_x(Rect::new(area.x, area.y, list_w, area.h), 1);
        let match_style = Style {
            fg: theme.which_key_key.fg,
            ..Style::new()
        }
        .bold();
        for row in 0..vis {
            let Some(&(idx, _, ref matched)) = rows.get(scroll + row) else {
                break;
            };
            let y = area.y + u16::try_from(row).unwrap_or(0);
            let item = &self.items[idx];
            let selected = scroll + row == self.selected;
            let mut base = if selected {
                theme.popup_selected
            } else {
                theme.popup
            };
            // A diagnostic row has the color of its severity: red, yellow or cyan.
            if let Some(color) = item.severity().map(|s| severity_color(theme, s)) {
                base = base.patch(color);
            }
            surface.fill(Rect::new(area.x, y, list_w, 1), base);
            // Muted like a comment. On the selected row the comment color
            // has little contrast with the blue background: dim the row
            // color instead.
            let muted_style = if selected {
                base.add(Modifiers::DIM)
            } else {
                base.patch(Style {
                    fg: theme.get("comment").fg,
                    ..Style::new()
                })
            };
            let muted = Muted {
                len: item.muted_len(),
                style: muted_style,
            };
            draw_matched_text(
                surface,
                padded.x,
                y,
                &item.text(),
                self.hscroll,
                matched,
                base,
                base.patch(match_style),
                &muted,
                padded.right(),
            );
        }
        if has_bar {
            draw_scrollbar(surface, area, scroll, rows.len(), theme.popup_border);
        }
    }

    fn draw_preview(&self, surface: &mut Surface, area: Rect, theme: &Theme, rules: &Filetypes) {
        let Some(&(idx, _, _)) = self.matches.rows().get(self.selected) else {
            return;
        };
        let Some(target) = self.items.get(idx).and_then(PickerItem::preview) else {
            return;
        };
        let padded = pad_x(area, 1);
        match target {
            PreviewTarget::Text(text) => {
                for (i, line) in text.lines().enumerate().take(usize::from(padded.h)) {
                    let y = padded.y + u16::try_from(i).unwrap_or(0);
                    surface.set_str(padded.x, y, line, theme.popup, padded.right());
                }
            }
            PreviewTarget::File { path, line } => {
                self.draw_file_preview(surface, padded, &path, line, theme, rules);
            }
        }
    }

    fn draw_file_preview(
        &self,
        surface: &mut Surface,
        area: Rect,
        path: &Path,
        target_line: usize,
        theme: &Theme,
        rules: &Filetypes,
    ) {
        let mut cache = self.cache.borrow_mut();
        let needs_load = cache.as_ref().is_none_or(|c| c.path != path);
        if needs_load {
            *cache = load_preview(path, rules);
        }
        let Some(cached) = cache.as_ref() else {
            return;
        };
        let total = cached.text.len_lines().max(1);
        let vis = usize::from(area.h);
        let top = target_line
            .saturating_sub(vis / 3)
            .min(total.saturating_sub(vis));
        let highlights = cached.syntax.as_ref().map_or_else(Vec::new, |s| {
            s.highlights(&cached.text, top..top + vis)
                .into_iter()
                .map(|h| (h.start, h.end, theme.get(s.scope(h.capture))))
                .collect()
        });
        // Line numbers on the left, if the pane is wide enough.
        let digits = total.to_string().len();
        let gutter_w = u16::try_from(digits + 1).unwrap_or(0);
        let gutter_w = if area.w > gutter_w + 10 { gutter_w } else { 0 };
        let digits = usize::from(gutter_w.saturating_sub(1));
        let text_area = Rect::new(area.x + gutter_w, area.y, area.w - gutter_w, area.h);
        for row in 0..vis {
            let line = top + row;
            if line >= total {
                break;
            }
            let y = area.y + u16::try_from(row).unwrap_or(0);
            let row_base = if line == target_line {
                theme.popup.patch(theme.popup_cursorline)
            } else {
                theme.popup
            };
            surface.fill(Rect::new(area.x, y, area.w, 1), row_base);
            let number_style = if line == target_line {
                row_base.patch(theme.gutter_current)
            } else {
                row_base.patch(theme.gutter)
            };
            let number = format!("{:>digits$}", line + 1);
            surface.set_str(area.x, y, &number, number_style, text_area.x);
            draw_preview_line(
                surface,
                &cached.text,
                line,
                &highlights,
                text_area,
                y,
                row_base,
            );
        }
    }
}

impl<T: PickerItem> Component for Picker<T> {
    fn render(&self, screen: Rect, surface: &mut Surface, editor: &Editor) {
        let theme = &editor.config.theme;
        let w = (screen.w * 85 / 100).max(24).min(screen.w);
        let h = (screen.h * 80 / 100).max(8).min(screen.h.saturating_sub(2));
        let rect = place(Anchor::Center, w, h, screen);
        let inner = draw_box(surface, rect, &self.title, theme.popup_border, theme.popup);
        if inner.h < 3 || inner.w < 6 {
            return;
        }
        self.draw_prompt(surface, inner, theme);
        let body = Rect::new(inner.x, inner.y + 2, inner.w, inner.h - 2);
        let show_preview = self.preview && body.w >= 40;
        if show_preview {
            let left_w = body.w * 45 / 100;
            let list_area = Rect::new(body.x, body.y, left_w, body.h);
            let div_x = list_area.right();
            for y in body.y..body.bottom() {
                surface.set_str(div_x, y, "│", theme.popup_border, body.right());
            }
            let prev_area = Rect::new(div_x + 1, body.y, body.right() - div_x - 1, body.h);
            self.draw_list(surface, list_area, theme);
            self.draw_preview(surface, prev_area, theme, &editor.config.filetypes);
        } else {
            self.draw_list(surface, body, theme);
        }
    }

    fn handle_key(&mut self, key: KeyEvent, editor: &mut Editor) -> EventResult {
        match (key.code, key.mods) {
            (KeyCode::Esc, _) => EventResult::Close { pass_on: false },
            (KeyCode::Char('c'), Mods::CTRL) => {
                if let Some(source) = &mut self.source {
                    source.stop();
                }
                EventResult::Consumed
            }
            (KeyCode::Enter, _) => self.accept(editor, Open::Current),
            (KeyCode::Char('s'), Mods::CTRL) => self.accept(editor, Open::Split),
            (KeyCode::Char('v'), Mods::CTRL) => self.accept(editor, Open::VSplit),
            (KeyCode::Down, _) | (KeyCode::Char('n'), Mods::CTRL) => {
                self.step(true);
                EventResult::Consumed
            }
            (KeyCode::Up, _) | (KeyCode::Char('p'), Mods::CTRL) => {
                self.step(false);
                EventResult::Consumed
            }
            (KeyCode::Right, _) => {
                self.scroll_x(HSTEP);
                EventResult::Consumed
            }
            (KeyCode::Left, _) => {
                self.scroll_x(-HSTEP);
                EventResult::Consumed
            }
            (KeyCode::Backspace, _) => {
                if self.query.pop().is_some() {
                    self.query_changed(false);
                }
                EventResult::Consumed
            }
            (KeyCode::Char('u'), Mods::CTRL) => {
                if !self.query.is_empty() {
                    self.query.clear();
                    self.query_changed(false);
                }
                EventResult::Consumed
            }
            _ => {
                if let Some(c) = key.plain_char() {
                    self.query.push(c);
                    self.query_changed(true);
                }
                EventResult::Consumed
            }
        }
    }

    fn name(&self) -> &'static str {
        "picker"
    }

    fn poll(&mut self, now: Instant) {
        let Some(source) = &mut self.source else {
            return;
        };
        match source.poll(now, &self.query) {
            Polled::Idle => {}
            Polled::Restarted => {
                self.items.clear();
                self.matches = Matches::default();
                self.reset_view();
                // The new job may have items already.
                self.poll(now);
            }
            Polled::Items(batch) => self.add_items(batch),
        }
    }

    fn deadline(&self) -> Option<Instant> {
        self.source.as_ref().and_then(Source::deadline)
    }

    fn is_loading(&self) -> bool {
        self.source.as_ref().is_some_and(Source::is_loading)
    }
}

pub(super) fn keep_visible(scroll: usize, selected: usize, total: usize, vis: usize) -> usize {
    let mut s = scroll.min(total.saturating_sub(vis));
    if selected < s {
        s = selected;
    } else if selected >= s + vis {
        s = selected + 1 - vis;
    }
    s
}

/// The location part of a row: its length in chars and its style.
struct Muted {
    len: usize,
    style: Style,
}

#[expect(
    clippy::too_many_arguments,
    reason = "row drawing needs surface, coordinates, text, highlight indices and styles"
)]
fn draw_matched_text(
    surface: &mut Surface,
    mut x: u16,
    y: u16,
    text: &str,
    skip: usize,
    matched: &[usize],
    base: Style,
    hit_style: Style,
    muted: &Muted,
    max_x: u16,
) {
    let mut mi = 0;
    for (ci, ch) in text.chars().enumerate().skip(skip) {
        if x >= max_x {
            break;
        }
        while matched.get(mi).is_some_and(|&m| m < ci) {
            mi += 1;
        }
        let is_hit = matched.get(mi) == Some(&ci);
        if is_hit {
            mi += 1;
        }
        let style = if is_hit {
            hit_style
        } else if ci < muted.len {
            muted.style
        } else {
            base
        };
        x = surface.set_str(x, y, &ch.to_string(), style, max_x);
    }
}

/// The text color of a diagnostic row.
fn severity_color(theme: &Theme, severity: Severity) -> Style {
    let from = match severity {
        Severity::Error => theme.diagnostic_error,
        Severity::Warning => theme.diagnostic_warning,
        Severity::Info | Severity::Hint => theme.message_info,
    };
    Style {
        fg: from.fg,
        ..Style::new()
    }
}

pub(super) fn draw_scrollbar(
    surface: &mut Surface,
    area: Rect,
    scroll: usize,
    total: usize,
    style: Style,
) {
    let vis = usize::from(area.h);
    if total <= vis || vis == 0 {
        return;
    }
    let thumb_len = (vis * vis / total).max(1).min(vis);
    let thumb_top = scroll * (vis - thumb_len) / (total - vis);
    let x = area.right() - 1;
    for row in thumb_top..thumb_top + thumb_len {
        let y = area.y + u16::try_from(row).unwrap_or(0);
        surface.set_str(x, y, "▐", style, area.right());
    }
}

/// Read the file at `path` for the preview. The preview has no document,
/// so it finds the language with `detect` and the filetype `rules`, as
/// `Document::open` does.
fn load_preview(path: &Path, rules: &Filetypes) -> Option<CachedFile> {
    let content = fs::read_to_string(path).ok()?;
    let text = Rope::from_str(&content);
    let lang = detect(rules, path, content.lines().next().unwrap_or(""));
    let syntax = lang.and_then(|l| Syntax::parse(&text, l));
    Some(CachedFile {
        path: path.to_path_buf(),
        text,
        syntax,
    })
}

fn draw_preview_line(
    surface: &mut Surface,
    text: &Rope,
    line: usize,
    highlights: &[(usize, usize, Style)],
    area: Rect,
    y: u16,
    base: Style,
) {
    let start = text.line_to_char(line);
    let mut x = area.x;
    for (offset, ch) in text
        .line(line)
        .chars()
        .take_while(|&c| c != '\n')
        .enumerate()
    {
        if x >= area.right() {
            break;
        }
        let abs = start + offset;
        let syn = highlights
            .iter()
            .rev()
            .find(|&&(s, e, _)| abs >= s && abs < e)
            .map_or(Style::new(), |&(_, _, st)| st);
        let shown = if ch == '\t' {
            "    ".to_string()
        } else {
            ch.to_string()
        };
        x = surface.set_str(x, y, &shown, base.patch(syn), area.right());
    }
}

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
use super::highlight::{StyledRange, style_at, styled_ranges};
use super::list::VisibleRows;
pub use super::picker_matches::MAX_ROWS;
use super::picker_matches::{Matches, Row};
pub use super::picker_source::DEBOUNCE;
use super::picker_source::{Polled, Source};
use super::popup::{Anchor, draw_box, pad_x, place};
use super::style::{Modifiers, Style};
use super::surface::Surface;
use super::theme::Theme;
use crate::config::filetypes::Filetypes;
use crate::core::cycle;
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

impl CachedFile {
    /// Read the file at `path` for the preview. The preview has no document,
    /// so it finds the language with `detect` and the filetype `rules`, as
    /// `Document::open` does.
    fn load(path: &Path, rules: &Filetypes) -> Option<Self> {
        let content = fs::read_to_string(path).ok()?;
        let text = Rope::from_str(&content);
        let lang = detect(rules, path, content.lines().next().unwrap_or(""));
        let syntax = lang.and_then(|l| Syntax::parse(&text, l));
        Some(Self {
            path: path.to_path_buf(),
            text,
            syntax,
        })
    }

    /// Draw the lines around the line `target`, which has the background of
    /// a current line.
    fn draw(&self, surface: &mut Surface, area: Rect, target: usize, theme: &Theme) {
        let total = self.text.len_lines().max(1);
        let vis = usize::from(area.h);
        let top = target
            .saturating_sub(vis / 3)
            .min(total.saturating_sub(vis));
        let highlights = styled_ranges(self.syntax.as_ref(), &self.text, top..top + vis, theme);
        // Line numbers on the left, if the pane is wide enough.
        let gutter_w = u16::try_from(total.to_string().len() + 1).unwrap_or(0);
        let gutter_w = if area.w > gutter_w + 10 { gutter_w } else { 0 };
        let digits = usize::from(gutter_w.saturating_sub(1));
        for (line, y) in (top..total).zip(area.y..area.bottom()) {
            let (base, number_style) = if line == target {
                let base = theme.popup.patch(theme.popup_cursorline);
                (base, theme.gutter_current)
            } else {
                (theme.popup, theme.gutter)
            };
            let row = Rect::new(area.x, y, area.w, 1);
            surface.fill(row, base);
            let (gutter, text) = row.split_left(gutter_w);
            let number = format!("{:>digits$}", line + 1);
            let number_style = base.patch(number_style);
            surface.set_str(gutter.x, y, &number, number_style, gutter.right());
            self.draw_line(surface, text, line, &highlights, base);
        }
    }

    /// Draw the text of `line` in `row`. A tab is four spaces.
    fn draw_line(
        &self,
        surface: &mut Surface,
        row: Rect,
        line: usize,
        highlights: &[StyledRange],
        base: Style,
    ) {
        let start = self.text.line_to_char(line);
        let chars = self.text.line(line).chars().take_while(|&c| c != '\n');
        let mut x = row.x;
        for (offset, c) in chars.enumerate() {
            if x >= row.right() {
                break;
            }
            let style = base.patch(style_at(highlights, start + offset));
            let shown = if c == '\t' {
                "    ".to_string()
            } else {
                c.to_string()
            };
            x = surface.set_str(x, row.y, &shown, style, row.right());
        }
    }
}

/// Fuzzy picker modal component.
#[derive(Debug)]
pub struct Picker<T: PickerItem> {
    title: String,
    items: Vec<T>,
    query: String,
    matches: Matches,
    selected: usize,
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

    /// The selected row. `None` if no item matches.
    fn selected_row(&self) -> Option<&Row> {
        self.matches.rows().get(self.selected)
    }

    fn reset_view(&mut self) {
        self.selected = 0;
        self.hscroll = 0;
    }

    /// Add a batch of items from the job. The selected item stays
    /// selected if it is still in the rows.
    fn add_items(&mut self, batch: Vec<T>) {
        let selected = self.selected_row().map(|row| row.item);
        let start = self.items.len();
        self.items.extend(batch);
        let query = if self.is_live() { "" } else { &self.query };
        self.matches
            .add(&self.items, query, start..self.items.len());
        let rows = self.matches.rows();
        self.selected = selected
            .and_then(|item| rows.iter().position(|row| row.item == item))
            .unwrap_or_else(|| self.selected.min(rows.len().saturating_sub(1)));
    }

    /// Scroll the list `delta` columns to the right (left if negative).
    /// The last char of the longest label stays in view at the end.
    fn scroll_x(&mut self, delta: isize) {
        let longest = self
            .matches
            .rows()
            .iter()
            .map(|row| self.items[row.item].text().chars().count())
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
        self.selected = cycle::step(self.selected, self.matches.rows().len(), forward);
    }

    fn accept(&self, editor: &mut Editor, how: Open) -> EventResult {
        if let Some(row) = self.selected_row() {
            self.items[row.item].on_accept(editor, how);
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
        let best = self.matches.rows();
        let rows = VisibleRows::new(area, best.len(), 0, self.selected);
        self.list_width.set(rows.rect.w);
        for (i, cells) in rows.iter() {
            self.draw_row(surface, cells, &best[i], i == self.selected, theme);
        }
        rows.draw_scrollbar(surface, theme);
    }

    /// Draw the text of a row, with the matched chars in bold.
    fn draw_row(
        &self,
        surface: &mut Surface,
        cells: Rect,
        row: &Row,
        selected: bool,
        theme: &Theme,
    ) {
        let item = &self.items[row.item];
        let mut base = theme.popup_row(selected);
        // A diagnostic row has the color of its severity: red, yellow or cyan.
        if let Some(severity) = item.severity() {
            base = base.patch(severity_color(theme, severity));
        }
        surface.fill(cells, base);
        let hit = base.patch(theme.which_key_key.only_fg().bold());
        let muted = muted_style(base, selected, theme);
        let muted_len = item.muted_len();
        let area = pad_x(cells, 1);
        let mut x = area.x;
        for (i, c) in item.text().chars().enumerate().skip(self.hscroll) {
            if x >= area.right() {
                break;
            }
            let style = if row.hits.binary_search(&i).is_ok() {
                hit
            } else if i < muted_len {
                muted
            } else {
                base
            };
            x = surface.set_str(x, area.y, &c.to_string(), style, area.right());
        }
    }

    fn draw_preview(&self, surface: &mut Surface, area: Rect, theme: &Theme, rules: &Filetypes) {
        let selected = self.selected_row().map(|row| &self.items[row.item]);
        let Some(target) = selected.and_then(PickerItem::preview) else {
            return;
        };
        let area = pad_x(area, 1);
        match target {
            PreviewTarget::Text(text) => {
                for (y, line) in (area.y..area.bottom()).zip(text.lines()) {
                    surface.set_str(area.x, y, line, theme.popup, area.right());
                }
            }
            PreviewTarget::File { path, line } => {
                let mut cache = self.cache.borrow_mut();
                if cache.as_ref().is_none_or(|file| file.path != path) {
                    *cache = CachedFile::load(&path, rules);
                }
                if let Some(file) = cache.as_ref() {
                    file.draw(surface, area, line, theme);
                }
            }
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
            (KeyCode::Esc, _) => return EventResult::Close { pass_on: false },
            (KeyCode::Enter, _) => return self.accept(editor, Open::Current),
            (KeyCode::Char('s'), Mods::CTRL) => return self.accept(editor, Open::Split),
            (KeyCode::Char('v'), Mods::CTRL) => return self.accept(editor, Open::VSplit),
            (KeyCode::Char('c'), Mods::CTRL) => {
                if let Some(source) = &mut self.source {
                    source.stop();
                }
            }
            (KeyCode::Down, _) | (KeyCode::Char('n'), Mods::CTRL) => self.step(true),
            (KeyCode::Up, _) | (KeyCode::Char('p'), Mods::CTRL) => self.step(false),
            (KeyCode::Right, _) => self.scroll_x(HSTEP),
            (KeyCode::Left, _) => self.scroll_x(-HSTEP),
            (KeyCode::Backspace, _) => {
                if self.query.pop().is_some() {
                    self.query_changed(false);
                }
            }
            (KeyCode::Char('u'), Mods::CTRL) => {
                if !self.query.is_empty() {
                    self.query.clear();
                    self.query_changed(false);
                }
            }
            _ => {
                if let Some(c) = key.plain_char() {
                    self.query.push(c);
                    self.query_changed(true);
                }
            }
        }
        EventResult::Consumed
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

/// The style of the muted part of a row, muted like a comment. On the
/// selected row the comment color has little contrast with the blue
/// background: dim the row color instead.
fn muted_style(row: Style, selected: bool, theme: &Theme) -> Style {
    if selected {
        row.add(Modifiers::DIM)
    } else {
        row.patch(theme.get("comment").only_fg())
    }
}

/// The text color of a diagnostic row.
fn severity_color(theme: &Theme, severity: Severity) -> Style {
    let from = match severity {
        Severity::Error => theme.diagnostic_error,
        Severity::Warning => theme.diagnostic_warning,
        Severity::Info | Severity::Hint => theme.message_info,
    };
    from.only_fg()
}

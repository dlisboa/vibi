//! The output popup of `:sh`: the lines of a command, as they arrive.
//!
//! ```text
//! ╭ exit 1 · go test ./... ────────────╮
//! │ --- FAIL: TestParse (0.00s)        │
//! │ FAIL                               │
//! ╰────────────────────────────────────╯
//! ```
//!
//! A background job runs the command (`app::shell_job`) and sends
//! `Chunk`s. The popup follows the end of the output until the user
//! scrolls up. The popup is modal, like `less`: `j` `k` `<C-d>` `<C-u>`
//! `g` `G` and the arrows scroll; `<Esc>`, `q`, `<CR>` and `<C-c>` close
//! it and stop the command; each other key is ignored. Dropping the popup
//! cancels the job, which kills the command.
//!
//! `Options::shell_popup` decides the place: in the middle, sized to the
//! output, or above the command line, over the full width and at most a
//! third of the screen high.

use std::cell::Cell;
use std::time::Instant;

use unicode_width::UnicodeWidthStr;

use super::compositor::{Component, EventResult};
use super::popup::{Anchor, draw_box, pad_x, percent_of, place};
use super::surface::Surface;
use crate::config::options::ShellPopup;
use crate::core::rect::Rect;
use crate::editor::Editor;
use crate::input::key::{KeyCode, KeyEvent, Mods};
use crate::job::Job;

/// The most lines that the popup keeps. A command that writes more is
/// stopped.
pub const MAX_LINES: usize = 10_000;

/// A message from the worker of the command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Chunk {
    /// One line of output, stdout and stderr in the order of writing.
    Line(String),
    /// The command ended. `code` is its exit code, `None` if a signal
    /// ended it or it did not start. `truncated` is true if the command
    /// wrote more than `MAX_LINES` lines and was stopped.
    Done {
        /// The exit code.
        code: Option<i32>,
        /// True if the output was cut.
        truncated: bool,
    },
}

/// What the command does now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Running,
    Exited { code: Option<i32>, truncated: bool },
}

/// The `:sh` output popup.
#[derive(Debug)]
pub struct ShellOutput {
    command: String,
    job: Job<Chunk>,
    lines: Vec<String>,
    state: State,
    /// How many lines the view is above the end. 0 follows the output.
    back: usize,
    /// The rows of the last frame, for the size of a page. 0 if the screen
    /// has room only for the border.
    rows: Cell<usize>,
}

impl ShellOutput {
    /// A popup for `command`, whose lines come from `job`.
    pub fn new(command: &str, job: Job<Chunk>) -> Self {
        Self {
            command: command.to_string(),
            job,
            lines: Vec::new(),
            state: State::Running,
            back: 0,
            rows: Cell::new(1),
        }
    }

    /// The title: the state, then the command, so that a long command is
    /// cut at its end.
    fn title(&self) -> String {
        let state = match self.state {
            State::Running => "running".to_string(),
            State::Exited { code: Some(c), .. } => format!("exit {c}"),
            State::Exited { code: None, .. } => "stopped".to_string(),
        };
        let cut = match self.state {
            State::Exited {
                truncated: true, ..
            } => " · truncated",
            _ => "",
        };
        format!("{state}{cut} · {}", self.command)
    }

    /// The most that the view can be above the end.
    fn max_back(&self) -> usize {
        self.lines.len().saturating_sub(self.rows.get())
    }

    fn scroll_up(&mut self, n: usize) {
        self.back = (self.back + n).min(self.max_back());
    }

    fn scroll_down(&mut self, n: usize) {
        self.back = self.back.saturating_sub(n);
    }
}

/// `line` without control chars and escape sequences. A tab becomes
/// four spaces, because `Surface::set_str` needs plain text.
fn clean(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\x1b' if chars.peek() == Some(&'[') => {
                chars.next();
                for n in chars.by_ref() {
                    if ('@'..='~').contains(&n) {
                        break;
                    }
                }
            }
            '\t' => out.push_str("    "),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

impl Component for ShellOutput {
    fn render(&self, screen: Rect, surface: &mut Surface, editor: &Editor) {
        let theme = &editor.config.theme;
        let placement = editor.config.options.shell_popup;
        let (anchor, max_w, max_h) = match placement {
            ShellPopup::Center => (
                Anchor::Center,
                percent_of(screen.w, 90),
                percent_of(screen.h, 75),
            ),
            ShellPopup::AboveCmdline => (Anchor::AboveCmdline, screen.w, screen.h / 3),
        };
        let title = self.title();
        let widest = self.lines.iter().map(|l| l.width()).max().unwrap_or(0);
        let wanted_w = match placement {
            ShellPopup::Center => widest.max(title.width() + 2).max(30) + 4,
            ShellPopup::AboveCmdline => usize::from(max_w),
        };
        let w = u16::try_from(wanted_w).unwrap_or(u16::MAX).min(max_w);
        let wanted_h = self.lines.len().max(1) + 2;
        let h = u16::try_from(wanted_h)
            .unwrap_or(u16::MAX)
            .min(max_h.max(3));
        let rect = place(anchor, w, h, screen);
        let inner = draw_box(surface, rect, &title, theme.popup_border, theme.popup);
        let padded = pad_x(inner, 1);
        let rows = usize::from(padded.h);
        self.rows.set(rows);
        let end = self
            .lines
            .len()
            .saturating_sub(self.back.min(self.max_back()));
        let start = end.saturating_sub(rows);
        for (i, line) in self.lines[start..end].iter().enumerate() {
            let y = padded.y + u16::try_from(i).unwrap_or(0);
            surface.set_str(padded.x, y, line, theme.popup, padded.right());
        }
    }

    fn handle_key(&mut self, key: KeyEvent, _editor: &mut Editor) -> EventResult {
        let page = self.rows.get().max(2);
        let ctrl = key.mods == Mods::CTRL;
        match (key.code, ctrl) {
            (KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q'), false)
            | (KeyCode::Char('c'), true) => {
                return EventResult::Close { pass_on: false };
            }
            (KeyCode::Char('k') | KeyCode::Up, false) => self.scroll_up(1),
            (KeyCode::Char('j') | KeyCode::Down, false) => self.scroll_down(1),
            (KeyCode::Char('u'), true) | (KeyCode::PageUp, _) => self.scroll_up(page / 2),
            (KeyCode::Char('d'), true) | (KeyCode::PageDown, _) => self.scroll_down(page / 2),
            (KeyCode::Char('g') | KeyCode::Home, false) => self.back = self.max_back(),
            (KeyCode::Char('G') | KeyCode::End, false) => self.back = 0,
            _ => {}
        }
        EventResult::Consumed
    }

    fn name(&self) -> &'static str {
        "shell-output"
    }

    fn poll(&mut self, _now: Instant) {
        let done = self.job.is_done();
        for chunk in self.job.take() {
            match chunk {
                Chunk::Line(line) => {
                    self.lines.push(clean(&line));
                    // Keep the view still while the user reads old lines.
                    if self.back > 0 {
                        self.back += 1;
                    }
                }
                Chunk::Done { code, truncated } => self.state = State::Exited { code, truncated },
            }
        }
        if done && self.state == State::Running {
            self.state = State::Exited {
                code: None,
                truncated: false,
            };
        }
    }

    fn is_loading(&self) -> bool {
        self.state == State::Running
    }
}

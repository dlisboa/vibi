//! Ex commands that need the app: `:normal`, `:g`, and the `c` flag of `:s`.
//!
//! An ex command changes only the `Editor`. `:normal` must send keys, and
//! `:g` must run other ex commands, so they push an `ExRequest`.
//! `App::run_ex` runs the ex command, then each request:
//!
//! - `Normal`: send the keys on each line of the range (or at the cursor),
//!   then end any unfinished mode as `<Esc>` would.
//! - `Shell`: run `:!cmd` with the real terminal.
//! - `ShellPopup`: run `:sh cmd` in a job and open its output popup.
//! - `Global`: for each position in `Document::tracked` (mapped through
//!   every edit), put the cursor on its line and run the command. The
//!   whole `:g` is one undo step.
//!
//! `:s///c` leaves a `ConfirmState`; `confirm_key` answers it.

use super::App;
use crate::commands::ex::substitute;
use crate::commands::visual;
use crate::core::cursor::Cursor;
use crate::core::position::last_line;
use crate::editor::ExRequest;
use crate::editor::mode::Mode;
use crate::input::key::{KeyCode, KeyEvent};
use crate::input::notation::parse_keys;
use crate::input::pending::Pending;
use crate::term::backend::Backend;
use crate::ui::shell_output::ShellOutput;

impl<B: Backend> App<B> {
    /// Run one ex command line, then the requests it made.
    pub(super) fn run_ex(&mut self, line: &str) {
        crate::commands::ex::execute(&mut self.editor, line);
        self.drain_ex_requests();
    }

    /// Run each queued `ExRequest` from ex commands or normal commands.
    pub(super) fn drain_ex_requests(&mut self) {
        for request in std::mem::take(&mut self.editor.ex_requests) {
            match request {
                ExRequest::Normal { lines, keys } => self.run_normal(lines, &keys),
                ExRequest::Global { command } => self.run_global(&command),
                ExRequest::Shell { command } => self.run_shell(&command),
                ExRequest::ShellPopup { command } => self.run_shell_popup(&command),
                ExRequest::Lsp(action) => self.run_lsp_action(action),
                ExRequest::FormatAndSave { path, quit } => self.run_format_and_save(path, quit),
            }
        }
    }

    fn run_normal(&mut self, lines: Option<(usize, usize)>, keys: &str) {
        let Ok(keys) = parse_keys(keys) else {
            return self.editor.set_error("E474: Invalid argument");
        };
        let Some((first, last)) = lines else {
            return self.feed_keys(&keys);
        };
        for line in first..=last {
            if line > last_line(&self.editor.current().1.text) {
                break;
            }
            self.cursor_to_line(line);
            self.feed_keys(&keys);
        }
    }

    fn run_global(&mut self, command: &str) {
        let (view, doc) = self.editor.current_mut();
        doc.history.begin_step(&view.cursors);
        let count = doc.tracked.len();
        for i in 0..count {
            let Some(pos) = self.editor.current().1.tracked.get(i).copied() else {
                break;
            };
            let text = &self.editor.current().1.text;
            self.cursor_to_line(text.char_to_line(pos.min(text.len_chars())));
            if !command.is_empty() {
                self.run_ex(command);
            }
        }
        let (view, doc) = self.editor.current_mut();
        doc.tracked.clear();
        doc.history.end_step(&view.cursors);
    }

    /// `:!cmd` in the real terminal: suspend the editor, run the command
    /// with the terminal, wait for `<CR>`, then resume and redraw.
    fn run_shell(&mut self, command: &str) {
        crate::event::pause_input(true);
        let _ = self.backend.suspend();
        let status = std::process::Command::new(crate::commands::ex::shell::shell_program())
            .arg("-c")
            .arg(command)
            .status();
        wait_for_enter();
        let _ = self.backend.resume();
        crate::event::pause_input(false);
        self.prev = crate::ui::surface::Surface::new(crate::core::rect::Rect::default());
        if let Err(e) = status {
            self.editor
                .set_error(format!("E282: Cannot run the shell: {e}"));
        }
    }

    /// `:sh cmd`: run the command in the project root of the focused
    /// document, in a background job, and show its output in a popup. A
    /// popup that is open is closed, and its command stops.
    fn run_shell_popup(&mut self, command: &str) {
        let cwd = self.editor.project_root();
        let job = super::shell_job::shell_job(command, &cwd, self.waker());
        self.layers.remove("shell-output");
        self.layers.push(Box::new(ShellOutput::new(command, job)));
    }

    fn cursor_to_line(&mut self, line: usize) {
        let (view, doc) = self.editor.current_mut();
        *view.cursors.primary_mut() =
            Cursor::at(doc.text.line_to_char(line.min(last_line(&doc.text))));
    }

    /// Send keys as if typed, then end an unfinished mode or command.
    fn feed_keys(&mut self, keys: &[KeyEvent]) {
        for &key in keys {
            self.handle_key(key);
        }
        match self.editor.mode {
            Mode::Insert | Mode::Replace => {
                self.handle_key(KeyEvent::new(KeyCode::Esc, crate::input::key::Mods::NONE));
            }
            Mode::Visual(_) => visual::exit(&mut self.editor),
            Mode::Command => self.editor.mode = Mode::Normal,
            Mode::Normal => {}
        }
        self.pending = Pending::default();
    }

    /// A key while `:s///c` asks about a match.
    pub(super) fn confirm_key(&mut self, key: KeyEvent) {
        let Some(state) = self.editor.confirm.as_mut() else {
            return;
        };
        let answer = if key.code == KeyCode::Esc {
            Some('q')
        } else {
            key.plain_char()
        };
        let finish = match answer {
            Some('y') => {
                state.accepted[state.index] = true;
                state.index += 1;
                state.index >= state.edits.len()
            }
            Some('n') => {
                state.index += 1;
                state.index >= state.edits.len()
            }
            Some('a') => {
                state.accepted[state.index..].fill(true);
                true
            }
            Some('l') => {
                state.accepted[state.index] = true;
                true
            }
            Some('q') => true,
            _ => false,
        };
        if finish {
            self.finish_confirm();
        } else {
            substitute::show_confirm(&mut self.editor);
        }
    }

    fn finish_confirm(&mut self) {
        let Some(state) = self.editor.confirm.take() else {
            return;
        };
        self.editor.message = None;
        let edits: Vec<_> = state
            .edits
            .into_iter()
            .zip(state.accepted)
            .filter_map(|(e, ok)| ok.then_some(e))
            .collect();
        let text = &self.editor.current().1.text;
        let mut lines: Vec<usize> = edits.iter().map(|e| text.char_to_line(e.start)).collect();
        lines.dedup();
        substitute::apply(&mut self.editor, edits, lines.len());
    }
}

/// Print the vi prompt and read stdin until `<CR>`, `<Esc>` or space.
fn wait_for_enter() {
    use std::io::Write;
    print!("\r\nPress ENTER to continue");
    let _ = std::io::stdout().flush();
    let mut buf = [0u8; 1];
    while crate::term::sys::read_fd(0, &mut buf).is_ok_and(|n| n == 1) {
        if matches!(buf[0], b'\r' | b'\n' | 0x1b | b' ') {
            break;
        }
    }
}

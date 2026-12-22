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
//! - `Suspend`: suspend vibi to the parent shell with `SIGTSTP`.
//! - `Global`: for each position in `Document::tracked` (mapped through
//!   every edit), put the cursor on its line and run the command. The
//!   whole `:g` is one undo step.
//!
//! `:s///c` leaves a `ConfirmState`; `confirm_key` answers it.

use super::App;
use super::grammar_job::{self, GrammarEvent};
use crate::commands::ex::substitute;
use crate::commands::visual;
use crate::core::cursor::Cursor;
use crate::core::position::last_line;
use crate::editor::mode::Mode;
use crate::editor::{ExRequest, GrammarAction};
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

    /// Run each pending `ExRequest` pushed by a command or ex command.
    pub(super) fn drain_ex_requests(&mut self) {
        for request in std::mem::take(&mut self.editor.ex_requests) {
            match request {
                ExRequest::Normal { lines, keys } => self.run_normal(lines, &keys),
                ExRequest::Global { command } => self.run_global(&command),
                ExRequest::Shell { command } => self.run_shell(&command),
                ExRequest::ShellPopup { command } => self.run_shell_popup(&command),
                ExRequest::Lsp(action) => self.run_lsp_action(action),
                ExRequest::Suspend => self.run_suspend(),
                ExRequest::Grammar(action) => self.run_grammar_action(action),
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
        self.backend.refresh_size();
        crate::event::pause_input(false);
        self.prev = crate::ui::surface::Surface::new(crate::core::rect::Rect::default());
        if let Err(e) = status {
            self.editor
                .set_error(format!("E282: Cannot run the shell: {e}"));
        }
    }

    /// `<C-z>` and `:suspend`: restore the terminal, stop with `SIGTSTP`,
    /// then resume, refresh the size and force a full redraw.
    fn run_suspend(&mut self) {
        if !self.backend.interactive() {
            self.editor
                .set_info("Suspend requires an interactive terminal");
            return;
        }
        crate::event::pause_input(true);
        let _ = self.backend.suspend();
        let result = self.backend.stop_process();
        let _ = self.backend.resume();
        self.backend.refresh_size();
        crate::event::pause_input(false);
        self.prev = crate::ui::surface::Surface::new(crate::core::rect::Rect::default());
        for doc in self.editor.docs.values_mut() {
            doc.refresh_git_branch();
        }
        self.backend.request_background();
        if let Err(e) = result {
            self.editor.set_error(format!("Cannot suspend: {e}"));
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

    /// Start a background `:grammar install` job.
    fn run_grammar_action(&mut self, action: GrammarAction) {
        let GrammarAction::Install(names) = action;
        let Some(dir) = crate::syntax::loader::grammars_dir() else {
            self.editor
                .set_error("HOME is not set: no grammars directory");
            return;
        };
        self.grammar_progress = (0, 0);
        self.grammar_job = Some(grammar_job::spawn_install(names, dir, self.waker()));
    }

    /// Drain events from the running `:grammar install` job and refresh
    /// open documents as packs complete.
    pub(super) fn poll_grammar_job(&mut self) {
        let Some(job) = &self.grammar_job else {
            return;
        };
        let done = job.is_done();
        let events = job.take();
        let mut last_error: Option<String> = None;
        let mut last_installed: Option<(&'static str, usize)> = None;
        for event in events {
            match event {
                GrammarEvent::Installed(report) => {
                    self.grammar_progress.0 += 1;
                    self.editor.refresh_syntax_for(report.name);
                    last_installed = Some((report.name, report.abi));
                }
                GrammarEvent::Failed { name, reason } => {
                    self.grammar_progress.1 += 1;
                    last_error = Some(format!("Failed to install {name} grammar: {reason}"));
                }
            }
        }
        if done {
            self.grammar_job = None;
            let (ok, failed) = self.grammar_progress;
            if let Some(err) = last_error {
                self.editor.set_error(err);
            } else if ok == 1
                && let Some((name, abi)) = last_installed
            {
                self.editor
                    .set_info(format!("Installed {name} grammar (ABI {abi})"));
            } else if ok > 1 && failed == 0 {
                self.editor.set_info(format!("Installed {ok} grammars"));
            }
        }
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

#[cfg(test)]
mod tests {
    use std::io;

    use crate::app::App;
    use crate::config::Config;
    use crate::core::rect::Rect;
    use crate::editor::Editor;
    use crate::editor::message::Level;
    use crate::event::Event;
    use crate::input::notation::parse_keys;
    use crate::term::backend::Backend;
    use crate::ui::cursor::CursorState;
    use crate::ui::surface::Surface;

    #[derive(Debug)]
    struct FakeInteractiveBackend {
        size: (u16, u16),
        next_size: (u16, u16),
        log: Vec<&'static str>,
        last_draw_areas: Option<(Rect, Rect)>,
        fail_stop: bool,
    }

    impl FakeInteractiveBackend {
        fn new(size: (u16, u16), next_size: (u16, u16)) -> Self {
            Self {
                size,
                next_size,
                log: Vec::new(),
                last_draw_areas: None,
                fail_stop: false,
            }
        }
    }

    impl Backend for FakeInteractiveBackend {
        fn size(&self) -> (u16, u16) {
            self.size
        }

        fn draw(&mut self, frame: &Surface, prev: &Surface, _c: CursorState) -> io::Result<()> {
            self.last_draw_areas = Some((frame.area, prev.area));
            Ok(())
        }

        fn interactive(&self) -> bool {
            true
        }

        fn suspend(&mut self) -> io::Result<()> {
            self.log.push("suspend");
            Ok(())
        }

        fn stop_process(&mut self) -> io::Result<()> {
            self.log.push("stop_process");
            if self.fail_stop {
                return Err(io::Error::other("stop failed"));
            }
            Ok(())
        }

        fn resume(&mut self) -> io::Result<()> {
            self.log.push("resume");
            Ok(())
        }

        fn refresh_size(&mut self) {
            self.log.push("refresh_size");
            self.size = self.next_size;
        }

        fn request_background(&mut self) {
            self.log.push("request_background");
        }
    }

    #[test]
    fn suspend_interactive_runs_lifecycle_refreshes_size_and_redraws() {
        let editor = Editor::with_text(Config::default(), "hello\n");
        let backend = FakeInteractiveBackend::new((40, 10), (30, 6));
        let mut app = App::new(editor, backend);
        app.render().expect("first frame");
        for key in parse_keys("<C-z>").expect("keys") {
            app.handle_event(Event::Key(key));
        }
        assert_eq!(
            app.backend().log,
            vec![
                "suspend",
                "stop_process",
                "resume",
                "refresh_size",
                "request_background",
            ]
        );
        app.render().expect("redraw after resume");
        assert_eq!(
            app.backend().last_draw_areas,
            Some((Rect::new(0, 0, 30, 6), Rect::default()))
        );
        assert!(app.editor.message.is_none());
    }

    #[test]
    fn suspend_stop_error_still_resumes_and_reports_error() {
        let editor = Editor::with_text(Config::default(), "hello\n");
        let mut backend = FakeInteractiveBackend::new((40, 10), (40, 10));
        backend.fail_stop = true;
        let mut app = App::new(editor, backend);
        app.render().expect("first frame");
        for key in parse_keys(":suspend<CR>").expect("keys") {
            app.handle_event(Event::Key(key));
        }
        assert_eq!(
            app.backend().log,
            vec![
                "suspend",
                "stop_process",
                "resume",
                "refresh_size",
                "request_background",
            ]
        );
        let msg = app.editor.message.as_ref().expect("error message");
        assert_eq!(msg.level, Level::Error);
        assert!(msg.text.contains("Cannot suspend"), "{}", msg.text);
    }
}

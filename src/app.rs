//! The app: the event loop that connects input, commands and rendering.
//!
//! ```text
//!           ┌──────────── App::run ─────────────┐
//! Event ──▶ │ handle_event → Pending → execute  │ ──▶ Editor changes
//!           │ render: prepare_frame → ui::render │ ──▶ Backend::draw
//!           └────────────────────────────────────┘
//! ```
//!
//! `handle_event` and `render` are public, so the headless harness drives
//! the same code as the terminal. `docs/keypress-lifecycle.md` follows one
//! key through all of it.

mod ex_requests;
pub mod file_list;
pub mod grammar_job;
pub mod lsp;
mod lsp_edits;
mod lsp_features;
mod lsp_inlay;
pub mod mouse;
mod pickers;
mod repeat;
pub mod shell_job;
mod which_key;

use std::io::{self, Write};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use crate::clock::Clock;
use crate::commands::{self, Operator, cmdline, insert, replace, search, surround, visual};
use crate::core::cursor::Cursors;
use crate::core::rect::Rect;
use crate::editor::Editor;
use crate::editor::lsp_state::LspRequest;
use crate::editor::mode::Mode;
use crate::event::{Event, spawn_input_thread};
use crate::input::key::{KeyCode, KeyEvent};
use crate::input::keymap::{Action, Lookup};
use crate::input::notation::parse_keys;
use crate::input::pending::{Pending, Resolution, Resolved, Step};
use crate::term::backend::{Backend, TerminalBackend, TestBackend};
use crate::term::escape::{
    ENABLE_BRACKETED_PASTE, ENABLE_FOCUS_EVENTS, ENABLE_KEY_REPORTING, ENABLE_SCHEME_EVENTS,
    ENTER_ALT_SCREEN,
};
use crate::term::raw::{self, RawMode};
use crate::term::sys;
use crate::ui::compositor::Compositor;
use crate::ui::render::render;
use crate::ui::surface::Surface;

/// The editor, a backend and the state between keys.
#[derive(Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent flags of the key state machine"
)]
pub struct App<B: Backend> {
    /// The editor state.
    pub editor: Editor,
    backend: B,
    pending: Pending,
    prev: Surface,
    /// The operator and count that wait for a search typed in the command
    /// line (`d/foo<CR>`, `3/foo<CR>`).
    search_wait: (Option<Operator>, Option<usize>),
    /// The last change, for `.`.
    last_change: Option<repeat::Repeat>,
    /// A change whose insert session is still open.
    change_in_progress: Option<repeat::Repeat>,
    /// True while `.` replays a change: then nothing is recorded.
    replaying: bool,
    /// The last register played with `@`, for `@@`.
    last_macro: Option<char>,
    /// How many macros are playing now (a macro can call a macro).
    macro_depth: usize,
    /// `<C-r>` in insert mode: the next key names a register to insert.
    insert_register: bool,
    /// `<C-o>` in insert mode: run one normal command, then insert again.
    one_normal_command: bool,
    /// For incremental search: the cursors, top line and left column
    /// before `/` or `?`, restored on `<Esc>`.
    search_origin: Option<(Cursors, usize, usize)>,
    /// The layers over the editor view (popups).
    pub layers: Compositor,
    /// The clock for timers. Tests use a fake clock.
    pub clock: Clock,
    /// When the pending keys started to wait, for the which-key delay.
    pending_since: Option<std::time::Instant>,
    /// Where a mouse drag started (`app::mouse`).
    drag_start: Option<mouse::DragStart>,
    /// The value of `Options::mouse` that the backend has now.
    mouse_applied: bool,
    /// When the spinner of the language servers showed its current frame.
    spinner_since: std::time::Instant,
    /// The LSP client, if enabled (`enable_lsp`).
    pub lsp: Option<lsp::LspState>,
    /// The language server set-up that `run` does after the first frame.
    deferred_lsp: Option<lsp::DeferredLsp>,
    /// The cursor cell of the last frame, where popups open.
    last_cursor: Option<(u16, u16)>,
    /// `<C-x>` in insert mode: the next key picks a completion.
    insert_ctrl_x: bool,
    /// The event channel, for the worker threads of the pickers. Without
    /// it (the harness, `--headless`), `settle` polls the jobs.
    events: Option<Sender<Event>>,
    /// Lists the files for the file picker. Tests put a fake here.
    pub file_lister: file_list::FileLister,
    /// Running `:grammar install` worker, if any.
    grammar_job: Option<crate::job::Job<grammar_job::GrammarEvent>>,
    /// Counts `(installed, failed)` for the active `:grammar install` batch.
    grammar_progress: (usize, usize),
}

impl<B: Backend> App<B> {
    /// An app that draws `editor` on `backend`.
    pub fn new(mut editor: Editor, backend: B) -> Self {
        let editor_mouse = editor.config.options.mouse;
        editor.shell_interactive = backend.interactive();
        Self {
            editor,
            backend,
            pending: Pending::default(),
            prev: Surface::new(Rect::default()),
            search_wait: (None, None),
            last_change: None,
            change_in_progress: None,
            replaying: false,
            last_macro: None,
            macro_depth: 0,
            insert_register: false,
            one_normal_command: false,
            search_origin: None,
            layers: Compositor::default(),
            clock: Clock::System,
            pending_since: None,
            drag_start: None,
            mouse_applied: editor_mouse,
            spinner_since: std::time::Instant::now(),
            lsp: None,
            deferred_lsp: None,
            last_cursor: None,
            insert_ctrl_x: false,
            events: None,
            file_lister: file_list::FileLister::default(),
            grammar_job: None,
            grammar_progress: (0, 0),
        }
    }

    /// Give the app the event channel. The worker threads of the pickers
    /// send `Event::Job` on it.
    pub fn set_event_sender(&mut self, events: Sender<Event>) {
        self.events = Some(events);
    }

    /// Wait until no layer has a background job that runs, and run each
    /// layer deadline (the debounce of live grep) on the way. A fake clock
    /// moves to each deadline; the system clock sleeps. Return false if
    /// the jobs still run after `timeout` of real time.
    pub fn settle(&mut self, timeout: Duration) -> bool {
        let end = Instant::now() + timeout;
        loop {
            self.poll_grammar_job();
            self.layers.poll(self.clock.now());
            if let Some(at) = self.layers.deadline() {
                self.clock.wait_until(at);
                continue;
            }
            if !self.layers.is_loading() && self.grammar_job.is_none() {
                return true;
            }
            if Instant::now() >= end {
                return false;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// The backend. Tests read the screen from it.
    pub fn backend(&self) -> &B {
        &self.backend
    }

    /// The backend, mutable. The terminal backend refreshes its size.
    pub fn backend_mut(&mut self) -> &mut B {
        &mut self.backend
    }

    /// Handle one event.
    pub fn handle_event(&mut self, event: Event) {
        self.dispatch(event);
        self.drain_ex_requests();
        let mouse = self.editor.config.options.mouse;
        if mouse != self.mouse_applied {
            self.mouse_applied = mouse;
            self.backend.set_mouse(mouse);
        }
        self.handle_picker_request();
        if self.editor.show_start_screen {
            let doc = self.editor.current().1;
            if doc.text.len_chars() > 0
                || doc.path.is_some()
                || doc.is_modified()
                || self.editor.views.len() > 1
                || matches!(
                    self.editor.mode,
                    Mode::Insert | Mode::Replace | Mode::Visual(_)
                )
            {
                self.editor.show_start_screen = false;
            }
        }
        self.editor.sync_views();
        self.editor.stamp_history(self.clock.now());
        self.sync_lsp();
        self.layers.prune(&self.editor);
        self.layers.poll(self.clock.now());
        self.poll_grammar_job();
    }

    fn dispatch(&mut self, event: Event) {
        match event {
            Event::Key(key) => self.handle_key(key),
            Event::Paste(text) if self.editor.mode != Mode::Command => {
                if self.editor.check_modifiable() {
                    insert::paste_text(&mut self.editor, &text);
                }
            }
            Event::Lsp(id, event) => self.on_lsp_event(id, event),
            Event::Focus(true) => {
                for doc in self.editor.docs.values_mut() {
                    doc.refresh_git_branch();
                }
                self.backend.request_background();
            }
            Event::Mouse(m) => self.on_mouse(m),
            Event::SchemeChanged => self.backend.request_background(),
            Event::Background(rgb) => self.on_background(rgb),
            // `handle_event` polls the layers after each event.
            Event::Paste(_) | Event::Resize | Event::Focus(false) | Event::Job => {}
        }
    }

    /// The terminal sent its background color. Build the theme again, so
    /// that the shades (cursor line, status line) follow a change of the
    /// terminal's color scheme. The frame diff then redraws the cells.
    fn on_background(&mut self, rgb: crate::ui::theme::Rgb) {
        let choice = self.editor.config.options.theme;
        self.editor.config.theme = crate::config::themes::resolve(
            &choice,
            Some(rgb),
            crate::term::probe::appearance_is_dark,
        );
    }

    fn handle_key(&mut self, key: KeyEvent) {
        if self.record_key(key) {
            return;
        }
        if self.editor.confirm.is_some() {
            return self.confirm_key(key);
        }
        if self.end_unmodifiable_insert() {
            return;
        }
        if !self.layers.is_empty() && self.layers.handle_key(key, &mut self.editor) {
            return;
        }
        if self
            .editor
            .message
            .as_ref()
            .is_some_and(|m| m.text.contains('\n'))
        {
            self.editor.message = None;
            if key != KeyEvent::char(':') {
                return;
            }
        }
        match self.editor.mode {
            Mode::Normal | Mode::Visual(_) => self.normal_key(key),
            Mode::Insert => self.insert_key(key),
            Mode::Replace => self.replace_key(key),
            Mode::Command => self.command_key(key),
        }
    }

    /// End insert or replace mode in a buffer that is not modifiable, and
    /// return true. A jump after `<C-o>` (a picker, `gd`) can show such a
    /// buffer while the mode is still insert. The key is dropped.
    fn end_unmodifiable_insert(&mut self) -> bool {
        if !matches!(self.editor.mode, Mode::Insert | Mode::Replace)
            || self.editor.current().1.modifiable
        {
            return false;
        }
        self.editor.exit_insert();
        self.finish_change();
        self.editor.check_modifiable();
        true
    }

    /// A key in normal mode goes through the pending-key machine.
    fn normal_key(&mut self, key: KeyEvent) {
        let visual = matches!(self.editor.mode, Mode::Visual(_));
        let step = self.pending.push(key, &self.editor.config.keys, visual);
        self.pending_since = (step == Step::Wait).then(|| self.clock.now());
        if let Step::Run(resolved) = step {
            if let Resolution::Search { forward, operator } = resolved.what {
                self.open_search(forward, operator, resolved.count);
            } else {
                self.run_resolved(resolved);
            }
        }
        if step != Step::Wait && self.one_normal_command {
            self.end_one_normal_command();
        }
    }

    /// The command of `<C-o>` ran. Go back to insert mode. A command that
    /// started insert or replace mode itself (`o`, `cw`) ends the `<C-o>`
    /// too: else the next normal command starts insert mode again. In
    /// visual mode, wait for the end of the visual command.
    fn end_one_normal_command(&mut self) {
        match self.editor.mode {
            Mode::Normal => {
                self.one_normal_command = false;
                // The command can show a buffer that is not modifiable.
                if self.editor.current().1.modifiable {
                    self.editor.mode = Mode::Insert;
                }
            }
            Mode::Insert | Mode::Replace => self.one_normal_command = false,
            Mode::Visual(_) | Mode::Command => {}
        }
    }

    /// `/` or `?`: open the command line and remember the view, for the
    /// incremental search and for `<Esc>`.
    fn open_search(&mut self, forward: bool, operator: Option<Operator>, count: Option<usize>) {
        if matches!(self.editor.mode, Mode::Visual(_)) {
            visual::exit(&mut self.editor);
        }
        self.search_wait = (operator, count);
        let (view, _) = self.editor.current();
        self.search_origin = Some((view.cursors.clone(), view.top_line, view.left_col));
        cmdline::open(&mut self.editor, if forward { '/' } else { '?' });
    }

    /// Put back the cursors and the scroll position from before `/`.
    fn restore_search_origin(&mut self) {
        self.editor.search_preview = None;
        if let Some((cursors, top, left)) = self.search_origin.take() {
            let (view, _) = self.editor.current_mut();
            view.cursors = cursors;
            view.top_line = top;
            view.left_col = left;
        }
    }

    /// A key in replace mode: overwrite, `<BS>`, or `<Esc>`.
    fn replace_key(&mut self, key: KeyEvent) {
        self.record_insert_key(key);
        match key.code {
            KeyCode::Esc => {
                self.editor.exit_insert();
                self.finish_change();
            }
            KeyCode::Backspace => replace::backspace(&mut self.editor),
            _ => {
                if let Some(c) = key.plain_char() {
                    replace::type_char(&mut self.editor, c);
                }
            }
        }
    }

    /// A key in insert mode: a bound command, `<Esc>`, or a char to type.
    fn insert_key(&mut self, key: KeyEvent) {
        self.record_insert_key(key);
        if self.insert_prefix_key(key) {
            return;
        }
        if key.code == KeyCode::Esc {
            let collapse = insert::finish_insert(&mut self.editor);
            self.editor.exit_insert();
            if collapse {
                self.editor.current_mut().0.cursors.collapse_to_primary();
            }
            self.finish_change();
            return;
        }
        if let Lookup::Found(Action::Command(command)) =
            self.editor.config.keys.insert.lookup(&[key])
        {
            let what = Resolution::Command(command);
            let resolved = Resolved {
                count: None,
                register: None,
                char_arg: None,
                char_arg2: None,
                what,
            };
            commands::execute(&mut self.editor, resolved);
        } else if let Some(c) = key.plain_char() {
            insert::type_char(&mut self.editor, c);
            self.auto_complete(c);
        }
    }

    /// The insert keys that wait for the next key (`<C-r>{reg}`,
    /// `<C-x><C-o>`) or leave insert mode for one command (`<C-o>`), and
    /// the key after them. Return true if `key` was one of them.
    fn insert_prefix_key(&mut self, key: KeyEvent) -> bool {
        let ctrl = |c| KeyEvent::new(KeyCode::Char(c), crate::input::key::Mods::CTRL);
        if std::mem::take(&mut self.insert_register) {
            let text = key
                .plain_char()
                .and_then(|c| self.editor.registers.get(Some(c)));
            if let Some(yank) = text {
                insert::insert_text(&mut self.editor, &yank.text);
            }
        } else if std::mem::take(&mut self.insert_ctrl_x) {
            if key == ctrl('o') {
                self.editor.lsp_request(LspRequest::Completion);
            }
        } else if key == ctrl('r') {
            self.insert_register = true;
        } else if key == ctrl('x') {
            self.insert_ctrl_x = true;
        } else if key == ctrl('o') {
            self.one_normal_command = true;
            self.editor.mode = Mode::Normal;
        } else {
            return false;
        }
        true
    }

    /// A key in command-line mode edits the line, or runs it on `<CR>`.
    fn command_key(&mut self, key: KeyEvent) {
        match cmdline::handle_key(&mut self.editor, key) {
            cmdline::Outcome::Continue => {
                let line = &self.editor.cmdline;
                let (prefix, text) = (line.prefix, line.text.clone());
                if let (Some((cursors, _, _)), '/' | '?') = (&self.search_origin, prefix) {
                    let origin = cursors.primary().pos;
                    search::preview(&mut self.editor, &text, prefix == '/', origin);
                } else if prefix == ':' {
                    let view = self.editor.current().0;
                    let top = view.top_line;
                    let h = usize::from(view.text_area().h).max(1);
                    self.editor.sub_preview =
                        commands::ex::substitute::preview_edits(&self.editor, &text, top..top + h);
                }
            }
            cmdline::Outcome::Cancel => {
                self.editor.mode = Mode::Normal;
                self.editor.sub_preview.clear();
                self.editor.surround_request = None;
                self.search_wait = (None, None);
                self.restore_search_origin();
            }
            cmdline::Outcome::Submit(prefix, text) => {
                self.editor.mode = Mode::Normal;
                self.editor.sub_preview.clear();
                self.restore_search_origin();
                let (operator, count) = std::mem::take(&mut self.search_wait);
                match prefix {
                    '/' | '?' => {
                        search::submit(&mut self.editor, &text, prefix == '/', operator, count);
                    }
                    '<' => surround::submit_tag(&mut self.editor, &text),
                    'r' => self.editor.lsp_request(LspRequest::Rename(text)),
                    _ => {
                        self.editor.registers.last_cmdline.clone_from(&text);
                        self.run_ex(&text);
                    }
                }
            }
        }
    }

    /// Draw one frame: lay out, render, and send the diff to the backend.
    ///
    /// # Errors
    ///
    /// Returns the error of the backend write.
    pub fn render(&mut self) -> io::Result<()> {
        let (w, h) = self.backend.size();
        self.editor.prepare_frame(w, h);
        self.sync_inlay_hints();
        let mut frame = Surface::new(Rect::new(0, 0, w, h));
        let cursor = render(&self.editor, &mut frame);
        self.last_cursor = cursor.pos;
        self.layers.render(frame.area, &mut frame, &self.editor);
        self.backend.draw(&frame, &self.prev, cursor)?;
        self.prev = frame;
        Ok(())
    }

    /// Run until `should_quit`: receive events, handle each one, draw one
    /// frame for each batch of queued events.
    ///
    /// # Errors
    ///
    /// Returns a backend write error.
    ///
    /// # Panics
    ///
    /// Panics after the first frame if `VIBI_DEBUG_PANIC` is set. The panic
    /// test uses this to check the terminal restore.
    pub fn run(
        &mut self,
        events: &Receiver<Event>,
        mut on_resize: impl FnMut(&mut B),
    ) -> io::Result<()> {
        self.render()?;
        if crate::startup::is_on() {
            let highlighted = self.editor.current().1.syntax.is_some();
            crate::startup::ready(if highlighted {
                "ready: first frame drawn with syntax colors, taking keys"
            } else {
                "ready: first frame drawn, taking keys"
            });
        }
        crate::startup::write();
        // Start the language server only now: the editor takes keys first.
        if let Some(lsp::DeferredLsp(config, spawner, events)) = self.deferred_lsp.take() {
            self.enable_lsp(config, spawner, events);
            crate::startup::mark("lsp: enabled after the first frame");
            self.render()?;
        }
        assert!(
            std::env::var_os("VIBI_DEBUG_PANIC").is_none(),
            "VIBI_DEBUG_PANIC is set: panic after the first frame"
        );
        loop {
            match self.next_event(events) {
                Wait::Event(first) => {
                    for event in std::iter::once(first).chain(events.try_iter()) {
                        if event == Event::Resize {
                            on_resize(&mut self.backend);
                        }
                        self.handle_event(event);
                    }
                }
                Wait::Timeout => self.tick(),
                Wait::Closed => break,
            }
            if self.editor.should_quit {
                break;
            }
            self.render()?;
        }
        Ok(())
    }
}

/// What `next_event` got.
enum Wait {
    Event(Event),
    Timeout,
    Closed,
}

impl<B: Backend> App<B> {
    /// Wait for the next event, or until the which-key deadline.
    fn next_event(&self, events: &Receiver<Event>) -> Wait {
        let Some(deadline) = self.next_deadline() else {
            return events.recv().map_or(Wait::Closed, Wait::Event);
        };
        let wait = deadline.saturating_duration_since(self.clock.now());
        match events.recv_timeout(wait) {
            Ok(event) => Wait::Event(event),
            Err(mpsc::RecvTimeoutError::Timeout) => Wait::Timeout,
            Err(mpsc::RecvTimeoutError::Disconnected) => Wait::Closed,
        }
    }
}

/// How long `run_headless` waits for the jobs of the pickers after a key.
const HEADLESS_SETTLE: Duration = Duration::from_secs(10);

/// Run `editor` in the real terminal until the user quits.
///
/// Start-up order: check for a terminal, install the panic hook, raw mode,
/// alternate screen and bracketed paste, then the input thread and the
/// loop. On the way out, `raw::restore_terminal` undoes all of it. The
/// panic hook runs the same restore, because `panic = "abort"` skips `Drop`.
///
/// # Errors
///
/// Fails if stdin or stdout is not a terminal, or if a terminal call fails.
pub fn run_in_terminal(editor: Editor) -> io::Result<()> {
    run_in_terminal_with(|| editor)
}

/// Run an editor built by `build_editor` in the real terminal until the
/// user quits. `build_editor` (file read, grammar load, query compile and
/// initial parse) runs concurrently with raw-mode setup and the terminal
/// background probe so startup overlaps I/O wait with syntax work.
///
/// # Errors
///
/// Fails if stdin or stdout is not a terminal, or if a terminal call fails.
pub fn run_in_terminal_with(build_editor: impl FnOnce() -> Editor + Send) -> io::Result<()> {
    if !sys::is_tty(0) || !sys::is_tty(1) {
        return Err(io::Error::other(
            "vibi needs a terminal on stdin and stdout",
        ));
    }
    raw::install_panic_hook();
    let raw_mode = RawMode::enable()?;
    crate::startup::mark("terminal: raw mode on");
    let (mut editor, size, background) = setup_terminal_and_editor(build_editor)?;
    let choice = editor.config.options.theme;
    editor.config.theme =
        crate::config::themes::resolve(&choice, background, crate::term::probe::appearance_is_dark);
    crate::startup::mark("theme: resolved");
    let esc_timeout = Duration::from_millis(editor.config.options.esc_timeout_ms);
    let (tx, rx) = mpsc::channel();
    let _input = spawn_input_thread(tx.clone(), esc_timeout);
    crate::startup::mark("terminal: input thread started");
    let lsp_config = editor.config.lsp.clone();
    let mut backend =
        TerminalBackend::new(io::stdout(), size).with_truecolor(crate::term::probe::truecolor());
    backend.set_mouse(editor.config.options.mouse);
    let mut app = App::new(editor, backend);
    app.set_event_sender(tx.clone());
    crate::startup::mark("app: created");
    app.defer_lsp(lsp_config, crate::lsp::client::process_spawner(), tx);
    let result = app.run(&rx, TerminalBackend::refresh_size);
    crate::startup::mark("exit");
    crate::startup::write();
    raw::restore_terminal();
    drop(raw_mode);
    result
}

/// Enter the alternate screen and probe the terminal background while
/// `build_editor` reads files and parses syntax on a scoped thread.
fn setup_terminal_and_editor(
    build_editor: impl FnOnce() -> Editor + Send,
) -> io::Result<(Editor, (u16, u16), Option<crate::ui::theme::Rgb>)> {
    std::thread::scope(|scope| {
        let handle = scope.spawn(build_editor);
        let mut out = io::stdout();
        write!(
            out,
            "{ENTER_ALT_SCREEN}{ENABLE_BRACKETED_PASTE}{ENABLE_KEY_REPORTING}{ENABLE_FOCUS_EVENTS}{ENABLE_SCHEME_EVENTS}"
        )?;
        out.flush()?;
        let size = sys::terminal_size();
        crate::startup::mark("terminal: alternate screen entered");
        let background = crate::term::probe::query_background();
        crate::startup::mark("terminal: background color probed");
        let editor = handle
            .join()
            .map_err(|_| io::Error::other("editor initialization panicked"))?;
        Ok((editor, size, background))
    })
}

/// Run `editor` without a terminal: send `keys` (Vim notation), stop
/// early on a quit command, and draw the final frame. `vibi --headless`
/// uses this. After each key, wait for the jobs of the pickers
/// (`App::settle`), so the result does not depend on their speed.
///
/// # Errors
///
/// Fails if `keys` is not valid notation.
pub fn run_headless(
    editor: Editor,
    size: (u16, u16),
    keys: &str,
) -> Result<App<TestBackend>, String> {
    let mut app = App::new(editor, TestBackend::new(size.0, size.1));
    // The first frame lays out the windows; window commands need the areas.
    app.render().map_err(|e| e.to_string())?;
    crate::startup::ready("ready: first frame drawn, taking keys");
    for key in parse_keys(keys)? {
        app.handle_event(Event::Key(key));
        if app.editor.should_quit {
            break;
        }
        app.settle(HEADLESS_SETTLE);
    }
    app.render().map_err(|e| e.to_string())?;
    Ok(app)
}

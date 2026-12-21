//! The headless harness: the real `App` with a `TestBackend`.
//!
//! ```ignore
//! let mut h = Harness::new("|hello world");
//! h.keys("w");
//! assert_eq!(h.markup(), "hello |world");
//! ```
//!
//! `keys` sends each key as an event, then draws one frame, so `screen`
//! always shows the state after the keys.

use super::markup;
use super::snapshot::assert_screen;
use crate::app::App;
use crate::config::Config;
use crate::config::lsp::LspConfig;
use crate::core::cursor::{Cursor, Cursors};
use crate::editor::Editor;
use crate::editor::mode::Mode;
use crate::event::Event;
use crate::input::notation::parse_keys;
use crate::lsp::client::Spawner;
use crate::term::backend::TestBackend;
use std::sync::mpsc::{self, Receiver};

/// A headless editor for tests.
#[derive(Debug)]
pub struct Harness {
    /// The app under test.
    pub app: App<TestBackend>,
    /// The event channel of the LSP client, after `with_lsp`.
    events: Option<Receiver<Event>>,
}

impl Harness {
    /// An 80 × 24 editor with the text and cursors of `markup` (see
    /// `testing::markup`). The first `|` is the primary cursor.
    pub fn new(markup: &str) -> Self {
        Self::with_size(markup, 80, 24)
    }

    /// As `new`, with a screen of `w` × `h` cells.
    ///
    /// # Panics
    ///
    /// Never: the test backend does not fail.
    pub fn with_size(markup: &str, w: u16, h: u16) -> Self {
        let (text, positions) = markup::parse(markup);
        let mut editor = Editor::with_text(Config::default(), &text);
        editor.current_mut().0.cursors = cursors_at(&positions);
        let mut app = App::new(editor, TestBackend::new(w, h));
        app.clock = crate::clock::Clock::fake();
        app.render().expect("the test backend does not fail");
        Self { app, events: None }
    }

    /// An empty editor with the LSP client on. `spawner` starts the
    /// servers, usually `FakeLsp::spawner`.
    pub fn with_lsp(spawner: Spawner) -> Self {
        Self::with_lsp_config(Config::default().lsp, spawner)
    }

    /// An empty editor with the LSP client on and a custom `LspConfig`.
    pub fn with_lsp_config(lsp_config: LspConfig, spawner: Spawner) -> Self {
        let mut h = Self::new("");
        h.app.editor.config.lsp = lsp_config.clone();
        let (tx, rx) = mpsc::channel();
        h.app.enable_lsp(lsp_config, spawner, tx);
        h.events = Some(rx);
        h
    }

    /// Handle the LSP events that wait now, then draw a frame.
    ///
    /// # Panics
    ///
    /// Never: the test backend does not fail.
    pub fn pump(&mut self) -> &mut Self {
        if let Some(events) = &self.events {
            let waiting: Vec<Event> = events.try_iter().collect();
            for event in waiting {
                self.app.handle_event(event);
            }
        }
        self.app.render().expect("the test backend does not fail");
        self
    }

    /// Handle LSP events until `done` is true, then draw a frame.
    ///
    /// # Panics
    ///
    /// Panics if `done` is still false after 5 seconds, or without
    /// `with_lsp`.
    pub fn wait_until(&mut self, done: impl Fn(&Harness) -> bool) -> &mut Self {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !done(self) {
            assert!(
                std::time::Instant::now() < deadline,
                "wait_until: timed out"
            );
            let events = self.events.as_ref().expect("wait_until needs with_lsp");
            if let Ok(event) = events.recv_timeout(std::time::Duration::from_millis(10)) {
                self.app.handle_event(event);
            }
        }
        self.app.render().expect("the test backend does not fail");
        self
    }

    /// Send the keys in `notation`, then draw a frame. After each key,
    /// wait for the background jobs of the pickers and run their
    /// deadlines (`App::settle`): the fake clock jumps over the debounce
    /// of live grep.
    ///
    /// # Panics
    ///
    /// Panics if `notation` is not valid key notation, or if a job still
    /// runs after 5 seconds.
    pub fn keys(&mut self, notation: &str) -> &mut Self {
        for key in parse_keys(notation).expect("valid key notation") {
            self.app.handle_event(Event::Key(key));
            self.settle();
        }
        self.settle();
        self.app.render().expect("the test backend does not fail");
        self
    }

    /// As `keys`, but do not wait for the jobs of the pickers. The layers
    /// still take the items that have arrived.
    ///
    /// # Panics
    ///
    /// Panics if `notation` is not valid key notation.
    pub fn keys_nowait(&mut self, notation: &str) -> &mut Self {
        for key in parse_keys(notation).expect("valid key notation") {
            self.app.handle_event(Event::Key(key));
        }
        self.app.layers.poll(self.app.clock.now());
        self.app.render().expect("the test backend does not fail");
        self
    }

    fn settle(&mut self) {
        let settled = self.app.settle(std::time::Duration::from_secs(5));
        assert!(settled, "a picker job still runs after 5 s");
    }

    /// Move the fake clock forward by `ms` milliseconds, run the timers
    /// (the which-key popup), then draw a frame.
    ///
    /// # Panics
    ///
    /// Never: the test backend does not fail.
    pub fn tick(&mut self, ms: u64) -> &mut Self {
        self.app.clock.advance(std::time::Duration::from_millis(ms));
        self.app.tick();
        self.app.render().expect("the test backend does not fail");
        self
    }

    /// The text of the focused document.
    pub fn text(&self) -> String {
        self.app.editor.current().1.text.to_string()
    }

    /// The text with a `|` at each cursor.
    pub fn markup(&self) -> String {
        let (view, doc) = self.app.editor.current();
        let positions: Vec<usize> = view.cursors.iter().map(|c| c.pos).collect();
        markup::render(&doc.text.to_string(), &positions)
    }

    /// The current mode.
    pub fn mode(&self) -> Mode {
        self.app.editor.mode
    }

    /// The text of the message line, if any.
    pub fn message(&self) -> Option<String> {
        self.app.editor.message.as_ref().map(|m| m.text.clone())
    }

    /// The last frame as text.
    pub fn screen(&self) -> String {
        self.app.backend().screen.to_text()
    }

    /// Compare the last frame with the snapshot `name`.
    #[track_caller]
    pub fn assert_screen(&self, name: &str) {
        let backend = self.app.backend();
        assert_screen(name, &backend.screen, backend.cursor);
    }
}

/// Cursors at `positions`. The first position is the primary cursor.
fn cursors_at(positions: &[usize]) -> Cursors {
    let mut cursors = Cursors::single(positions.first().copied().unwrap_or(0));
    for &pos in positions.iter().skip(1) {
        cursors.push(Cursor::at(pos));
    }
    cursors.normalize();
    cursors
}

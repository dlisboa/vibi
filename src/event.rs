//! Events for the main loop, and the input thread that produces them.
//!
//! ```text
//! input thread:  poll(stdin, timeout) → read → Decoder → Event ──┐
//!                 SIGWINCH flag ───────────────→ Event::Resize ──┤ mpsc
//!                                                                 ▼
//! main thread:                                           App::run (recv)
//! ```
//!
//! The input thread owns the `Decoder`. It waits `ESC_TIMEOUT` after a
//! lone Esc byte (see `docs/terminal.md`). Without pending bytes, it wakes
//! every `TICK` to check the resize flag, which the signal handler sets.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::input::key::KeyEvent;
use crate::lsp::client::{LspEvent, ServerId};
use crate::term::decode::{DecodedInput, Decoder};
use crate::term::sys;

/// How often the input thread checks the resize flag.
const TICK: Duration = Duration::from_millis(100);

/// Set by the `SIGWINCH` handler. The input thread clears it.
static RESIZED: AtomicBool = AtomicBool::new(false);

/// While true, the input thread does not read stdin, so that a shell
/// command started by `:!` gets the keys.
static PAUSED: AtomicBool = AtomicBool::new(false);

/// Stop (`true`) or restart (`false`) reading stdin in the input thread.
pub fn pause_input(paused: bool) {
    PAUSED.store(paused, Ordering::SeqCst);
}

/// One event for the main loop.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// A key press.
    Key(KeyEvent),
    /// Pasted text.
    Paste(String),
    /// The terminal changed its size.
    Resize,
    /// The terminal got or lost the focus.
    Focus(bool),
    /// A mouse click, drag or wheel turn.
    Mouse(crate::input::mouse::MouseEvent),
    /// The terminal may have changed its color scheme (mode 2031). The
    /// app asks for the background color again.
    SchemeChanged,
    /// The background color of the terminal, from an OSC 11 reply.
    Background(crate::ui::theme::Rgb),
    /// A message from a language server, or its exit (`lsp::client`).
    Lsp(ServerId, LspEvent),
    /// A background job of a layer (a picker, the `:sh` popup) has new
    /// items, or has ended (`job`). The app polls the layers after each
    /// event.
    Job,
}

impl From<DecodedInput> for Event {
    fn from(input: DecodedInput) -> Self {
        match input {
            DecodedInput::Key(key) => Event::Key(key),
            DecodedInput::Paste(text) => Event::Paste(text),
            DecodedInput::FocusGained => Event::Focus(true),
            DecodedInput::FocusLost => Event::Focus(false),
            DecodedInput::Mouse(m) => Event::Mouse(m),
            DecodedInput::SchemeChanged => Event::SchemeChanged,
            DecodedInput::Background(rgb) => Event::Background(rgb),
        }
    }
}

extern "C" fn on_resize(_signal: i32) {
    RESIZED.store(true, Ordering::Relaxed);
}

/// Start the input thread. It stops when the receiver is dropped or stdin
/// closes.
pub fn spawn_input_thread(tx: Sender<Event>, esc_timeout: Duration) -> JoinHandle<()> {
    sys::on_sigwinch(on_resize);
    thread::spawn(move || {
        let _ = input_loop(&tx, esc_timeout);
    })
}

fn input_loop(tx: &Sender<Event>, esc_timeout: Duration) -> Result<(), ()> {
    let mut decoder = Decoder::default();
    let mut buf = [0u8; 4096];
    loop {
        if PAUSED.load(Ordering::SeqCst) {
            thread::sleep(Duration::from_millis(20));
            continue;
        }
        let wait = if decoder.has_pending() {
            esc_timeout
        } else {
            TICK
        };
        let readable =
            sys::poll_readable(0, i32::try_from(wait.as_millis()).unwrap_or(100)).map_err(drop)?;
        if PAUSED.load(Ordering::SeqCst) {
            continue;
        }
        let inputs = if readable {
            let n = sys::read_fd(0, &mut buf).map_err(drop)?;
            if n == 0 {
                return Ok(());
            }
            decoder.feed(&buf[..n])
        } else {
            decoder.flush_pending()
        };
        for input in inputs {
            tx.send(input.into()).map_err(drop)?;
        }
        if RESIZED.swap(false, Ordering::Relaxed) {
            tx.send(Event::Resize).map_err(drop)?;
        }
    }
}

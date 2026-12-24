//! Raw mode and terminal restore, also after a panic.
//!
//! `RawMode::enable` saves the terminal settings and switches stdin to raw
//! mode. Its `Drop` restores the settings. A panic must also restore the
//! terminal, or the user's shell stays in raw mode on the alternate
//! screen. With `panic = "abort"` there is no unwinding and `Drop` does
//! not run, so `install_panic_hook` restores the terminal before the
//! panic message is printed. The hook first saves the unsaved text
//! (`editor::recovery`).

use std::io::{self, Write};
use std::sync::OnceLock;

use super::escape;
use super::sys::{self, Termios};

/// The settings from before raw mode, for the panic hook.
static ORIGINAL: OnceLock<Termios> = OnceLock::new();

/// stdin.
const STDIN: i32 = 0;

/// A guard for raw mode. Drop it to restore the terminal settings.
#[derive(Debug)]
pub struct RawMode {
    original: Termios,
}

impl RawMode {
    /// Save the terminal settings of stdin and switch to raw mode.
    ///
    /// # Errors
    ///
    /// Fails if stdin is not a terminal.
    pub fn enable() -> io::Result<RawMode> {
        let original = sys::get_termios(STDIN)?;
        let _ = ORIGINAL.set(original);
        sys::set_termios(STDIN, &sys::make_raw(&original))?;
        Ok(RawMode { original })
    }
}

impl Drop for RawMode {
    fn drop(&mut self) {
        let _ = sys::set_termios(STDIN, &self.original);
    }
}

/// The sequences that undo everything vibi changes on the screen.
fn restore_sequence() -> String {
    [
        escape::RESET_STYLE,
        escape::DISABLE_KEY_REPORTING,
        escape::DISABLE_BRACKETED_PASTE,
        escape::DISABLE_MOUSE,
        escape::DISABLE_FOCUS_EVENTS,
        escape::DISABLE_SCHEME_EVENTS,
        escape::DEFAULT_CURSOR_SHAPE,
        escape::SHOW_CURSOR,
        escape::SYNC_END,
        escape::LEAVE_ALT_SCREEN,
    ]
    .concat()
}

/// Enter the alternate screen, and turn on bracketed paste and the reports
/// that vibi reads: keys, focus and color scheme. `restore_terminal` undoes
/// this.
///
/// # Errors
///
/// Returns the error of the write.
pub fn enter_screen() -> io::Result<()> {
    let sequence = [
        escape::ENTER_ALT_SCREEN,
        escape::ENABLE_BRACKETED_PASTE,
        escape::ENABLE_KEY_REPORTING,
        escape::ENABLE_FOCUS_EVENTS,
        escape::ENABLE_SCHEME_EVENTS,
    ]
    .concat();
    let mut out = io::stdout();
    out.write_all(sequence.as_bytes())?;
    out.flush()
}

/// Restore the screen and the terminal settings. Safe to call more than
/// once. Errors are ignored: this runs on the way out.
pub fn restore_terminal() {
    let mut out = io::stdout();
    let _ = out.write_all(restore_sequence().as_bytes());
    let _ = out.flush();
    if let Some(original) = ORIGINAL.get() {
        let _ = sys::set_termios(STDIN, original);
    }
}

/// Install a panic hook. It runs `rescue`, restores the terminal, runs the
/// previous hook (which prints the panic message), then prints the text
/// that `rescue` returned.
///
/// `rescue` saves the user's text, so it runs first: a terminal that is
/// gone or blocked cannot stop it. It must not panic, because a panic in
/// the hook aborts at once.
pub fn install_panic_hook(rescue: impl Fn() -> String + Send + Sync + 'static) {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let report = rescue();
        restore_terminal();
        previous(info);
        // Not `eprint!`: it panics if stderr is closed.
        let _ = io::stderr().write_all(report.as_bytes());
    }));
}

/// Give the terminal back to the shell: restore the screen and the saved
/// settings. `resume` undoes this.
///
/// # Errors
///
/// Never in this version; the signature leaves room for a failed write.
pub fn suspend() -> io::Result<()> {
    restore_terminal();
    Ok(())
}

/// Take the terminal again after `suspend`: raw mode, the alternate screen
/// and bracketed paste.
///
/// # Errors
///
/// Returns the error of a terminal call.
pub fn resume() -> io::Result<()> {
    if let Some(original) = ORIGINAL.get() {
        sys::set_termios(STDIN, &sys::make_raw(original))?;
    }
    enter_screen()
}

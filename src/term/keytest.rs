//! `vibi --keytest`: print each decoded key, for debugging the decoder.
//!
//! Press keys to see how vibi decodes them. Press `q` to quit. Use this to
//! check what a terminal sends for Alt, arrows and paste.

use std::io::{self, Write};

use super::decode::{DecodedInput, Decoder, ESC_TIMEOUT};
use super::escape::{
    DISABLE_BRACKETED_PASTE, DISABLE_KEY_REPORTING, ENABLE_BRACKETED_PASTE, ENABLE_KEY_REPORTING,
};
use super::raw::{RawMode, install_panic_hook};
use super::sys;
use crate::input::key::KeyEvent;

/// Run the key test until `q`.
///
/// # Errors
///
/// Fails if stdin is not a terminal or a read fails.
pub fn run() -> io::Result<()> {
    if !sys::is_tty(0) {
        return Err(io::Error::other("vibi --keytest needs a terminal"));
    }
    install_panic_hook(String::new);
    let _raw = RawMode::enable()?;
    let mut out = io::stdout();
    write!(
        out,
        "{ENABLE_BRACKETED_PASTE}{ENABLE_KEY_REPORTING}Press keys to see how vibi decodes them. Press q to quit.\r\n"
    )?;
    out.flush()?;
    let result = key_loop(&mut out);
    write!(out, "{DISABLE_KEY_REPORTING}{DISABLE_BRACKETED_PASTE}")?;
    out.flush()?;
    result
}

/// Read, decode and print until `q` or the end of input.
fn key_loop(out: &mut impl Write) -> io::Result<()> {
    let mut decoder = Decoder::default();
    let esc_wait = i32::try_from(ESC_TIMEOUT.as_millis()).unwrap_or(25);
    let mut buf = [0u8; 1024];
    loop {
        let timeout = if decoder.has_pending() { esc_wait } else { -1 };
        let events = if sys::poll_readable(0, timeout)? {
            let n = sys::read_fd(0, &mut buf)?;
            if n == 0 {
                return Ok(());
            }
            decoder.feed(&buf[..n])
        } else {
            decoder.flush_pending()
        };
        for event in events {
            if event == DecodedInput::Key(KeyEvent::char('q')) {
                return Ok(());
            }
            match event {
                DecodedInput::Key(key) => write!(out, "{:<12} {key:?}\r\n", key.to_string())?,
                other => write!(out, "{other:?}\r\n")?,
            }
        }
        out.flush()?;
    }
}

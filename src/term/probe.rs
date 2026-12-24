//! Ask the terminal about itself at start-up: its background color and
//! whether it shows 24-bit color.
//!
//! The background query is OSC 11. The terminal answers in raw mode, on
//! stdin, before the input thread starts:
//!
//! ```text
//! vibi:       ESC ] 11 ; ? ESC \
//! terminal:  ESC ] 11 ; rgb:1e1e/1e1e/2e2e ESC \      (or BEL at the end)
//! ```
//!
//! A terminal that does not know OSC 11 does not answer; vibi waits
//! `TIMEOUT_MS` at most. To keep the wait short, vibi sends a Device
//! Attributes query (`ESC [ c`) after OSC 11. Every terminal answers
//! that one, so its reply ends the wait early when no OSC 11 reply comes.
//!
//! `VIBI_BACKGROUND=1e1e2e` skips the query, for a terminal that cannot
//! answer (tmux without passthrough) and for the screenshots.

use std::io::{self, Write};
use std::time::{Duration, Instant};

use super::{escape, sys};
use crate::ui::theme::Rgb;

/// The longest wait for the replies.
const TIMEOUT_MS: u64 = 150;

/// Ask the terminal for its background color. Run this in raw mode, before
/// the input thread reads stdin. `None` if the terminal does not answer.
pub fn query_background() -> Option<Rgb> {
    if let Ok(hex) = std::env::var("VIBI_BACKGROUND") {
        return parse_hex(&hex);
    }
    let mut out = io::stdout();
    out.write_all(escape::QUERY_BACKGROUND.as_bytes()).ok()?;
    out.write_all(b"\x1b[c").ok()?;
    out.flush().ok()?;
    let reply = read_reply();
    parse_background_reply(&reply)
}

/// `#1e1e2e` or `1e1e2e`.
fn parse_hex(text: &str) -> Option<Rgb> {
    let v = u32::from_str_radix(text.trim().trim_start_matches('#'), 16).ok()?;
    let [_, r, g, b] = v.to_be_bytes();
    Some((r, g, b))
}

/// Read stdin until the Device Attributes reply (`ESC [ ? … c`) or the
/// timeout.
fn read_reply() -> Vec<u8> {
    let deadline = Instant::now() + Duration::from_millis(TIMEOUT_MS);
    let mut reply = Vec::new();
    let mut buf = [0u8; 256];
    while !has_device_attributes(&reply) {
        let left = deadline.saturating_duration_since(Instant::now());
        let wait = i32::try_from(left.as_millis()).unwrap_or(0);
        if wait == 0 || !sys::poll_readable(0, wait).unwrap_or(false) {
            break;
        }
        match sys::read_fd(0, &mut buf) {
            Ok(n) if n > 0 => reply.extend_from_slice(&buf[..n]),
            _ => break,
        }
    }
    reply
}

/// True if `bytes` holds a whole Device Attributes reply.
fn has_device_attributes(bytes: &[u8]) -> bool {
    bytes
        .windows(3)
        .position(|w| w == b"\x1b[?")
        .is_some_and(|at| bytes[at..].contains(&b'c'))
}

/// The color in an OSC 11 reply, anywhere in `bytes`. Each channel has 1
/// to 4 hex digits; vibi takes the high byte.
pub fn parse_background_reply(bytes: &[u8]) -> Option<Rgb> {
    let text = String::from_utf8_lossy(bytes);
    let start = text.find("]11;rgb:")? + "]11;rgb:".len();
    let body = &text[start..];
    let end = body.find(['\x1b', '\x07']).unwrap_or(body.len());
    let mut channels = body[..end].split('/').map(channel);
    Some((channels.next()??, channels.next()??, channels.next()??))
}

/// One channel, scaled to 8 bits: `ff` → 255, `ffff` → 255, `8` → 136.
fn channel(hex: &str) -> Option<u8> {
    let digits = u32::try_from(hex.len())
        .ok()
        .filter(|n| (1..=4).contains(n))?;
    let value = u32::from_str_radix(hex, 16).ok()?;
    let max = (1u32 << (4 * digits)) - 1;
    u8::try_from(value * 255 / max).ok()
}

/// True if macOS uses the dark appearance (`defaults read -g
/// AppleInterfaceStyle` prints `Dark`).
pub fn appearance_is_dark() -> bool {
    std::process::Command::new("defaults")
        .args(["read", "-g", "AppleInterfaceStyle"])
        .output()
        .is_ok_and(|out| String::from_utf8_lossy(&out.stdout).trim() == "Dark")
}

/// True if the terminal shows 24-bit color: `COLORTERM` is `truecolor` or
/// `24bit`. Apple Terminal does not set it, and gets the 256 colors.
pub fn truecolor() -> bool {
    std::env::var("COLORTERM").is_ok_and(|v| v == "truecolor" || v == "24bit")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_attributes_end_the_wait() {
        assert!(has_device_attributes(
            b"\x1b]11;rgb:0/0/0\x1b\\\x1b[?62;22c"
        ));
        assert!(!has_device_attributes(b"\x1b]11;rgb:0/0/0\x1b\\\x1b[?62"));
    }

    #[test]
    fn channel_widths() {
        assert_eq!(channel("ff"), Some(255));
        assert_eq!(channel("8080"), Some(128));
        assert_eq!(channel("f"), Some(255));
        assert_eq!(channel("xyz"), None);
    }
}

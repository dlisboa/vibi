//! Decode stdin bytes into keys.
//!
//! The terminal sends bytes. One key can be one byte (`a`, `0x17` for
//! `<C-w>`), several bytes (UTF-8 `é`), or an escape sequence (`ESC [ 1 ; 5
//! A` for `<C-Up>`). `Decoder` keeps a buffer, because one `read` can end in
//! the middle of a key.
//!
//! A lone `ESC` byte is a problem: it can be the Esc key, or the start of
//! an Alt key or a sequence. The decoder keeps it in the buffer. If no
//! byte comes within `ESC_TIMEOUT`, the caller calls `flush_pending`, and
//! the `ESC` becomes the Esc key. `docs/terminal.md` has a timeline.
//!
//! Bracketed paste (`ESC [200~` … `ESC [201~`) gives one `Paste` with all
//! the text, so a paste is one edit and does not run as commands.

use std::time::Duration;

use crate::input::key::{KeyCode, KeyEvent, Mods};
use crate::input::mouse::MouseEvent;
use crate::ui::theme::Rgb;

/// How long to wait after a lone `ESC` before it is the Esc key.
pub const ESC_TIMEOUT: Duration = Duration::from_millis(25);

/// The end marker of a bracketed paste.
const PASTE_END: &[u8] = b"\x1b[201~";

/// The longest CSI sequence that the decoder waits for. A longer one is
/// garbage, and the decoder skips its first byte.
const MAX_CSI_LEN: usize = 32;

/// One decoded input event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecodedInput {
    /// A key press.
    Key(KeyEvent),
    /// Pasted text, with line endings converted to `\n`.
    Paste(String),
    /// The terminal window got the focus.
    FocusGained,
    /// The terminal window lost the focus.
    FocusLost,
    /// The terminal changed its color scheme (mode 2031). The new
    /// background is not known yet: the app asks for it.
    SchemeChanged,
    /// A mouse report (mode 1002 with SGR coordinates, 1006).
    Mouse(MouseEvent),
    /// The reply to an OSC 11 query: the background color.
    Background(Rgb),
}

/// Turns bytes into `DecodedInput`s. See the module doc.
#[derive(Debug, Default)]
pub struct Decoder {
    buf: Vec<u8>,
    paste: Option<Vec<u8>>,
}

/// The result of one parse attempt at the start of the buffer.
enum Parse {
    /// The buffer holds only the start of a key. Wait for more bytes.
    Incomplete,
    /// Drop this many bytes: an unknown sequence or invalid UTF-8.
    Skip(usize),
    /// One event from this many bytes.
    Got(usize, DecodedInput),
    /// The start marker of a bracketed paste, this many bytes.
    PasteStart(usize),
}

impl Decoder {
    /// Add `bytes` and return all complete events.
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<DecodedInput> {
        self.buf.extend_from_slice(bytes);
        self.drain()
    }

    /// True if the buffer holds the start of a key. The caller then waits
    /// `ESC_TIMEOUT` and calls `flush_pending` if no byte comes.
    pub fn has_pending(&self) -> bool {
        self.paste.is_none() && !self.buf.is_empty()
    }

    /// Resolve a pending `ESC` as the Esc key, and decode the bytes after
    /// it as plain keys. Drop any other incomplete bytes.
    pub fn flush_pending(&mut self) -> Vec<DecodedInput> {
        if self.paste.is_some() {
            return Vec::new();
        }
        if self.buf.first() != Some(&0x1b) {
            self.buf.clear();
            return Vec::new();
        }
        self.buf.remove(0);
        let mut out = vec![key(KeyCode::Esc, Mods::NONE)];
        out.extend(self.drain());
        out
    }

    /// Decode events from the start of the buffer until it is empty or
    /// incomplete.
    fn drain(&mut self) -> Vec<DecodedInput> {
        let mut out = Vec::new();
        loop {
            if self.paste.is_some() {
                match self.take_paste() {
                    Some(text) => out.push(DecodedInput::Paste(text)),
                    None => break,
                }
                continue;
            }
            match parse(&self.buf) {
                Parse::Incomplete => break,
                Parse::Skip(n) => drop(self.buf.drain(..n)),
                Parse::Got(n, event) => {
                    self.buf.drain(..n);
                    out.push(event);
                }
                Parse::PasteStart(n) => {
                    self.buf.drain(..n);
                    self.paste = Some(Vec::new());
                }
            }
        }
        out
    }

    /// In paste mode: move bytes to the paste buffer. Return the text when
    /// the end marker arrives. Keep the last bytes in `buf`, because they
    /// can be the start of the end marker.
    fn take_paste(&mut self) -> Option<String> {
        let paste = self
            .paste
            .as_mut()
            .expect("take_paste runs only in paste mode");
        if let Some(at) = find(&self.buf, PASTE_END) {
            paste.extend(self.buf.drain(..at));
            self.buf.drain(..PASTE_END.len());
            let bytes = self.paste.take().expect("checked above");
            return Some(normalize_paste(&bytes));
        }
        let keep = (PASTE_END.len() - 1).min(self.buf.len());
        let moved = self.buf.len() - keep;
        paste.extend(self.buf.drain(..moved));
        None
    }
}

/// Parse one event at the start of `buf`.
fn parse(buf: &[u8]) -> Parse {
    match buf.first() {
        None => Parse::Incomplete,
        Some(0x1b) => parse_escape(buf),
        Some(_) => parse_plain(buf),
    }
}

/// A control byte or a UTF-8 char.
fn parse_plain(buf: &[u8]) -> Parse {
    match buf[0] {
        b @ (0x00..=0x1f | 0x7f) => Parse::Got(1, DecodedInput::Key(control_key(b))),
        _ => parse_utf8(buf),
    }
}

/// The key for a C0 control byte or DEL.
fn control_key(b: u8) -> KeyEvent {
    let ctrl = |c: char| KeyEvent::new(KeyCode::Char(c), Mods::CTRL);
    match b {
        0x0d => KeyEvent::new(KeyCode::Enter, Mods::NONE),
        0x09 => KeyEvent::new(KeyCode::Tab, Mods::NONE),
        0x7f => KeyEvent::new(KeyCode::Backspace, Mods::NONE),
        0x00 => ctrl(' '),
        0x01..=0x1a => ctrl(char::from(b'a' + b - 1)),
        0x1c => ctrl('\\'),
        0x1d => ctrl(']'),
        0x1e => ctrl('^'),
        _ => ctrl('_'),
    }
}

/// One UTF-8 char. Invalid bytes are skipped one at a time.
fn parse_utf8(buf: &[u8]) -> Parse {
    let len = match buf[0] {
        0x00..=0x7f => 1,
        0xc0..=0xdf => 2,
        0xe0..=0xef => 3,
        0xf0..=0xf7 => 4,
        _ => return Parse::Skip(1),
    };
    if buf.len() < len {
        return Parse::Incomplete;
    }
    match std::str::from_utf8(&buf[..len])
        .ok()
        .and_then(|s| s.chars().next())
    {
        Some(c) => Parse::Got(len, DecodedInput::Key(KeyEvent::char(c))),
        None => Parse::Skip(1),
    }
}

/// A sequence that starts with `ESC`: CSI, SS3, Alt + key, or Esc + Esc.
fn parse_escape(buf: &[u8]) -> Parse {
    match buf.get(1) {
        None => Parse::Incomplete,
        Some(b'[') => parse_csi(buf),
        Some(b']') => parse_osc(buf),
        Some(b'O') => parse_ss3(buf),
        Some(0x1b) => Parse::Got(1, key(KeyCode::Esc, Mods::NONE)),
        Some(_) => match parse_plain(&buf[1..]) {
            Parse::Got(n, DecodedInput::Key(k)) => {
                Parse::Got(n + 1, key(k.code, k.mods | Mods::ALT))
            }
            Parse::Incomplete => Parse::Incomplete,
            _ => Parse::Skip(1),
        },
    }
}

/// `ESC ] 11 ; rgb:r/g/b ST`: the reply to an OSC 11 query. `ST` is `BEL`
/// or `ESC \`. Any other OSC string is dropped.
fn parse_osc(buf: &[u8]) -> Parse {
    let st = buf.iter().enumerate().skip(2).find_map(|(i, &b)| match b {
        0x07 => Some((i, i + 1)),
        0x1b if buf.get(i + 1) == Some(&b'\\') => Some((i, i + 2)),
        _ => None,
    });
    match st {
        Some((end, n)) => match crate::term::probe::parse_background_reply(&buf[..end]) {
            Some(rgb) => Parse::Got(n, DecodedInput::Background(rgb)),
            None => Parse::Skip(n),
        },
        None if buf.len() > MAX_CSI_LEN * 4 => Parse::Skip(1),
        None => Parse::Incomplete,
    }
}

/// `ESC [ < code ; x ; y M` (or `m`): an SGR mouse report. `body` is the
/// text between `<` and the final byte; `n` is the length of the report.
fn parse_mouse(body: &[u8], final_byte: u8, n: usize) -> Parse {
    let p = csi_params(body);
    let event = match p[..] {
        [code, x, y] => MouseEvent::from_sgr(code, x, y, final_byte),
        _ => None,
    };
    event.map_or(Parse::Skip(n), |e| Parse::Got(n, DecodedInput::Mouse(e)))
}

/// `ESC O x`: arrows, Home, End and F1 to F4 in application mode.
fn parse_ss3(buf: &[u8]) -> Parse {
    let Some(&b) = buf.get(2) else {
        return Parse::Incomplete;
    };
    key_or_skip(3, final_key(b), Mods::NONE)
}

/// `ESC [ params final`. See `docs/terminal.md` for the sequences.
fn parse_csi(buf: &[u8]) -> Parse {
    let Some(fin) = buf
        .iter()
        .skip(2)
        .position(|b| (0x40..=0x7e).contains(b))
        .map(|i| i + 2)
    else {
        return if buf.len() > MAX_CSI_LEN {
            Parse::Skip(1)
        } else {
            Parse::Incomplete
        };
    };
    let n = fin + 1;
    if buf[fin] == b'n' && buf[2..fin].starts_with(b"?997;") {
        return Parse::Got(n, DecodedInput::SchemeChanged);
    }
    if buf[2] == b'<' && matches!(buf[fin], b'M' | b'm') {
        return parse_mouse(&buf[3..fin], buf[fin], n);
    }
    let params = csi_params(&buf[2..fin]);
    let mods = Mods::from_xterm_param(params.get(1).copied().unwrap_or(1));
    match (buf[fin], params.first().copied()) {
        (b'~', Some(200)) => Parse::PasteStart(n),
        (b'~', Some(p)) => key_or_skip(n, tilde_key(p), mods),
        (b'u', Some(p)) => key_or_skip(n, kitty_key(p), mods),
        (b'I', None) => Parse::Got(n, DecodedInput::FocusGained),
        (b'O', None) => Parse::Got(n, DecodedInput::FocusLost),
        (b'Z', _) => Parse::Got(n, key(KeyCode::BackTab, Mods::NONE)),
        (b, _) => key_or_skip(n, final_key(b), mods),
    }
}

/// The key of a sequence of `n` bytes. A sequence with no known key is
/// skipped.
fn key_or_skip(n: usize, code: Option<KeyCode>, mods: Mods) -> Parse {
    code.map_or(Parse::Skip(n), |code| Parse::Got(n, key(code, mods)))
}

/// The numeric parameters of a CSI sequence. Kitty sub-parameters after
/// `:` are ignored. An empty or bad parameter is 0.
fn csi_params(bytes: &[u8]) -> Vec<u16> {
    if bytes.is_empty() {
        return Vec::new();
    }
    String::from_utf8_lossy(bytes)
        .split(';')
        .map(|p| p.split(':').next().unwrap_or("").parse().unwrap_or(0))
        .collect()
}

/// The key for the final byte of `CSI 1;m X` or `SS3 X`.
fn final_key(b: u8) -> Option<KeyCode> {
    Some(match b {
        b'A' => KeyCode::Up,
        b'B' => KeyCode::Down,
        b'C' => KeyCode::Right,
        b'D' => KeyCode::Left,
        b'H' => KeyCode::Home,
        b'F' => KeyCode::End,
        b'P'..=b'S' => KeyCode::F(b - b'P' + 1),
        _ => return None,
    })
}

/// The key for `CSI n ~`.
fn tilde_key(n: u16) -> Option<KeyCode> {
    Some(match n {
        1 | 7 => KeyCode::Home,
        2 => KeyCode::Insert,
        3 => KeyCode::Delete,
        4 | 8 => KeyCode::End,
        5 => KeyCode::PageUp,
        6 => KeyCode::PageDown,
        11..=15 => KeyCode::F(u8::try_from(n - 10).ok()?),
        17..=21 => KeyCode::F(u8::try_from(n - 11).ok()?),
        23 | 24 => KeyCode::F(u8::try_from(n - 12).ok()?),
        _ => return None,
    })
}

/// The key for the kitty keyboard protocol `CSI code ; mods u`.
fn kitty_key(code: u16) -> Option<KeyCode> {
    Some(match code {
        27 => KeyCode::Esc,
        13 => KeyCode::Enter,
        9 => KeyCode::Tab,
        127 => KeyCode::Backspace,
        c => KeyCode::Char(char::from_u32(u32::from(c))?),
    })
}

fn key(code: KeyCode, mods: Mods) -> DecodedInput {
    DecodedInput::Key(KeyEvent::new(code, mods))
}

/// The position of `needle` in `haystack`.
fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

/// Paste text as a `String`, with `\r\n` and `\r` converted to `\n`.
/// Terminals send `\r` for a line break in a paste.
fn normalize_paste(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes)
        .replace("\r\n", "\n")
        .replace('\r', "\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::notation::key;

    fn keys(out: Vec<DecodedInput>) -> Vec<String> {
        out.into_iter()
            .map(|d| match d {
                DecodedInput::Key(k) => k.to_string(),
                other => format!("{other:?}"),
            })
            .collect()
    }

    fn decode(bytes: &[u8]) -> Vec<String> {
        keys(Decoder::default().feed(bytes))
    }

    #[test]
    fn background_reply_with_both_terminators() {
        let mut d = Decoder::default();
        assert_eq!(
            d.feed(b"\x1b]11;rgb:ffff/ffff/ffff\x1b\\"),
            vec![DecodedInput::Background((255, 255, 255))]
        );
        assert_eq!(
            d.feed(b"\x1b]11;rgb:00/00/00\x07"),
            vec![DecodedInput::Background((0, 0, 0))]
        );
    }

    #[test]
    fn background_reply_split_across_reads() {
        let mut d = Decoder::default();
        assert_eq!(d.feed(b"\x1b]11;rgb:ff/ff"), Vec::new());
        assert_eq!(
            d.feed(b"/ff\x1b\\"),
            vec![DecodedInput::Background((255, 255, 255))]
        );
    }

    #[test]
    fn mouse_reports() {
        use crate::input::mouse::MouseKind;
        let mut d = Decoder::default();
        let got = d.feed(b"\x1b[<0;12;4M\x1b[<0;12;4m\x1b[<65;1;1M\x1b[<2;3;3M");
        let kinds: Vec<_> = got
            .iter()
            .map(|e| match e {
                DecodedInput::Mouse(m) => (m.kind, m.x, m.y),
                other => panic!("not a mouse event: {other:?}"),
            })
            .collect();
        assert_eq!(
            kinds,
            [
                (MouseKind::Down, 11, 3),
                (MouseKind::Up, 11, 3),
                (MouseKind::ScrollDown, 0, 0)
            ]
        );
    }

    #[test]
    fn scheme_change_report() {
        let mut d = Decoder::default();
        assert_eq!(d.feed(b"\x1b[?997;2n"), vec![DecodedInput::SchemeChanged]);
    }

    #[test]
    fn decode_ascii_and_controls() {
        assert_eq!(decode(b"ab\r\t\x7f"), ["a", "b", "<CR>", "<Tab>", "<BS>"]);
        assert_eq!(decode(b"\x17"), ["<C-w>"]);
        assert_eq!(decode(b"\x00"), ["<C-Space>"]);
    }

    #[test]
    fn decode_utf8_split_across_feeds() {
        let mut d = Decoder::default();
        let bytes = "é日".as_bytes();
        let mut out = Vec::new();
        for b in bytes {
            out.extend(d.feed(&[*b]));
        }
        assert_eq!(keys(out), ["é", "日"]);
    }

    #[test]
    fn decode_alt_letter() {
        assert_eq!(decode(b"\x1bj"), ["<A-j>"]);
    }

    #[test]
    fn esc_timeout() {
        let mut d = Decoder::default();
        assert_eq!(d.feed(b"\x1b"), vec![]);
        assert!(d.has_pending());
        assert_eq!(keys(d.flush_pending()), ["<Esc>"]);
        assert_eq!(keys(d.feed(b"j")), ["j"]);
    }

    #[test]
    fn flush_incomplete_csi_gives_esc_then_chars() {
        let mut d = Decoder::default();
        assert_eq!(d.feed(b"\x1b["), vec![]);
        assert_eq!(keys(d.flush_pending()), ["<Esc>", "["]);
    }

    #[test]
    fn decode_csi_arrows_and_modifiers() {
        assert_eq!(
            decode(b"\x1b[A\x1b[1;5A\x1b[1;2D"),
            ["<Up>", "<C-Up>", "<S-Left>"]
        );
        assert_eq!(decode(b"\x1bOB"), ["<Down>"]);
        assert_eq!(
            decode(b"\x1b[3~\x1b[5~\x1b[15~"),
            ["<Del>", "<PageUp>", "<F5>"]
        );
        assert_eq!(decode(b"\x1b[Z"), ["<S-Tab>"]);
    }

    #[test]
    fn decode_bracketed_paste() {
        let out = Decoder::default().feed(b"\x1b[200~a\r\nb\rc\x1b[201~x");
        assert_eq!(out[0], DecodedInput::Paste("a\nb\nc".into()));
        assert_eq!(out[1], DecodedInput::Key(key("x")));
    }

    #[test]
    fn decode_paste_split_across_feeds() {
        let mut d = Decoder::default();
        assert_eq!(d.feed(b"\x1b[200~ab"), vec![]);
        assert_eq!(d.feed(b"c\x1b[20"), vec![]);
        assert_eq!(d.feed(b"1~"), vec![DecodedInput::Paste("abc".into())]);
    }

    #[test]
    fn decode_kitty_u() {
        assert_eq!(
            decode(b"\x1b[97;5u\x1b[27u\x1b[106;3u"),
            ["<C-a>", "<Esc>", "<A-j>"]
        );
    }

    #[test]
    fn decode_ctrl_digits_from_the_kitty_protocol() {
        // `<C-9>` and `<C-0>` have no legacy code. They arrive as CSI u,
        // also with Caps Lock or Num Lock bits in the modifier parameter.
        assert_eq!(
            decode(b"\x1b[57;5u\x1b[48;5u\x1b[57;69u"),
            ["<C-9>", "<C-0>", "<C-9>"]
        );
    }

    #[test]
    fn decode_focus_events() {
        let out = Decoder::default().feed(b"\x1b[I\x1b[O");
        assert_eq!(
            out,
            vec![DecodedInput::FocusGained, DecodedInput::FocusLost]
        );
    }

    #[test]
    fn unknown_csi_is_ignored() {
        assert_eq!(decode(b"\x1b[99Xa"), ["a"]);
    }
}

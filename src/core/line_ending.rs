//! Line endings. In the rope, text always uses LF.
//!
//! Files on disk can use LF, CRLF or CR. vibi converts CRLF to LF when it
//! reads a file, and converts back when it writes the file. With this rule,
//! no other code must know about `\r`. The `Document` stores the line
//! ending of its file.
//!
//! A lone `\r` (not before `\n`) is kept as an ordinary char, unless a
//! caller asks for CR normalization.

/// The line ending of a file on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LineEnding {
    /// `\n`, the default.
    #[default]
    Lf,
    /// `\r\n`.
    Crlf,
    /// `\r`.
    Cr,
}

/// How many line breaks `detect` examines.
const DETECT_LIMIT: usize = 100;

/// Detect the line ending of `text` from its first line breaks.
///
/// The majority wins. A tie, or a text with no line break, gives `Lf`.
pub fn detect(text: &str) -> LineEnding {
    let (mut lf, mut crlf) = (0usize, 0usize);
    let bytes = text.as_bytes();
    for at in text.match_indices('\n').map(|(i, _)| i).take(DETECT_LIMIT) {
        if at > 0 && bytes[at - 1] == b'\r' {
            crlf += 1;
        } else {
            lf += 1;
        }
    }
    if crlf > lf {
        LineEnding::Crlf
    } else {
        LineEnding::Lf
    }
}

/// Replace each `\r\n` in `s` with `\n`. Return `s` unchanged (with no copy)
/// if it has no `\r`.
pub fn normalize_to_lf(s: String) -> String {
    if s.contains('\r') {
        s.replace("\r\n", "\n")
    } else {
        s
    }
}

/// Replace each `\r\n` and `\r` in `s` with `\n`. Used when `.editorconfig`
/// declares `end_of_line = cr` and the file uses CR line breaks.
pub fn normalize_cr_to_lf(s: String) -> String {
    if s.contains('\r') {
        s.replace("\r\n", "\n").replace('\r', "\n")
    } else {
        s
    }
}

/// Convert LF text to the line ending `le`, for a write to disk.
pub fn apply(le: LineEnding, s: &str) -> String {
    match le {
        LineEnding::Lf => s.to_string(),
        LineEnding::Crlf => s.replace('\n', "\r\n"),
        LineEnding::Cr => s.replace('\n', "\r"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detect_majority() {
        assert_eq!(detect("a\nb\n"), LineEnding::Lf);
        assert_eq!(detect("a\r\nb\r\n"), LineEnding::Crlf);
        assert_eq!(detect("a\r\nb\nc\r\n"), LineEnding::Crlf);
        assert_eq!(detect("no newline"), LineEnding::Lf);
    }

    #[test]
    fn crlf_roundtrip() {
        let original = "a\r\nb\r\n";
        let lf = normalize_to_lf(original.to_string());
        assert_eq!(lf, "a\nb\n");
        assert_eq!(apply(LineEnding::Crlf, &lf), original);
        assert_eq!(apply(LineEnding::Lf, &lf), lf);
    }

    #[test]
    fn lone_cr_is_kept() {
        assert_eq!(normalize_to_lf("a\rb".to_string()), "a\rb");
    }

    #[test]
    fn cr_apply_and_normalize() {
        assert_eq!(apply(LineEnding::Cr, "a\nb\n"), "a\rb\r");
        assert_eq!(normalize_cr_to_lf("a\rb\r".to_string()), "a\nb\n");
    }
}

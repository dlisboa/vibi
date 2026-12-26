//! Registers: where yanked and deleted text goes, as in vi.
//!
//! | Register | Written by | Read by |
//! |---|---|---|
//! | `""` (unnamed) | every yank, delete and change | `p` without a register |
//! | `"0` | the last yank without a register | |
//! | `"1`–`"9` | deletes and changes of a line or more; older ones shift up | |
//! | `"-` | deletes and changes inside one line | |
//! | `"a`–`"z` | `"ay…`; `"Ay…` appends | |
//! | `"_` | nothing: the black hole | |
//! | `"+`, `"*` | the clipboard (see below) | |
//! | `".` | the text of the last insert session (read-only) | |
//! | `":` | the last ex command line (read-only) | |
//! | `"/` | the last search (read-only) | |
//!
//! In a terminal, the clipboard is the macOS clipboard (`pbcopy`,
//! `pbpaste`). In a test and in `--headless`, it is a slot in `Registers`,
//! so a script does not read or replace the text of the user.
//!
//! Macros (`qa`) record into `a`–`z` with `set_named`, which does not
//! change the unnamed register.

use std::collections::VecDeque;
use std::io::Write;
use std::process::{Command, Stdio};

/// Yanked or deleted text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Yank {
    /// The text. A linewise yank always ends with `\n`.
    pub text: String,
    /// True if the text is whole lines: `p` then pastes it below the line.
    pub linewise: bool,
    /// One part per cursor, for a yank with several cursors. Empty for a
    /// yank with one cursor. `text` is the parts joined by `\n`. The parts
    /// of a linewise yank end with `\n`, so there `text` joins them with
    /// nothing between them.
    pub parts: Vec<String>,
}

impl Yank {
    /// The yank of one cursor.
    pub fn new(text: String, linewise: bool) -> Self {
        Self {
            text,
            linewise,
            parts: Vec::new(),
        }
    }

    /// The text that cursor `i` of `n` pastes: its own part if the yank has
    /// one part per cursor, else the whole text.
    pub fn part(&self, i: usize, n: usize) -> &str {
        if self.parts.len() == n {
            &self.parts[i]
        } else {
            &self.text
        }
    }
}

/// What put the text in a register. It decides which numbered register
/// gets it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum YankKind {
    /// `y`: goes to `"0`.
    Yank,
    /// `d`, `c`, `x`: goes to `"1` (a line or more) or `"-`.
    Delete,
}

/// All registers. See the module doc.
#[derive(Debug, Clone, Default)]
pub struct Registers {
    unnamed: Option<Yank>,
    yank: Option<Yank>,
    numbered: VecDeque<Yank>,
    small_delete: Option<Yank>,
    named: [Option<Yank>; 26],
    /// `"+` when `system_clipboard` is false.
    private_clipboard: Option<Yank>,
    /// True if `"+` and `"*` are the macOS clipboard. Only the editor in a
    /// terminal sets it.
    pub system_clipboard: bool,
    /// The text of the last insert session, for `".`.
    pub last_insert: String,
    /// The last ex command line, for `":` and `@:`.
    pub last_cmdline: String,
    /// The last search, for `"/`.
    pub last_search: String,
}

impl Registers {
    /// Store a yank in register `name` (`None`: the default rules).
    pub fn set(&mut self, name: Option<char>, yank: Yank, kind: YankKind) {
        match name {
            Some('_') => return,
            Some(c @ 'a'..='z') => self.named[usize::from(c as u8 - b'a')] = Some(yank.clone()),
            Some(c @ 'A'..='Z') => self.append(c.to_ascii_lowercase(), &yank),
            Some('+' | '*') => self.set_clipboard(&yank),
            _ => self.set_default(&yank, kind),
        }
        self.unnamed = match name {
            Some(c @ 'A'..='Z') => self.get(Some(c.to_ascii_lowercase())),
            _ => Some(yank),
        };
    }

    /// Store `yank` in the named register `name` (`a`–`z`) only. Macros use
    /// this.
    pub fn set_named(&mut self, name: char, yank: Yank) {
        if name.is_ascii_lowercase() {
            self.named[usize::from(name as u8 - b'a')] = Some(yank);
        }
    }

    /// The text in register `name` (`None` or `"`: the unnamed register).
    pub fn get(&self, name: Option<char>) -> Option<Yank> {
        let charwise = |text: &str| (!text.is_empty()).then(|| Yank::new(text.to_string(), false));
        match name {
            None | Some('"') => self.unnamed.clone(),
            Some('0') => self.yank.clone(),
            Some(c @ '1'..='9') => self.numbered.get(usize::from(c as u8 - b'1')).cloned(),
            Some('-') => self.small_delete.clone(),
            Some(c @ ('a'..='z' | 'A'..='Z')) => {
                self.named[usize::from(c.to_ascii_lowercase() as u8 - b'a')].clone()
            }
            Some('+' | '*') if self.system_clipboard => paste_from_clipboard(),
            Some('+' | '*') => self.private_clipboard.clone(),
            Some('.') => charwise(&self.last_insert),
            Some(':') => charwise(&self.last_cmdline),
            Some('/') => charwise(&self.last_search),
            Some(_) => None,
        }
    }

    /// The private slot keeps what a round trip through `pbcopy` keeps:
    /// the text, and linewise if it ends with a line break.
    fn set_clipboard(&mut self, yank: &Yank) {
        if self.system_clipboard {
            copy_to_clipboard(&yank.text);
        } else {
            let linewise = yank.text.ends_with('\n');
            let kept = Yank::new(yank.text.clone(), linewise);
            self.private_clipboard = (!yank.text.is_empty()).then_some(kept);
        }
    }

    fn set_default(&mut self, yank: &Yank, kind: YankKind) {
        match kind {
            YankKind::Yank => self.yank = Some(yank.clone()),
            YankKind::Delete if yank.linewise || yank.text.contains('\n') => {
                self.numbered.push_front(yank.clone());
                self.numbered.truncate(9);
            }
            YankKind::Delete => self.small_delete = Some(yank.clone()),
        }
    }

    /// `"Ay…`: append to register `a`. A linewise part makes the result
    /// linewise.
    fn append(&mut self, name: char, yank: &Yank) {
        let slot = &mut self.named[usize::from(name as u8 - b'a')];
        let joined = match slot.take() {
            None => yank.clone(),
            Some(old) => {
                let mut text = old.text;
                if yank.linewise && !text.ends_with('\n') {
                    text.push('\n');
                }
                text.push_str(&yank.text);
                Yank::new(text, old.linewise || yank.linewise)
            }
        };
        *slot = Some(joined);
    }
}

/// Write `text` to the macOS clipboard with `pbcopy`. Errors are ignored:
/// the clipboard is a convenience.
fn copy_to_clipboard(text: &str) {
    let Ok(mut child) = Command::new("pbcopy").stdin(Stdio::piped()).spawn() else {
        return;
    };
    if let Some(stdin) = child.stdin.as_mut() {
        let _ = stdin.write_all(text.as_bytes());
    }
    let _ = child.wait();
}

/// Read the macOS clipboard with `pbpaste`. Text that ends with a line
/// break is linewise.
fn paste_from_clipboard() -> Option<Yank> {
    let out = Command::new("pbpaste").output().ok()?;
    let text = String::from_utf8(out.stdout).ok()?;
    let linewise = text.ends_with('\n');
    (!text.is_empty()).then(|| Yank::new(text, linewise))
}

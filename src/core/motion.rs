//! Vi motions: pure functions from a cursor to a new position.
//!
//! A motion does two jobs. In normal mode it moves the cursor. After an
//! operator (`d`, `c`, `y`) it gives the end of the text that the operator
//! uses. For the second job, each result has a `MotionKind`:
//!
//! | Kind | Operator range | Motions |
//! |---|---|---|
//! | `Exclusive` | from the cursor up to `pos`, without `pos` | `h l w b W B 0 ^ F T` |
//! | `Inclusive` | from the cursor up to `pos`, with `pos` | `e E $ f t %` |
//! | `Linewise` | all the lines from the cursor line to the `pos` line | `j k G gg` |
//!
//! Motions return raw positions. `l` and `w` can return the position of a
//! line ending, because `dl` and `dw` need it. The command that moves the
//! cursor clamps the result with `MotionCtx::clamp`: to the last char in
//! normal mode, and to the line ending in a visual mode.
//!
//! A motion that cannot move returns `None`. Vi then does nothing, and an
//! operator is cancelled. With a count, a motion goes as far as it can.
//!
//! The code is in three submodules: `line` (`h j k l 0 ^ $ G gg`), `word`
//! (`w b e` and the big forms) and `find` (`f t F T ; , %`).
//! `docs/vi-grammar.md` has the full table.

mod find;
mod line;
mod text_obj;
mod word;

pub use find::bracket_match;

use ropey::Rope;

use crate::core::cursor::Cursor;
use crate::core::position::{clamp_normal, clamp_visual};
use crate::core::search::{self, Pattern};

/// How an operator uses the text between the cursor and a motion result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MotionKind {
    /// Up to the result position, without it.
    Exclusive,
    /// Up to the result position, with it.
    Inclusive,
    /// Whole lines, from the cursor line to the result line.
    Linewise,
}

/// The result of a motion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MotionResult {
    /// The new position, as a char index.
    pub pos: usize,
    /// How an operator uses the range.
    pub kind: MotionKind,
    /// The new `Cursor::want_col`. `None` means "use the new column".
    pub want_col: Option<usize>,
}

/// A character search on the current line: `f`, `t`, `F` or `T`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CharSearch {
    /// The char to find.
    pub ch: char,
    /// True for `f` and `t`, false for `F` and `T`.
    pub forward: bool,
    /// True for `t` and `T`: stop one char before the match.
    pub till: bool,
}

/// A vi motion. The key for each variant is in its doc.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Motion {
    /// `h`
    Left,
    /// `l`
    Right,
    /// `k`
    Up,
    /// `j`
    Down,
    /// `gk`: up one screen line.
    ScreenUp,
    /// `gj`: down one screen line.
    ScreenDown,
    /// `w`, or `W` if `big`.
    WordStart {
        /// True for `W`.
        big: bool,
    },
    /// `e`, or `E` if `big`.
    WordEnd {
        /// True for `E`.
        big: bool,
    },
    /// `b`, or `B` if `big`.
    WordBack {
        /// True for `B`.
        big: bool,
    },
    /// `0`
    LineStart,
    /// `^`
    FirstNonBlank,
    /// `$`
    LineEnd,
    /// `gg`: the first line, or line N with a count.
    FileStart,
    /// `G`: the last line, or line N with a count.
    FileEnd,
    /// `f`, `t`, `F`, `T`.
    FindChar(CharSearch),
    /// `;` (same direction) or `,` (`reverse`).
    RepeatFind {
        /// True for `,`.
        reverse: bool,
    },
    /// `%`: the matching bracket, or N% of the file with a count.
    MatchPair,
    /// `n` (or `N` if `reverse`) after an operator: the next match of the
    /// last search. `d/foo<CR>` uses it too.
    SearchNext {
        /// True for `N`: the opposite direction of the search.
        reverse: bool,
    },
    /// `}`
    ParagraphForward,
    /// `{`
    ParagraphBack,
    /// `)`
    SentenceForward,
    /// `(`
    SentenceBack,
    /// `H`
    ScreenTop,
    /// `M`
    ScreenMiddle,
    /// `L`
    ScreenBottom,
    /// `ge`, or `gE` if `big`.
    WordEndBack {
        /// True for `gE`.
        big: bool,
    },
    /// `g_`
    LastNonBlank,
    /// `|`
    Column,
    /// `'x` (line, first non-blank) or `` `x `` (exact position, if `exact`).
    Mark {
        /// The mark name.
        name: char,
        /// True for `` ` ``.
        exact: bool,
    },
}

/// The view that `H`, `M`, `L`, `gj` and `gk` need.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ViewInfo {
    /// The first line on the screen.
    pub top: usize,
    /// The number of text rows.
    pub height: usize,
    /// The scrolloff, already limited to half the height.
    pub scrolloff: usize,
    /// The width of the text body (without the gutter), in cells.
    pub body_width: usize,
    /// True when soft wrap is enabled.
    pub soft_wrap: bool,
}

impl Motion {
    /// A one-line description, for which-key and the reference docs.
    pub fn doc(self) -> &'static str {
        match self {
            Motion::Left => "Left",
            Motion::Right => "Right",
            Motion::Up => "Up a line",
            Motion::Down => "Down a line",
            Motion::ScreenUp => "Up a screen line (gk)",
            Motion::ScreenDown => "Down a screen line (gj)",
            Motion::WordStart { big: false } => "Next word start",
            Motion::WordStart { big: true } => "Next WORD start",
            Motion::WordEnd { big: false } => "Next word end",
            Motion::WordEnd { big: true } => "Next WORD end",
            Motion::WordBack { big: false } => "Previous word start",
            Motion::WordBack { big: true } => "Previous WORD start",
            Motion::LineStart => "Start of line",
            Motion::FirstNonBlank => "First non-blank char of line",
            Motion::LineEnd => "End of line",
            Motion::FileStart => "First line (or line N)",
            Motion::FileEnd => "Last line (or line N)",
            Motion::FindChar(_) => "Find char",
            Motion::RepeatFind { reverse: false } => "Repeat f/t/F/T",
            Motion::RepeatFind { reverse: true } => "Repeat f/t/F/T backward",
            Motion::MatchPair => "Matching bracket (or N% of file)",
            Motion::SearchNext { reverse: false } => "Next search match",
            Motion::SearchNext { reverse: true } => "Previous search match",
            Motion::ParagraphForward => "Next paragraph",
            Motion::ParagraphBack => "Previous paragraph",
            Motion::SentenceForward => "Next sentence",
            Motion::SentenceBack => "Previous sentence",
            Motion::ScreenTop => "Top of screen",
            Motion::ScreenMiddle => "Middle of screen",
            Motion::ScreenBottom => "Bottom of screen",
            Motion::WordEndBack { big: false } => "Previous word end",
            Motion::WordEndBack { big: true } => "Previous WORD end",
            Motion::LastNonBlank => "Last non-blank char of line",
            Motion::Column => "Column N",
            Motion::Mark { exact: false, .. } => "Line of mark",
            Motion::Mark { exact: true, .. } => "Position of mark",
        }
    }

    /// True for motions that add an entry to the jumplist, as in vi.
    pub fn is_jump(self) -> bool {
        matches!(
            self,
            Motion::FileStart
                | Motion::FileEnd
                | Motion::MatchPair
                | Motion::SearchNext { .. }
                | Motion::ParagraphForward
                | Motion::ParagraphBack
                | Motion::SentenceForward
                | Motion::SentenceBack
                | Motion::ScreenTop
                | Motion::ScreenMiddle
                | Motion::ScreenBottom
                | Motion::Mark { .. }
        )
    }
}

/// The editor state that some motions need.
#[derive(Debug, Clone, Copy)]
pub struct MotionCtx<'a> {
    /// The tab width, for display columns.
    pub tab_width: usize,
    /// The last `f t F T` search, for `;` and `,`.
    pub last_find: Option<CharSearch>,
    /// The last `/` or `?` search: the pattern, and true for forward.
    pub search: Option<(&'a Pattern, bool)>,
    /// The view, for `H`, `M`, `L`, `gj` and `gk`.
    pub view: Option<ViewInfo>,
    /// The marks of the document, for `'x` and `` `x ``.
    pub marks: &'a [(char, usize)],
    /// True in a visual mode: the cursor can be on a line ending.
    pub visual: bool,
}

impl Default for MotionCtx<'_> {
    fn default() -> Self {
        Self {
            tab_width: 4,
            last_find: None,
            search: None,
            view: None,
            marks: &[],
            visual: false,
        }
    }
}

impl MotionCtx<'_> {
    /// The context for a motion that needs only the tab width: `j` and `k`.
    pub fn with_tab_width(tab_width: usize) -> Self {
        Self {
            tab_width,
            ..Self::default()
        }
    }

    /// Clamp `pos` to a place that the cursor can have.
    pub fn clamp(&self, text: &Rope, pos: usize) -> usize {
        if self.visual {
            clamp_visual(text, pos)
        } else {
            clamp_normal(text, pos)
        }
    }
}

/// Apply the motion `motion` to `cursor`.
///
/// `count` is `None` if the user typed no count. Most motions use 1 then.
/// `G`, `gg` and `%` act differently with and without a count.
pub fn apply_motion(
    text: &Rope,
    cursor: &Cursor,
    motion: Motion,
    count: Option<usize>,
    ctx: &MotionCtx<'_>,
) -> Option<MotionResult> {
    let n = count.unwrap_or(1).max(1);
    let pos = cursor.pos.min(text.len_chars());
    // Many motions are one step that repeats `n` times.
    let steps = |step: fn(&Rope, usize) -> Option<usize>| repeat(n, pos, |p| step(text, p));
    let words = |step: fn(&Rope, usize, bool) -> Option<usize>, big: bool| {
        repeat(n, pos, |p| step(text, p, big))
    };
    match motion {
        Motion::Left => steps(line::left).map(exclusive),
        Motion::Right => steps(line::right).map(exclusive),
        Motion::Up => line::vertical(text, cursor, n, false, ctx),
        Motion::Down => line::vertical(text, cursor, n, true, ctx),
        Motion::ScreenUp => line::vertical_screen(text, cursor, n, false, ctx),
        Motion::ScreenDown => line::vertical_screen(text, cursor, n, true, ctx),
        Motion::WordStart { big } => words(word::start, big).map(exclusive),
        Motion::WordEnd { big } => words(word::end, big).map(inclusive),
        Motion::WordBack { big } => words(word::back, big).map(exclusive),
        Motion::LineStart => Some(exclusive(line::line_start(text, pos))),
        Motion::FirstNonBlank => Some(exclusive(line::first_non_blank_of(text, pos))),
        Motion::LineEnd => Some(line::line_end(text, pos, n, ctx)),
        Motion::FileStart => Some(line::goto_line(text, count.unwrap_or(1))),
        Motion::FileEnd => Some(line::goto_line(text, count.unwrap_or(usize::MAX))),
        Motion::FindChar(search) => find::find_char(text, pos, search, n, false),
        Motion::RepeatFind { reverse } => find::repeat_find(text, pos, ctx.last_find?, reverse, n),
        Motion::MatchPair => find::match_pair(text, pos, count),
        Motion::SearchNext { reverse } => search_next(text, pos, n, reverse, ctx),
        Motion::ParagraphForward => steps(text_obj::paragraph_forward).map(exclusive),
        Motion::ParagraphBack => steps(text_obj::paragraph_back).map(exclusive),
        Motion::SentenceForward => steps(text_obj::sentence_forward).map(exclusive),
        Motion::SentenceBack => steps(text_obj::sentence_back).map(exclusive),
        Motion::ScreenTop | Motion::ScreenMiddle | Motion::ScreenBottom => {
            Some(line::screen(text, motion, n, ctx.view?))
        }
        Motion::WordEndBack { big } => words(word::end_back, big).map(inclusive),
        Motion::LastNonBlank => Some(inclusive(line::last_non_blank(text, pos, n))),
        Motion::Column => Some(exclusive(line::column(text, pos, n))),
        Motion::Mark { name, exact } => mark(text, ctx, name, exact),
    }
}

/// Run `step` `n` times from `start`. Fail if the first step fails. Stop
/// early, at the last good place, if a later step fails.
fn repeat<T: Copy>(n: usize, start: T, step: impl Fn(T) -> Option<T>) -> Option<T> {
    let mut at = step(start)?;
    for _ in 1..n {
        match step(at) {
            Some(next) => at = next,
            None => break,
        }
    }
    Some(at)
}

/// `n` and `N` after an operator: the `n`-th match of the last search.
fn search_next(
    text: &Rope,
    pos: usize,
    n: usize,
    reverse: bool,
    ctx: &MotionCtx<'_>,
) -> Option<MotionResult> {
    let (pattern, forward) = ctx.search?;
    let next = |p| search::find(text, pattern, p, forward != reverse, true).map(|m| m.start);
    repeat(n, pos, next).map(exclusive)
}

/// `'x` and `` `x ``: the mark's line (linewise, first non-blank) or its
/// exact position (exclusive).
fn mark(text: &Rope, ctx: &MotionCtx<'_>, name: char, exact: bool) -> Option<MotionResult> {
    let name = if name == '`' { '\'' } else { name };
    let pos = ctx
        .marks
        .iter()
        .find(|(n, _)| *n == name)?
        .1
        .min(text.len_chars());
    if exact {
        return Some(exclusive(pos));
    }
    Some(line::goto_line(text, text.char_to_line(pos) + 1))
}

fn exclusive(pos: usize) -> MotionResult {
    MotionResult {
        pos,
        kind: MotionKind::Exclusive,
        want_col: None,
    }
}

fn inclusive(pos: usize) -> MotionResult {
    MotionResult {
        pos,
        kind: MotionKind::Inclusive,
        want_col: None,
    }
}

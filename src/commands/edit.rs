//! Simple edit commands: `x X D C Y s r p P J u <C-r> g- g+`.
//!
//! Most of them are short forms of an operator with a motion, as in vi:
//! `x` is `dl`, `D` is `d$`, `s` is `cl`.

use super::operators::{operate, operate_lines};
use super::{Context, Operator, first_non_blank_at};
use crate::command;
use crate::core::changeset::{Assoc, ChangeSet, Edit};
use crate::core::cursor::{Cursor, Cursors};
use crate::core::motion::Motion;
use crate::core::position::{
    char_to_pos, clamp_normal, indent_end, last_line, line_end_char, line_len_no_eol, line_text,
    next_line_start, visible_line,
};
use crate::editor::Editor;
use crate::editor::document::Document;
use crate::editor::mode::Mode;
use crate::editor::view::View;

command!(delete_char, "Delete the char under the cursor (dl)", |cx| {
    operate(cx.editor, Operator::Delete, Motion::Right, cx.count);
});

command!(
    delete_char_before,
    "Delete the char before the cursor (dh)",
    |cx| {
        operate(cx.editor, Operator::Delete, Motion::Left, cx.count);
    }
);

command!(delete_to_eol, "Delete to the end of the line (d$)", |cx| {
    operate(cx.editor, Operator::Delete, Motion::LineEnd, cx.count);
});

command!(change_to_eol, "Change to the end of the line (c$)", |cx| {
    if !operate(cx.editor, Operator::Change, Motion::LineEnd, cx.count) {
        start_insert(cx.editor);
    }
});

command!(yank_line, "Yank whole lines (yy)", |cx| {
    operate_lines(cx.editor, Operator::Yank, cx.count);
});

command!(
    replace_char,
    "Replace the char under the cursor with the next typed char",
    |cx| {
        if let Some(c) = cx.char_arg {
            replace(cx.editor, c, cx.count_or(1));
        }
    }
);

command!(
    paste_after,
    "Paste after the cursor, or below the line for lines",
    |cx| {
        paste(cx, true);
    }
);

command!(
    paste_before,
    "Paste before the cursor, or above the line for lines",
    |cx| {
        paste(cx, false);
    }
);

command!(
    join_lines,
    "Join the line below to this line, with one space",
    |cx| {
        join(cx.editor, cx.count_or(2).max(2) - 1, false);
    }
);

command!(undo, "Undo the last change", |cx| {
    history_steps(cx.editor, cx.count_or(1), true);
});

command!(redo, "Redo the last undone change", |cx| {
    history_steps(cx.editor, cx.count_or(1), false);
});

command!(
    earlier,
    "Older text state, across undo branches (g-)",
    |cx| {
        time_travel(cx.editor, cx.count_or(1), false);
    }
);

command!(later, "Newer text state, across undo branches (g+)", |cx| {
    time_travel(cx.editor, cx.count_or(1), true);
});

/// Start insert mode in a new undo step, with no change before it.
fn start_insert(editor: &mut Editor) {
    let (view, doc) = editor.current_mut();
    doc.history.begin_session(&view.cursors);
    editor.mode = Mode::Insert;
}

/// `r{c}`: replace `count` chars from the cursor. Fail if the line has
/// fewer chars after the cursor.
fn replace(editor: &mut Editor, c: char, count: usize) {
    edit_each(editor, |text, _, pos| {
        let line_end = line_end_char(text, text.char_to_line(pos));
        let edit = Edit {
            start: pos,
            end: pos + count,
            text: Some(c.to_string().repeat(count)),
        };
        (pos + count <= line_end).then_some((edit, count - 1))
    });
}

/// `p` and `P`.
fn paste(cx: &mut Context, after: bool) {
    let Some(yank) = cx.editor.registers.get(cx.register) else {
        return;
    };
    if cx.editor.current().0.cursors.len() > 1 {
        return paste_each(cx.editor, &yank, after, cx.count_or(1));
    }
    let text = yank.text.repeat(cx.count_or(1));
    if text.is_empty() {
        return;
    }
    if yank.linewise {
        paste_lines(cx.editor, &text, after);
    } else {
        paste_chars(cx.editor, &text, after);
    }
}

/// Paste text in the line, after or at the cursor. The cursor goes to the
/// last pasted char.
fn paste_chars(editor: &mut Editor, s: &str, after: bool) {
    let (view, doc) = editor.current_mut();
    let text = &doc.text;
    let pos = view.cursors.primary().pos.min(text.len_chars());
    let line = visible_line(text, pos);
    let step = usize::from(after && line_len_no_eol(text, line) > 0);
    let at = (pos + step).min(line_end_char(text, line));
    doc.apply(
        ChangeSet::insert(text.len_chars(), at, s),
        &mut view.cursors,
    );
    let end = at + s.chars().count() - 1;
    *view.cursors.primary_mut() = Cursor::at(clamp_normal(&doc.text, end));
}

/// Paste whole lines below (`after`) or above the cursor line. The cursor
/// goes to the first non-blank char of the first pasted line.
fn paste_lines(editor: &mut Editor, s: &str, after: bool) {
    let (view, doc) = editor.current_mut();
    let text = &doc.text;
    let len = text.len_chars();
    let line = visible_line(text, view.cursors.primary().pos);
    let (at, new_line) = if after {
        (next_line_start(text, line), line + 1)
    } else {
        (text.line_to_char(line), line)
    };
    let insert = if at == len && len > 0 && text.char(len - 1) != '\n' {
        format!("\n{}", s.strip_suffix('\n').unwrap_or(s))
    } else {
        s.to_string()
    };
    doc.apply(ChangeSet::insert(len, at, &insert), &mut view.cursors);
    let new_line = new_line.min(last_line(&doc.text));
    let pos = first_non_blank_at(&doc.text, doc.text.line_to_char(new_line));
    *view.cursors.primary_mut() = Cursor::at(pos);
}

/// `J` (or `gJ` if `raw`): join `joins` times, in one undo step. Fail on
/// the last line.
fn join(editor: &mut Editor, joins: usize, raw: bool) {
    let (view, doc) = editor.current_mut();
    let mut lines: Vec<usize> = view
        .cursors
        .iter()
        .map(|c| doc.text.char_to_line(c.pos.min(doc.text.len_chars())))
        .collect();
    lines.sort_unstable();
    lines.dedup();
    doc.history.begin_step(&view.cursors);
    // Top down: a join removes `n` line breaks, so each later line moves
    // up by `n`. Positions above the join do not change.
    let (mut removed, mut next_free, mut ats) = (0, 0, Vec::new());
    for line in lines {
        if line < next_free {
            continue;
        }
        next_free = line + joins + 1;
        let line = line - removed;
        let n = joins.min(last_line(&doc.text).saturating_sub(line));
        if let Some(at) = join_at(doc, &mut view.cursors, line, n, raw) {
            ats.push(at);
            removed += n;
        }
    }
    if !ats.is_empty() {
        view.cursors = Cursors::single(clamp_normal(&doc.text, ats[0]));
        for at in &ats[1..] {
            view.cursors.push(Cursor::at(clamp_normal(&doc.text, *at)));
        }
    }
    doc.history.end_step(&view.cursors);
}

/// Join `line` with the `n` lines below it. Returns the position of the
/// last join, or `None` if `n` is 0.
fn join_at(
    doc: &mut Document,
    cursors: &mut Cursors,
    line: usize,
    n: usize,
    raw: bool,
) -> Option<usize> {
    let mut at = None;
    for _ in 0..n {
        let (start, end, sep) = if raw {
            let eol = line_end_char(&doc.text, line);
            (eol, eol + 1, "")
        } else {
            join_edit(&doc.text, line)
        };
        doc.apply(
            ChangeSet::replace(doc.text.len_chars(), start..end, sep),
            cursors,
        );
        at = Some(start);
    }
    at
}

/// The edit that joins `line` with the next line: replace the line break
/// and the indent of the next line with one space. No space if the next
/// line is empty or starts with `)`, or if this line ends with a space.
fn join_edit(text: &ropey::Rope, line: usize) -> (usize, usize, &'static str) {
    let eol = line_end_char(text, line);
    let rest = indent_end(text, line + 1);
    let rest_empty = rest == line_end_char(text, line + 1);
    let next_char = text.get_char(rest);
    let ends_with_space = eol > text.line_to_char(line) && text.char(eol - 1) == ' ';
    let sep = if rest_empty || next_char == Some(')') || ends_with_space {
        ""
    } else {
        " "
    };
    (eol, rest, sep)
}

/// `g-` and `g+`: go `count` revisions back or `forward`.
fn time_travel(editor: &mut Editor, count: usize, forward: bool) {
    let (view, doc) = editor.current_mut();
    if let Some(cursors) = doc.time_travel(count, forward) {
        set_history_cursors(view, doc, cursors);
    } else {
        editor.set_error(if forward {
            "Already at newest change"
        } else {
            "Already at oldest change"
        });
    }
}

/// Put the cursors of an undo, a redo or a jump in the view, clamped to
/// the text.
pub fn set_history_cursors(view: &mut View, doc: &Document, mut cursors: Cursors) {
    for cursor in cursors.iter_mut() {
        cursor.pos = clamp_normal(&doc.text, cursor.pos);
    }
    view.cursors = cursors;
}

/// Undo (`backward = true`) or redo up to `count` steps.
fn history_steps(editor: &mut Editor, count: usize, backward: bool) {
    let mut done = 0;
    let (view, doc) = editor.current_mut();
    for _ in 0..count {
        let cursors = if backward { doc.undo() } else { doc.redo() };
        let Some(cursors) = cursors else { break };
        set_history_cursors(view, doc, cursors);
        done += 1;
    }
    if done == 0 {
        editor.set_error(if backward {
            "Already at oldest change"
        } else {
            "Already at newest change"
        });
    }
}

/// `<C-a>` and `<C-x>`: find the number under or after the cursor on the
/// line (decimal, with an optional `-`, or hex with `0x`), add `delta`,
/// and put the cursor on its last digit.
fn add_to_number(editor: &mut Editor, delta: i128) {
    let (view, doc) = editor.current_mut();
    let text = &doc.text;
    let cursor = char_to_pos(text, view.cursors.primary().pos);
    let start = text.line_to_char(cursor.line);
    let chars: Vec<char> = line_text(text, cursor.line).chars().collect();
    let Some((from, to, new)) = number_edit(&chars, cursor.col, delta) else {
        editor.failed = true;
        return;
    };
    let cs = ChangeSet::replace(text.len_chars(), start + from..start + to, &new);
    doc.apply(cs, &mut view.cursors);
    *view.cursors.primary_mut() = Cursor::at(start + from + new.chars().count() - 1);
}

/// The number at or after `col` in `chars`: its range and the new text.
fn number_edit(chars: &[char], col: usize, delta: i128) -> Option<(usize, usize, String)> {
    let mut s = (col..chars.len()).find(|&i| chars[i].is_ascii_digit())?;
    while s > 0 && chars[s - 1].is_ascii_alphanumeric() && chars[s - 1] != 'x' {
        s -= 1;
    }
    let hex = chars.get(s) == Some(&'0')
        && matches!(chars.get(s + 1), Some('x' | 'X'))
        && chars.get(s + 2).is_some_and(char::is_ascii_hexdigit);
    if hex {
        let e = (s + 2..chars.len())
            .find(|&i| !chars[i].is_ascii_hexdigit())
            .unwrap_or(chars.len());
        let value = i128::from_str_radix(&chars[s + 2..e].iter().collect::<String>(), 16).ok()?;
        return Some((s, e, format!("0x{:x}", value.saturating_add(delta).max(0))));
    }
    let e = (s..chars.len())
        .find(|&i| !chars[i].is_ascii_digit())
        .unwrap_or(chars.len());
    let negative = s > 0 && chars[s - 1] == '-';
    let from = if negative { s - 1 } else { s };
    let value: i128 = chars[from..e].iter().collect::<String>().parse().ok()?;
    Some((from, e, value.saturating_add(delta).to_string()))
}

command!(
    join_lines_raw,
    "Join the line below to this line, with no space change (gJ)",
    |cx| {
        join(cx.editor, cx.count_or(2).max(2) - 1, true);
    }
);

command!(
    toggle_case_char,
    "Toggle the case of the char under the cursor and move right (~)",
    |cx| {
        let count = cx.count.unwrap_or(1);
        edit_each(cx.editor, |text, _, pos| {
            let end = (pos + count).min(line_end_char(text, text.char_to_line(pos)));
            let new =
                crate::core::case::change_case(&text.slice(pos..end).to_string(), false, false);
            (pos < end).then(|| {
                (
                    Edit {
                        start: pos,
                        end,
                        text: Some(new),
                    },
                    end - pos,
                )
            })
        });
    }
);

command!(
    increment,
    "Add the count to the number at or after the cursor (<C-a>)",
    |cx| {
        add_to_number(cx.editor, i128::try_from(cx.count_or(1)).unwrap_or(1));
    }
);

command!(
    decrement,
    "Subtract the count from the number at or after the cursor (<C-x>)",
    |cx| {
        add_to_number(cx.editor, -i128::try_from(cx.count_or(1)).unwrap_or(1));
    }
);

command!(
    insert_at_last_insert,
    "Insert where the last insert ended (gi)",
    |cx| {
        if let Some(pos) = cx.editor.last_insert_pos {
            let (view, doc) = cx.editor.current_mut();
            *view.cursors.primary_mut() = Cursor::at(pos.min(doc.text.len_chars()));
        }
        super::insert::begin_insert(cx.editor, cx.count_or(1), String::new());
    }
);

command!(
    show_char_code,
    "Show the code of the char under the cursor (ga)",
    |cx| {
        let (view, doc) = cx.editor.current();
        let Some(c) = doc
            .text
            .get_char(view.cursors.primary().pos)
            .filter(|&c| c != '\n')
        else {
            cx.editor.set_info("NUL");
            return;
        };
        let code = u32::from(c);
        cx.editor
            .set_info(format!("<{c}> {code}, Hex {code:02x}, Oct {code:o}"));
    }
);

/// Edits at each cursor for `p`/`P`, `r` and `~`, as one changeset. `edit`
/// gets the text, the cursor index and its position, and returns the edit
/// and the new cursor position as an offset from the start of the edit.
fn edit_each(
    editor: &mut Editor,
    edit: impl Fn(&ropey::Rope, usize, usize) -> Option<(Edit, usize)>,
) {
    let (view, doc) = editor.current_mut();
    let primary = view.cursors.primary_index();
    let planned: Vec<(Edit, usize, bool)> = view
        .cursors
        .iter()
        .enumerate()
        .filter_map(|(i, c)| {
            let (e, offset) = edit(&doc.text, i, c.pos.min(doc.text.len_chars()))?;
            Some((e, offset, i == primary))
        })
        .collect();
    if planned.is_empty() {
        editor.failed = true;
        return;
    }
    let edits: Vec<Edit> = planned.iter().map(|(e, _, _)| e.clone()).collect();
    let cs = ChangeSet::from_edits(doc.text.len_chars(), edits);
    doc.apply(cs.clone(), &mut view.cursors);
    let positions: Vec<(usize, bool)> = planned
        .iter()
        .map(|(e, offset, p)| (cs.map_pos(e.start, Assoc::Before) + offset, *p))
        .collect();
    super::multi_ops::set_cursors(editor, &positions, false);
}

/// `p`/`P` with several cursors: each cursor pastes its own part if the
/// yank has one part per cursor, else the whole text.
fn paste_each(
    editor: &mut Editor,
    yank: &crate::editor::register::Yank,
    after: bool,
    count: usize,
) {
    let n = editor.current().0.cursors.len();
    edit_each(editor, |text, i, pos| {
        let part = if yank.parts.len() == n {
            &yank.parts[i]
        } else {
            &yank.text
        };
        Some(paste_edit(
            text,
            pos,
            part.repeat(count),
            yank.linewise,
            after,
        ))
    });
}

/// The edit that pastes `s` at `pos` (`p` if `after`, else `P`), and the
/// offset of the cursor after it from the start of the edit: the last
/// pasted char, or the start of a linewise paste.
fn paste_edit(
    text: &ropey::Rope,
    pos: usize,
    s: String,
    linewise: bool,
    after: bool,
) -> (Edit, usize) {
    let line = visible_line(text, pos);
    let (at, offset) = if linewise {
        let at = if after {
            next_line_start(text, line)
        } else {
            text.line_to_char(line)
        };
        (at, 0)
    } else {
        let step = usize::from(after && line_len_no_eol(text, line) > 0);
        (
            (pos + step).min(line_end_char(text, line)),
            s.chars().count().saturating_sub(1),
        )
    };
    (
        Edit {
            start: at,
            end: at,
            text: Some(s),
        },
        offset,
    )
}

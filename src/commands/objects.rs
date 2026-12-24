//! Text objects with syntax: the dispatch between the plain objects
//! (`core::textobject`) and the syntax objects (`syntax::objects`), and
//! the motions `]f [f ]c [c`.

use crate::command;
use crate::core::cursor::Cursor;
use crate::core::op_range::OpRange;
use crate::core::textobject::{SyntaxObject, TextObject, select};
use crate::editor::Editor;
use crate::editor::document::Document;
use crate::syntax::objects;

command!(
    next_function,
    "Go to the start of the next function (]f)",
    |cx| {
        jump(cx.editor, SyntaxObject::Function, true, cx.count_or(1));
    }
);

command!(
    prev_function,
    "Go to the start of the previous function ([f)",
    |cx| {
        jump(cx.editor, SyntaxObject::Function, false, cx.count_or(1));
    }
);

command!(
    next_class,
    "Go to the start of the next class or type (]c)",
    |cx| {
        jump(cx.editor, SyntaxObject::Class, true, cx.count_or(1));
    }
);

command!(
    prev_class,
    "Go to the start of the previous class or type ([c)",
    |cx| {
        jump(cx.editor, SyntaxObject::Class, false, cx.count_or(1));
    }
);

/// The range of `obj` at `pos` in `doc`. A syntax object needs the
/// document's syntax tree; without one it gives `None`.
pub fn select_object(
    doc: &Document,
    pos: usize,
    obj: TextObject,
    inner: bool,
    count: usize,
) -> Option<OpRange> {
    let TextObject::Syntax(kind) = obj else {
        return select(&doc.text, pos, obj, inner, count);
    };
    let (start, end) = objects::select(doc.syntax.as_ref()?, &doc.text, pos, kind, inner)?;
    Some(OpRange::chars(start, end))
}

/// Move `count` times to the next or previous start of `object`.
fn jump(editor: &mut Editor, object: SyntaxObject, forward: bool, count: usize) {
    let (view, doc) = editor.current();
    let Some(syntax) = doc.syntax.as_ref() else {
        editor.failed = true;
        return editor.set_error("No syntax tree for this buffer");
    };
    let mut pos = view.cursors.primary().pos;
    for _ in 0..count {
        match objects::next_start(syntax, &doc.text, object, pos, forward) {
            Some(next) => pos = next,
            None => break,
        }
    }
    if pos == view.cursors.primary().pos {
        editor.failed = true;
        return;
    }
    editor.push_jump();
    *editor.current_mut().0.cursors.primary_mut() = Cursor::at(pos);
}

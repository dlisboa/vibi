//! Move the cursors with a motion, in normal mode and in the visual modes.
//!
//! Each cursor moves on its own. A motion that fails leaves its cursor
//! where it is. The result is clamped with `MotionCtx::clamp`: in normal
//! mode the cursor is always on a char, and in a visual mode it can also be
//! on the line break after the last char.
//!
//! A jump motion (`G`, `%`, `n`, `'a` …, see `Motion::is_jump`) first adds
//! the old position to the jumplist.

use super::MotionInputs;
use crate::core::motion::{Motion, apply_motion};
use crate::editor::Editor;

/// Move each cursor of the focused view with `motion`.
pub fn move_cursors(editor: &mut Editor, motion: Motion, count: Option<usize>) {
    if let Motion::FindChar(search) = motion {
        editor.last_find = Some(search);
    }
    let inputs = MotionInputs::of(editor);
    let ctx = inputs.ctx();
    if let Motion::Mark { name, .. } = motion
        && !ctx
            .marks
            .iter()
            .any(|(n, _)| *n == name || (name == '`' && *n == '\''))
    {
        editor.set_error("E20: Mark not set");
        editor.failed = true;
        return;
    }
    let primary = *editor.current().0.cursors.primary();
    let jumps = motion.is_jump()
        && apply_motion(&editor.current().1.text, &primary, motion, count, &ctx)
            .is_some_and(|r| r.pos != primary.pos);
    if jumps {
        editor.push_jump();
    }
    let (view, doc) = editor.current_mut();
    let mut moved = false;
    for cursor in view.cursors.iter_mut() {
        if let Some(result) = apply_motion(&doc.text, cursor, motion, count, &ctx) {
            cursor.pos = ctx.clamp(&doc.text, result.pos);
            cursor.want_col = result.want_col;
            moved = true;
        }
    }
    view.cursors.normalize();
    if !moved {
        editor.failed = true;
    }
}

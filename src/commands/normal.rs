//! Normal-mode commands that are not motions or operators.

use crate::command;

command!(
    collapse_cursors,
    "Keep only the primary cursor and clear the message",
    |cx| {
        cx.editor.current_mut().0.cursors.collapse_to_primary();
        cx.editor.inlay_hints_override = false;
        cx.editor.message = None;
    }
);

command!(dot_repeat, "Repeat the last change (.)", |_cx| {
    // The app runs this command itself: it needs the recorded change.
});

command!(
    record_macro,
    "Record keys into a register; q again stops (q{a-z})",
    |_cx| {
        // The app runs this command itself: it records raw keys.
    }
);

command!(
    play_macro,
    "Play the keys in a register; @@ plays the last one, @: the last ex command (@{r})",
    |_cx| {
        // The app runs this command itself: it feeds keys to the event loop.
    }
);

command!(
    repeat_substitute,
    "Repeat the last :s on the cursor line, without its flags (&)",
    |cx| {
        crate::commands::ex::execute(cx.editor, "s");
    }
);

command!(
    write_file,
    "Write the buffer to its file, as :w (<C-s>, in normal and insert mode)",
    |cx| {
        crate::commands::ex::execute(cx.editor, "w");
    }
);

command!(
    alternate_buffer,
    "Show the alternate buffer (<C-^>)",
    |cx| {
        crate::commands::ex::execute(cx.editor, "e#");
    }
);

command!(
    suspend,
    "Suspend vibi and return to the parent shell (<C-z>)",
    |cx| {
        cx.editor
            .ex_requests
            .push(crate::editor::ExRequest::Suspend);
    }
);

//! Window commands: the `<C-w>` keys.
//!
//! The layout tree is in `editor::layout`. These commands change it and
//! the focus. `<C-w>h j k l` find the neighbor by geometry: among the
//! windows on that side, the one that covers the cursor's row (or column).

use crate::command;
use crate::editor::Editor;
use crate::editor::layout::{Dir, Side};

command!(
    split_horizontal,
    "Split the window: the same buffer below (<C-w>s, :sp)",
    |cx| {
        cx.editor.split(Dir::Horizontal, None);
    }
);

command!(
    split_vertical,
    "Split the window: the same buffer on the right (<C-w>v, :vsp)",
    |cx| {
        cx.editor.split(Dir::Vertical, None);
    }
);

command!(
    new_window,
    "Open a new window with an empty buffer (<C-w>n, :new)",
    |cx| {
        let doc = cx.editor.new_scratch_doc();
        cx.editor.split(Dir::Horizontal, Some(doc));
    }
);

command!(
    exchange_window,
    "Exchange this window with the one that had the focus before (<C-w>x)",
    |cx| {
        let editor = &mut *cx.editor;
        let Some(prev) = editor.prev_focus.filter(|p| editor.views.contains_key(p)) else {
            return;
        };
        let current = editor.focus;
        editor.layout.swap(current, prev);
        // The cursor stays at the same place on the screen: the window
        // that is now there gets the focus.
        editor.set_focus(prev);
    }
);

command!(
    close_window,
    "Close the window; the last window quits (<C-w>q, <C-w>c)",
    |cx| {
        if !cx.editor.close_focused() {
            crate::commands::ex::execute(cx.editor, "quit");
        }
    }
);

command!(
    only_window,
    "Close all other windows (<C-w>o, :only)",
    |cx| {
        cx.editor.only();
    }
);

command!(next_window, "Go to the next window (<C-w>w)", |cx| {
    cycle(cx.editor, cx.count_or(1), true);
});

command!(prev_window, "Go to the previous window (<C-w>W)", |cx| {
    cycle(cx.editor, cx.count_or(1), false);
});

command!(
    last_window,
    "Go to the window that had the focus before (<C-w>p)",
    |cx| {
        if let Some(prev) = cx.editor.prev_focus {
            cx.editor.set_focus(prev);
        }
    }
);

command!(window_left, "Go to the window on the left (<C-w>h)", |cx| {
    go(cx.editor, Side::Left);
});

command!(window_down, "Go to the window below (<C-w>j)", |cx| {
    go(cx.editor, Side::Down);
});

command!(window_up, "Go to the window above (<C-w>k)", |cx| {
    go(cx.editor, Side::Up);
});

command!(
    window_right,
    "Go to the window on the right (<C-w>l)",
    |cx| {
        go(cx.editor, Side::Right);
    }
);

command!(
    move_window_left,
    "Move the window to the far left (<C-w>H)",
    |cx| {
        let focus = cx.editor.focus;
        cx.editor.layout.move_to_edge(focus, Side::Left);
    }
);

command!(
    move_window_down,
    "Move the window to the bottom (<C-w>J)",
    |cx| {
        let focus = cx.editor.focus;
        cx.editor.layout.move_to_edge(focus, Side::Down);
    }
);

command!(
    move_window_up,
    "Move the window to the top (<C-w>K)",
    |cx| {
        let focus = cx.editor.focus;
        cx.editor.layout.move_to_edge(focus, Side::Up);
    }
);

command!(
    move_window_right,
    "Move the window to the far right (<C-w>L)",
    |cx| {
        let focus = cx.editor.focus;
        cx.editor.layout.move_to_edge(focus, Side::Right);
    }
);

command!(
    equalize_windows,
    "Make all windows the same size (<C-w>=)",
    |cx| {
        cx.editor.layout.equalize();
    }
);

command!(
    taller,
    "Make the window taller by the count (<C-w>+)",
    |cx| {
        resize(cx.editor, Dir::Horizontal, count(cx.count));
    }
);

command!(
    shorter,
    "Make the window shorter by the count (<C-w>-)",
    |cx| {
        resize(cx.editor, Dir::Horizontal, -count(cx.count));
    }
);

command!(wider, "Make the window wider by the count (<C-w>>)", |cx| {
    resize(cx.editor, Dir::Vertical, count(cx.count));
});

command!(
    narrower,
    "Make the window narrower by the count (<C-w><)",
    |cx| {
        resize(cx.editor, Dir::Vertical, -count(cx.count));
    }
);

command!(
    max_height,
    "Make the window as tall as possible (<C-w>_)",
    |cx| {
        resize(cx.editor, Dir::Horizontal, i32::from(u16::MAX));
    }
);

command!(
    max_width,
    "Make the window as wide as possible (<C-w>|)",
    |cx| {
        resize(cx.editor, Dir::Vertical, i32::from(u16::MAX));
    }
);

fn count(count: Option<usize>) -> i32 {
    i32::try_from(count.unwrap_or(1)).unwrap_or(i32::MAX)
}

fn resize(editor: &mut Editor, dir: Dir, delta: i32) {
    let (focus, area) = (editor.focus, editor.views_area);
    editor.layout.resize(focus, dir, delta, area);
}

/// `<C-w>w` and `<C-w>W`: the next or previous window in layout order.
fn cycle(editor: &mut Editor, steps: usize, forward: bool) {
    let order = editor.layout.views();
    let Some(at) = order.iter().position(|v| *v == editor.focus) else {
        return;
    };
    let n = order.len();
    let next = if forward {
        (at + steps) % n
    } else {
        (at + n - steps % n) % n
    };
    editor.set_focus(order[next]);
}

/// `<C-w>h j k l`.
fn go(editor: &mut Editor, side: Side) {
    let view = editor.current().0;
    let cursor = cursor_cell(editor).unwrap_or((view.area.x, view.area.y));
    if let Some(next) = editor
        .layout
        .neighbor(editor.views_area, editor.focus, side, cursor)
    {
        editor.set_focus(next);
    }
}

/// The screen cell of the focused cursor, from the last layout.
fn cursor_cell(editor: &Editor) -> Option<(u16, u16)> {
    let (view, doc) = editor.current();
    let text = &doc.text;
    let pos = view.cursors.primary().pos.min(text.len_chars());
    let line = text.char_to_line(pos);
    let row = u16::try_from(line.checked_sub(view.top_line)?).ok()?;
    let gutter = crate::editor::view::View::gutter_width_for(doc, &editor.config.options);
    let col = crate::core::width::display_col(
        text,
        line,
        pos - text.line_to_char(line),
        doc.effective_tab_width(&editor.config.options),
    );
    let x = u16::try_from(col.saturating_sub(view.left_col)).ok()?;
    Some((
        view.area.x.saturating_add(gutter).saturating_add(x),
        view.area.y.saturating_add(row),
    ))
}

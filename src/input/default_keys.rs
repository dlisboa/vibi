//! The default key bindings. `user_config.rs` can change them.
//!
//! The generated reference `docs/reference/keys.md` (Task 1.12) lists
//! them with their docs.

use super::keymap::{Action, CharTarget, Keymap, Keymaps};
use crate::commands::{
    Operator, cmdline, comment, diagnostics, edit, help, insert, leader, lsp, marks, multicursor,
    normal, objects, pickers, replace, scroll, search, surround, visual, widen, windows,
};
use crate::core::motion::Motion;
use crate::core::textobject::{SyntaxObject, TextObject};

/// All default keymaps.
pub fn default_keymaps() -> Keymaps {
    let mut maps = Keymaps::default();
    bind_motions(&mut maps.normal);
    bind_motions(&mut maps.operator_pending);
    bind_operators(&mut maps.normal);
    maps.normal
        .bind("<Esc>", Action::Command(&normal::collapse_cursors));
    bind_edits(&mut maps.normal);
    bind_insert_entries(&mut maps.normal);
    bind_scroll_and_search(&mut maps.normal);
    bind_search_motions(&mut maps.operator_pending);
    bind_insert_mode(&mut maps.insert);
    bind_motions(&mut maps.visual);
    bind_text_objects(&mut maps.operator_pending);
    bind_text_objects(&mut maps.visual);
    bind_visual_mode(&mut maps.visual);
    bind_visual_entries(&mut maps.normal);
    bind_leader(&mut maps.normal, &mut maps.visual);
    bind_lsp(&mut maps.normal, &mut maps.insert);
    maps.normal
        .bind("<C-]>", Action::Command(&help::follow_help_tag));
    maps.normal
        .bind("]d", Action::Command(&diagnostics::next_diagnostic));
    maps.normal
        .bind("[d", Action::Command(&diagnostics::prev_diagnostic));
    bind_windows(&mut maps.normal);
    bind_multicursor(&mut maps.normal, &mut maps.visual);
    bind_surround(&mut maps);
    maps
}

/// The surround keys. `s` is the surround operator (`saw)`), `S`
/// surrounds the line. After `d` or `c`, `s` gives `ds` and `cs`. In
/// visual mode, `s` and `S` add the delimiters around the selection and
/// go back to normal mode: neither key changes the text.
fn bind_surround(maps: &mut Keymaps) {
    maps.operator_pending.bind("s", Action::Surround);
    maps.normal.bind("s", Action::Operator(Operator::Surround));
    maps.normal.bind("S", Action::Surround);
    for key in ["s", "S"] {
        maps.visual.bind(
            key,
            Action::AwaitChar(CharTarget::Command(&surround::visual_surround)),
        );
    }
}

/// The motions. Normal mode and operator-pending mode share them.
fn bind_motions(map: &mut Keymap) {
    let motions = [
        ("h", Motion::Left),
        ("<Left>", Motion::Left),
        ("<BS>", Motion::Left),
        ("l", Motion::Right),
        ("<Right>", Motion::Right),
        ("<Space>", Motion::Right),
        ("j", Motion::Down),
        ("<Down>", Motion::Down),
        ("k", Motion::Up),
        ("<Up>", Motion::Up),
        ("w", Motion::WordStart { big: false }),
        ("W", Motion::WordStart { big: true }),
        ("e", Motion::WordEnd { big: false }),
        ("E", Motion::WordEnd { big: true }),
        ("b", Motion::WordBack { big: false }),
        ("B", Motion::WordBack { big: true }),
        ("0", Motion::LineStart),
        ("<Home>", Motion::LineStart),
        ("^", Motion::FirstNonBlank),
        ("$", Motion::LineEnd),
        ("<End>", Motion::LineEnd),
        ("G", Motion::FileEnd),
        ("gg", Motion::FileStart),
        (";", Motion::RepeatFind { reverse: false }),
        (",", Motion::RepeatFind { reverse: true }),
        ("%", Motion::MatchPair),
        ("}", Motion::ParagraphForward),
        ("{", Motion::ParagraphBack),
        (")", Motion::SentenceForward),
        ("(", Motion::SentenceBack),
        ("H", Motion::ScreenTop),
        ("M", Motion::ScreenMiddle),
        ("L", Motion::ScreenBottom),
        ("ge", Motion::WordEndBack { big: false }),
        ("gE", Motion::WordEndBack { big: true }),
        ("gj", Motion::ScreenDown),
        ("gk", Motion::ScreenUp),
        ("g_", Motion::LastNonBlank),
        ("<bar>", Motion::Column),
    ];
    for (keys, motion) in motions {
        map.bind(keys, Action::Motion(motion));
    }
    for (keys, forward, till) in [
        ("f", true, false),
        ("t", true, true),
        ("F", false, false),
        ("T", false, true),
    ] {
        map.bind(keys, Action::AwaitChar(CharTarget::Find { forward, till }));
    }
    map.bind("'", Action::AwaitChar(CharTarget::Mark { exact: false }));
    map.bind("`", Action::AwaitChar(CharTarget::Mark { exact: true }));
    map.label("g", "goto");
}

/// The operators. They wait for a motion.
fn bind_operators(map: &mut Keymap) {
    map.bind("d", Action::Operator(Operator::Delete));
    map.bind("c", Action::Operator(Operator::Change));
    map.bind("y", Action::Operator(Operator::Yank));
    map.bind("g~", Action::Operator(Operator::ToggleCase));
    map.bind("gu", Action::Operator(Operator::Lower));
    map.bind("gU", Action::Operator(Operator::Upper));
    map.bind(">", Action::Operator(Operator::Indent));
    map.bind("<lt>", Action::Operator(Operator::Dedent));
    map.bind("=", Action::Operator(Operator::Reindent));
    map.bind("!", Action::Operator(Operator::Filter));
}

/// The simple edit commands.
fn bind_edits(map: &mut Keymap) {
    let commands = [
        ("x", &edit::delete_char),
        ("<Del>", &edit::delete_char),
        ("X", &edit::delete_char_before),
        ("D", &edit::delete_to_eol),
        ("C", &edit::change_to_eol),
        ("Y", &edit::yank_line),
        ("p", &edit::paste_after),
        ("P", &edit::paste_before),
        ("J", &edit::join_lines),
        ("u", &edit::undo),
        ("<C-r>", &edit::redo),
    ];
    for (keys, command) in commands {
        map.bind(keys, Action::Command(command));
    }
    map.bind(
        "r",
        Action::AwaitChar(CharTarget::Command(&edit::replace_char)),
    );
    let more = [
        ("~", &edit::toggle_case_char),
        ("gJ", &edit::join_lines_raw),
        ("g-", &edit::earlier),
        ("g+", &edit::later),
        ("<C-a>", &edit::increment),
        ("<C-x>", &edit::decrement),
        ("gi", &edit::insert_at_last_insert),
        ("ga", &edit::show_char_code),
        ("gcc", &comment::toggle_comment),
        ("<C-o>", &marks::jump_back),
        ("<Tab>", &marks::jump_forward),
        ("<C-i>", &marks::jump_forward),
        ("*", &search::search_word_forward),
        ("#", &search::search_word_backward),
        ("R", &replace::enter_replace),
        ("&", &normal::repeat_substitute),
        ("<C-s>", &normal::write_file),
        ("<C-^>", &normal::alternate_buffer),
        ("<C-z>", &normal::suspend),
    ];
    for (keys, command) in more {
        map.bind(keys, Action::Command(command));
    }
    map.label("gc", "comment");
    map.bind(
        "m",
        Action::AwaitChar(CharTarget::Command(&marks::set_mark)),
    );
    map.bind(".", Action::Command(&normal::dot_repeat));
    map.bind(
        "q",
        Action::AwaitChar(CharTarget::Command(&normal::record_macro)),
    );
    map.bind(
        "@",
        Action::AwaitChar(CharTarget::Command(&normal::play_macro)),
    );
}

/// The commands that enter insert mode.
fn bind_insert_entries(map: &mut Keymap) {
    let commands = [
        ("i", &insert::insert_before),
        ("<Insert>", &insert::insert_before),
        ("a", &insert::insert_after),
        ("I", &insert::insert_line_start),
        ("A", &insert::insert_line_end),
        ("o", &insert::open_below),
        ("O", &insert::open_above),
    ];
    for (keys, command) in commands {
        map.bind(keys, Action::Command(command));
    }
}

/// Scrolling, search and the command line.
fn bind_scroll_and_search(map: &mut Keymap) {
    let commands = [
        ("<C-d>", &scroll::scroll_half_down),
        ("<C-u>", &scroll::scroll_half_up),
        ("<C-f>", &scroll::scroll_page_down),
        ("<PageDown>", &scroll::scroll_page_down),
        ("<C-b>", &scroll::scroll_page_up),
        ("<PageUp>", &scroll::scroll_page_up),
        ("<C-e>", &scroll::scroll_line_down),
        ("<C-y>", &scroll::scroll_line_up),
        ("zz", &scroll::scroll_cursor_center),
        ("zt", &scroll::scroll_cursor_top),
        ("zb", &scroll::scroll_cursor_bottom),
        ("n", &search::search_next),
        ("N", &search::search_prev),
        (":", &cmdline::open_ex),
    ];
    for (keys, command) in commands {
        map.bind(keys, Action::Command(command));
    }
    map.label("z", "view");
    map.bind("/", Action::Search { forward: true });
    map.bind("?", Action::Search { forward: false });
}

/// Search motions after an operator: `dn`, `d/foo<CR>`.
fn bind_search_motions(map: &mut Keymap) {
    map.bind("n", Action::Motion(Motion::SearchNext { reverse: false }));
    map.bind("N", Action::Motion(Motion::SearchNext { reverse: true }));
    map.bind("/", Action::Search { forward: true });
    map.bind("?", Action::Search { forward: false });
}

/// The special keys of insert mode. Other plain keys insert themselves.
fn bind_insert_mode(map: &mut Keymap) {
    let commands = [
        ("<CR>", &insert::insert_newline),
        ("<C-s>", &normal::write_file),
        ("<BS>", &insert::delete_backward),
        ("<C-h>", &insert::delete_backward),
        ("<Del>", &insert::delete_forward),
        ("<Tab>", &insert::insert_tab),
        ("<C-w>", &insert::delete_word_backward),
        ("<C-u>", &insert::delete_to_line_start),
        ("<Left>", &insert::move_left),
        ("<Right>", &insert::move_right),
        ("<Up>", &insert::move_up),
        ("<Down>", &insert::move_down),
        ("<Home>", &insert::move_line_start),
        ("<End>", &insert::move_line_end),
    ];
    for (keys, command) in commands {
        map.bind(keys, Action::Command(command));
    }
}

/// The keys that start a visual mode from normal mode.
fn bind_visual_entries(map: &mut Keymap) {
    map.bind("v", Action::Command(&visual::visual_char));
    map.bind("V", Action::Command(&visual::visual_line));
    map.bind("<C-v>", Action::Command(&visual::visual_block));
    map.bind("gv", Action::Command(&visual::reselect));
}

/// The keys of the visual modes. The motions are bound separately.
fn bind_visual_mode(map: &mut Keymap) {
    let commands = [
        ("v", &visual::visual_char),
        ("V", &visual::visual_line),
        ("<C-v>", &visual::visual_block),
        ("<Esc>", &visual::visual_exit),
        ("o", &visual::visual_swap_ends),
        ("d", &visual::visual_delete),
        ("x", &visual::visual_delete),
        ("<Del>", &visual::visual_delete),
        ("y", &visual::visual_yank),
        ("c", &visual::visual_change),
        ("u", &visual::visual_lower),
        ("U", &visual::visual_upper),
        ("~", &visual::visual_toggle_case),
        ("J", &visual::visual_join),
        ("p", &visual::visual_paste),
        ("P", &visual::visual_paste),
        ("I", &visual::block_insert),
        ("A", &visual::block_append),
        (">", &visual::visual_indent),
        ("<lt>", &visual::visual_dedent),
        ("=", &visual::visual_reindent),
        ("<C-z>", &normal::suspend),
        ("gq", &visual::visual_format),
        ("gc", &comment::visual_toggle_comment),
    ];
    for (keys, command) in commands {
        map.bind(keys, Action::Command(command));
    }
    map.bind(
        "r",
        Action::AwaitChar(CharTarget::Command(&visual::visual_replace)),
    );
    map.bind(":", Action::Command(&visual::visual_cmdline));
}

/// The text objects, under `i` (inner) and `a` (around).
fn bind_text_objects(map: &mut Keymap) {
    let objects = [
        ("w", TextObject::Word { big: false }),
        ("W", TextObject::Word { big: true }),
        ("s", TextObject::Sentence),
        ("p", TextObject::Paragraph),
        ("f", TextObject::Syntax(SyntaxObject::Function)),
        ("c", TextObject::Syntax(SyntaxObject::Class)),
        ("a", TextObject::Syntax(SyntaxObject::Parameter)),
        ("/", TextObject::Syntax(SyntaxObject::Comment)),
        (
            "(",
            TextObject::Pair {
                open: '(',
                close: ')',
            },
        ),
        (
            ")",
            TextObject::Pair {
                open: '(',
                close: ')',
            },
        ),
        (
            "b",
            TextObject::Pair {
                open: '(',
                close: ')',
            },
        ),
        (
            "[",
            TextObject::Pair {
                open: '[',
                close: ']',
            },
        ),
        (
            "]",
            TextObject::Pair {
                open: '[',
                close: ']',
            },
        ),
        (
            "{",
            TextObject::Pair {
                open: '{',
                close: '}',
            },
        ),
        (
            "}",
            TextObject::Pair {
                open: '{',
                close: '}',
            },
        ),
        (
            "B",
            TextObject::Pair {
                open: '{',
                close: '}',
            },
        ),
        (
            "<lt>",
            TextObject::Pair {
                open: '<',
                close: '>',
            },
        ),
        (
            ">",
            TextObject::Pair {
                open: '<',
                close: '>',
            },
        ),
        ("\"", TextObject::Quote('"')),
        ("'", TextObject::Quote('\'')),
        ("`", TextObject::Quote('`')),
        ("t", TextObject::Tag),
    ];
    for (keys, obj) in objects {
        map.bind(&format!("i{keys}"), Action::TextObject { obj, inner: true });
        map.bind(
            &format!("a{keys}"),
            Action::TextObject { obj, inner: false },
        );
    }
    map.label("i", "inner");
    map.label("a", "around");
}

/// The window commands under `<C-w>`. Each key also works with Ctrl
/// (`<C-w><C-j>`), as in Vim.
fn bind_windows(map: &mut Keymap) {
    let commands = [
        ("s", &windows::split_horizontal),
        ("v", &windows::split_vertical),
        ("n", &windows::new_window),
        ("c", &windows::close_window),
        ("q", &windows::close_window),
        ("o", &windows::only_window),
        ("w", &windows::next_window),
        ("W", &windows::prev_window),
        ("p", &windows::last_window),
        ("x", &windows::exchange_window),
        ("h", &windows::window_left),
        ("j", &windows::window_down),
        ("k", &windows::window_up),
        ("l", &windows::window_right),
        ("H", &windows::move_window_left),
        ("J", &windows::move_window_down),
        ("K", &windows::move_window_up),
        ("L", &windows::move_window_right),
        ("=", &windows::equalize_windows),
        ("+", &windows::taller),
        ("-", &windows::shorter),
        (">", &windows::wider),
        ("<lt>", &windows::narrower),
        ("_", &windows::max_height),
        ("<bar>", &windows::max_width),
    ];
    for (key, command) in commands {
        map.bind(&format!("<C-w>{key}"), Action::Command(command));
        map.bind(&format!("<Space>w{key}"), Action::Command(command));
        if key.chars().count() == 1 && key.chars().all(|c| c.is_ascii_lowercase()) {
            map.bind(&format!("<C-w><C-{key}>"), Action::Command(command));
        }
    }
    map.label("<C-w>", "window");
    map.label("<Space>w", "window");
}

/// The multiple-cursor keys (see `commands::multicursor`).
fn bind_multicursor(normal: &mut Keymap, visual: &mut Keymap) {
    let in_normal = [
        ("<C-n>", &multicursor::select_word_or_next),
        ("<A-n>", &multicursor::select_all_matches),
        ("gC", &multicursor::select_all_matches),
        ("<A-j>", &multicursor::add_cursor_below),
        ("<A-k>", &multicursor::add_cursor_above),
        ("<A-,>", &multicursor::remove_primary_cursor),
    ];
    for (keys, command) in in_normal {
        normal.bind(keys, Action::Command(command));
    }
    let in_visual = [
        ("<C-n>", &multicursor::select_word_or_next),
        ("<C-x>", &multicursor::skip_match),
        ("<C-p>", &multicursor::remove_last_selection),
    ];
    for (keys, command) in in_visual {
        visual.bind(keys, Action::Command(command));
    }
}

/// `<C-9>` and `<A-o>` (widen), `<C-0>` and `<A-i>` (narrow), and the `<Space>` leader. `<Space>` is not a motion in
/// normal and visual mode; `d<Space>` still works.
fn bind_leader(normal: &mut Keymap, visual: &mut Keymap) {
    for map in [&mut *normal, &mut *visual] {
        map.bind("<C-9>", Action::Command(&widen::widen));
        map.bind("<A-o>", Action::Command(&widen::widen));
        map.unbind("<Space>");
        map.label("<Space>", "leader");
        map.bind("<Space>y", Action::Command(&leader::clipboard_yank));
        map.bind("<Space>p", Action::Command(&leader::clipboard_paste));
    }
    visual.bind("<C-0>", Action::Command(&widen::narrow));
    visual.bind("<A-i>", Action::Command(&widen::narrow));
    normal.bind("<Space>/", Action::Command(&pickers::pick_grep));
    normal.bind("<C-l>", Action::Command(&leader::clear_highlight));
    normal.bind("<Space>r", Action::Command(&lsp::rename));
    normal.bind("<Space>a", Action::Command(&lsp::code_actions));
    normal.bind("<Space>k", Action::Command(&lsp::hover));
    normal.bind("<Space>i", Action::Command(&lsp::toggle_inlay_hints));
    normal.bind("<Space>f", Action::Command(&pickers::find_files));
    normal.bind("<Space>b", Action::Command(&pickers::pick_buffers));
    normal.bind("<Space>s", Action::Command(&pickers::pick_symbols));
    normal.bind(
        "<Space>S",
        Action::Command(&pickers::pick_workspace_symbols),
    );
    normal.bind("<Space>d", Action::Command(&pickers::pick_diagnostics));
    normal.bind("<Space>:", Action::Command(&pickers::pick_commands));
    normal.bind("<Space>j", Action::Command(&pickers::pick_jumplist));
    normal.bind("<Space>o", Action::Command(&pickers::pick_recent));
    normal.bind("<Space>u", Action::Command(&pickers::pick_undo));
    normal.bind("<Space>g", Action::Command(&pickers::pick_grep));
}

/// The LSP keys and the quickfix keys. `gr` replaces Vim's virtual
/// replace (ADR 0007), and `gI` is implementation because `gi` stays
/// "insert at the last insert".
fn bind_lsp(normal: &mut Keymap, insert: &mut Keymap) {
    let keys = [
        ("gd", &lsp::goto_definition),
        ("gD", &lsp::goto_declaration),
        ("gy", &lsp::goto_type_definition),
        ("gI", &lsp::goto_implementation),
        ("gr", &lsp::references),
        ("K", &lsp::hover),
        ("]q", &lsp::quickfix_next),
        ("[q", &lsp::quickfix_prev),
    ];
    for (key, command) in keys {
        normal.bind(key, Action::Command(command));
    }
    normal.bind("gq", Action::Operator(Operator::Format));
    let motions = [
        ("]f", &objects::next_function),
        ("[f", &objects::prev_function),
        ("]c", &objects::next_class),
        ("[c", &objects::prev_class),
    ];
    for (key, command) in motions {
        normal.bind(key, Action::Command(command));
    }
    insert.bind("<C-k>", Action::Command(&lsp::signature_help));
}

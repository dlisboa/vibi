//! Commands: the functions that keys run.
//!
//! A `Command` is a named function with a one-line doc. Key bindings
//! point to commands (`&normal::collapse_cursors`), so a wrong name in
//! `user_config.rs` is a compile error. The docs generator (Task 1.12)
//! lists `ALL` with each doc.
//!
//! `execute` runs one `Resolved` command from `input::pending`:
//!
//! ```text
//! Resolution::Command(c)            → (c.run)(&mut Context)
//! Resolution::Motion(m)             → motions::move_cursors
//! Resolution::OperatorMotion(op, m) → operators::operate
//! Resolution::OperatorLine(op)      → operators::operate_lines
//! ```

pub mod cmdline;
pub mod comment;
pub mod diagnostics;
pub mod edit;
pub mod ex;
pub mod format;
pub mod help;
pub mod insert;
pub mod leader;
pub mod lsp;
pub mod marks;
pub mod modifiable;
pub mod motions;
pub mod multicursor;
pub mod normal;
pub mod objects;
pub mod operators;
pub mod pickers;
pub mod replace;
pub mod scroll;
pub mod search;
pub mod surround;
pub mod visual;
pub mod visual_paste;
pub mod widen;
pub mod windows;

use ropey::Rope;

use crate::core::cursor::Cursor;
use crate::core::motion::MotionCtx;
use crate::core::position::{first_non_blank, last_line, visible_line};
use crate::editor::Editor;
use crate::editor::mode::Mode;
use crate::editor::register::YankKind;
use crate::editor::view::{View, limit_scrolloff};
use crate::input::pending::{Resolution, Resolved};

/// The state that a command gets.
#[derive(Debug)]
pub struct Context<'a> {
    /// The editor.
    pub editor: &'a mut Editor,
    /// The count, or `None` if the user typed none.
    pub count: Option<usize>,
    /// The register from `"r`, if any.
    pub register: Option<char>,
    /// The char argument, for commands such as `r{c}`.
    pub char_arg: Option<char>,
    /// The second char argument, for `cs{old}{new}`.
    pub char_arg2: Option<char>,
}

impl Context<'_> {
    /// The count, or `default` if the user typed none.
    pub fn count_or(&self, default: usize) -> usize {
        self.count.unwrap_or(default)
    }
}

/// The signature of a command function.
pub type CommandFn = fn(&mut Context);

/// A named command. Declare one with `command!`.
#[derive(Debug)]
pub struct Command {
    /// The name, as in the source code.
    pub name: &'static str,
    /// A one-line description, for which-key and the reference docs.
    pub doc: &'static str,
    /// The function.
    pub run: CommandFn,
}

impl PartialEq for Command {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
    }
}

impl Eq for Command {}

/// Declare a command:
///
/// ```ignore
/// command!(collapse_cursors, "Keep only the primary cursor", |cx| { … });
/// ```
///
/// This defines `pub static collapse_cursors: Command`. The name is lower
/// case, so that key bindings read as `&normal::collapse_cursors`.
#[macro_export]
macro_rules! command {
    ($name:ident, $doc:literal, |$cx:ident| $body:block) => {
        #[doc = $doc]
        #[allow(non_upper_case_globals)]
        pub static $name: $crate::commands::Command = $crate::commands::Command {
            name: stringify!($name),
            doc: $doc,
            run: {
                fn run($cx: &mut $crate::commands::Context) $body
                run
            },
        };
    };
}

/// An operator: it acts on the text that a motion covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operator {
    /// `d`
    Delete,
    /// `c`
    Change,
    /// `y`
    Yank,
    /// `gu`, visual `u`
    Lower,
    /// `gU`, visual `U`
    Upper,
    /// `g~`, visual `~`
    ToggleCase,
    /// `>`: indent whole lines.
    Indent,
    /// `<`: remove one level of indent from whole lines.
    Dedent,
    /// `=`: set the indent of whole lines to the indent above them.
    Reindent,
    /// `!`: open the command line with the lines as the range, for a
    /// filter command.
    Filter,
    /// `gq`: format the lines with the language server.
    Format,
    /// `s`: add delimiters around the range. The char comes after the
    /// motion (`Editor::op_char`).
    Surround,
}

impl Operator {
    /// A one-line description, for which-key and the reference docs.
    pub fn doc(self) -> &'static str {
        match self {
            Operator::Delete => "Delete (operator)",
            Operator::Change => "Change (operator)",
            Operator::Yank => "Yank (operator)",
            Operator::Lower => "Lowercase (operator)",
            Operator::Upper => "Uppercase (operator)",
            Operator::ToggleCase => "Toggle case (operator)",
            Operator::Indent => "Indent (operator)",
            Operator::Dedent => "Dedent (operator)",
            Operator::Reindent => "Reindent (operator)",
            Operator::Filter => "Filter lines through a shell command (operator)",
            Operator::Format => "Format with the language server (operator)",
            Operator::Surround => "Surround (operator)",
        }
    }

    /// How the operator stores its text in the registers. `None` if it does
    /// not store it.
    pub fn yank_kind(self) -> Option<YankKind> {
        match self {
            Operator::Yank => Some(YankKind::Yank),
            Operator::Delete | Operator::Change => Some(YankKind::Delete),
            _ => None,
        }
    }
}

/// All commands, for the generated reference docs.
pub static ALL: &[&Command] = &[
    &normal::collapse_cursors,
    &normal::dot_repeat,
    &normal::record_macro,
    &normal::play_macro,
    &normal::repeat_substitute,
    &normal::write_file,
    &normal::alternate_buffer,
    &normal::suspend,
    &help::follow_help_tag,
    &lsp::goto_definition,
    &lsp::goto_declaration,
    &lsp::goto_type_definition,
    &lsp::goto_implementation,
    &lsp::references,
    &lsp::hover,
    &lsp::code_actions,
    &lsp::rename,
    &lsp::complete,
    &lsp::signature_help,
    &lsp::toggle_inlay_hints,
    &lsp::quickfix_next,
    &lsp::quickfix_prev,
    &objects::next_function,
    &objects::prev_function,
    &objects::next_class,
    &objects::prev_class,
    &diagnostics::next_diagnostic,
    &diagnostics::prev_diagnostic,
    &widen::widen,
    &widen::narrow,
    &leader::clipboard_yank,
    &leader::clipboard_paste,
    &leader::clear_highlight,
    &pickers::find_files,
    &pickers::pick_buffers,
    &pickers::pick_symbols,
    &pickers::pick_workspace_symbols,
    &pickers::pick_diagnostics,
    &pickers::pick_commands,
    &pickers::pick_jumplist,
    &pickers::pick_recent,
    &pickers::pick_undo,
    &pickers::pick_grep,
    &surround::delete_surround,
    &surround::change_surround,
    &surround::visual_surround,
    &multicursor::select_word_or_next,
    &multicursor::skip_match,
    &multicursor::remove_last_selection,
    &multicursor::select_all_matches,
    &multicursor::add_cursor_below,
    &multicursor::add_cursor_above,
    &multicursor::remove_primary_cursor,
    &visual::visual_cmdline,
    &windows::split_horizontal,
    &windows::split_vertical,
    &windows::new_window,
    &windows::close_window,
    &windows::only_window,
    &windows::next_window,
    &windows::prev_window,
    &windows::last_window,
    &windows::exchange_window,
    &windows::window_left,
    &windows::window_down,
    &windows::window_up,
    &windows::window_right,
    &windows::move_window_left,
    &windows::move_window_down,
    &windows::move_window_up,
    &windows::move_window_right,
    &windows::equalize_windows,
    &windows::taller,
    &windows::shorter,
    &windows::wider,
    &windows::narrower,
    &windows::max_height,
    &windows::max_width,
    &insert::insert_before,
    &insert::insert_after,
    &insert::insert_line_start,
    &insert::insert_line_end,
    &insert::open_below,
    &insert::open_above,
    &insert::insert_newline,
    &insert::delete_backward,
    &insert::delete_forward,
    &insert::insert_tab,
    &insert::delete_word_backward,
    &insert::delete_to_line_start,
    &insert::move_left,
    &insert::move_right,
    &insert::move_up,
    &insert::move_down,
    &insert::move_line_start,
    &insert::move_line_end,
    &scroll::scroll_half_down,
    &scroll::scroll_half_up,
    &scroll::scroll_page_down,
    &scroll::scroll_page_up,
    &scroll::scroll_line_down,
    &scroll::scroll_line_up,
    &scroll::scroll_cursor_center,
    &scroll::scroll_cursor_top,
    &scroll::scroll_cursor_bottom,
    &search::search_next,
    &search::search_prev,
    &cmdline::open_ex,
    &visual::visual_char,
    &visual::visual_line,
    &visual::visual_block,
    &visual::visual_exit,
    &visual::visual_swap_ends,
    &visual::reselect,
    &visual::visual_delete,
    &visual::visual_yank,
    &visual::visual_change,
    &visual::visual_lower,
    &visual::visual_upper,
    &visual::visual_toggle_case,
    &visual::visual_replace,
    &visual::visual_join,
    &visual_paste::visual_paste,
    &visual::block_insert,
    &visual::block_append,
    &edit::delete_char,
    &edit::delete_char_before,
    &edit::delete_to_eol,
    &edit::change_to_eol,
    &edit::yank_line,
    &edit::replace_char,
    &edit::paste_after,
    &edit::paste_before,
    &edit::join_lines,
    &edit::undo,
    &edit::redo,
    &edit::earlier,
    &edit::later,
    &edit::join_lines_raw,
    &edit::toggle_case_char,
    &edit::increment,
    &edit::decrement,
    &edit::insert_at_last_insert,
    &edit::show_char_code,
    &comment::toggle_comment,
    &comment::visual_toggle_comment,
    &marks::set_mark,
    &marks::jump_back,
    &marks::jump_forward,
    &replace::enter_replace,
    &search::search_word_forward,
    &search::search_word_backward,
    &visual::visual_indent,
    &visual::visual_dedent,
    &visual::visual_reindent,
    &visual::visual_format,
];

/// Run a resolved command on the editor. It sets `Editor::register` to
/// the command's register and clears `Editor::failed` first. A command
/// that changes the text fails in a buffer that is not modifiable, and
/// ends visual mode.
pub fn execute(editor: &mut Editor, resolved: Resolved) {
    editor.failed = false;
    if modifiable::changes_text(&resolved.what) && !editor.check_modifiable() {
        visual::exit(editor);
        return;
    }
    editor.register = resolved.register;
    editor.op_char = resolved.char_arg;
    run_resolved(editor, resolved);
    editor.register = None;
    editor.op_char = None;
}

fn run_resolved(editor: &mut Editor, resolved: Resolved) {
    match resolved.what {
        Resolution::Command(command) => {
            let mut cx = Context {
                editor,
                count: resolved.count,
                register: resolved.register,
                char_arg: resolved.char_arg,
                char_arg2: resolved.char_arg2,
            };
            (command.run)(&mut cx);
        }
        Resolution::Motion(motion) => motions::move_cursors(editor, motion, resolved.count),
        Resolution::OperatorMotion(op, motion) => {
            operators::operate(editor, op, motion, resolved.count);
        }
        Resolution::OperatorLine(op) => operators::operate_lines(editor, op, resolved.count),
        Resolution::OperatorObject(op, obj, inner) => {
            operators::operate_object(editor, op, obj, inner, resolved.count);
        }
        Resolution::SelectObject(obj, inner) => {
            visual::select_object(editor, obj, inner, resolved.count);
        }
        Resolution::Search { .. } => cmdline::open(editor, '/'),
    }
}

/// The line of the primary cursor.
pub fn cursor_line(editor: &Editor) -> usize {
    let (view, doc) = editor.current();
    visible_line(&doc.text, view.cursors.primary().pos)
}

/// The first non-blank char of the line that holds `pos`. A position past
/// the last visible line uses the last visible line.
pub fn first_non_blank_at(text: &Rope, pos: usize) -> usize {
    first_non_blank(text, visible_line(text, pos))
}

/// Put the primary cursor on the first non-blank char of `line`. A line past
/// the last visible line means the last visible line.
pub fn cursor_to_line(view: &mut View, text: &Rope, line: usize) {
    let pos = first_non_blank(text, line.min(last_line(text)));
    *view.cursors.primary_mut() = Cursor::at(pos);
}

/// Copies of the editor state that motions need. A `MotionCtx` borrows
/// from it while a command changes the editor.
#[derive(Debug)]
pub struct MotionInputs {
    tab_width: usize,
    last_find: Option<crate::core::motion::CharSearch>,
    search: Option<(crate::core::search::Pattern, bool)>,
    marks: Vec<(char, usize)>,
    view: crate::core::motion::ViewInfo,
    visual: bool,
}

impl MotionInputs {
    /// Copy the inputs from `editor` (focused view and document). The view
    /// is scrolled to the cursor first, so `H`, `M` and `L` see the view
    /// that the user sees after the previous command.
    pub fn of(editor: &mut Editor) -> Self {
        editor.scroll_focused();
        let (view, doc) = editor.current();
        let text_area = view.text_area();
        let height = usize::from(text_area.h);
        let gutter = View::gutter_width_for(doc, &editor.config.options);
        let body_width = usize::from(text_area.w.saturating_sub(gutter));
        Self {
            tab_width: doc.effective_tab_width(&editor.config.options),
            last_find: editor.last_find,
            search: editor
                .search
                .as_ref()
                .map(|s| (s.pattern.clone(), s.forward)),
            marks: doc.marks.iter().collect(),
            visual: matches!(editor.mode, Mode::Visual(_)),
            view: crate::core::motion::ViewInfo {
                top: view.top_line,
                height,
                scrolloff: limit_scrolloff(editor.config.options.scrolloff, height),
                body_width,
                soft_wrap: editor.config.options.soft_wrap,
            },
        }
    }

    /// The motion context that borrows these inputs.
    pub fn ctx(&self) -> MotionCtx<'_> {
        MotionCtx {
            tab_width: self.tab_width,
            last_find: self.last_find,
            search: self.search.as_ref().map(|(p, forward)| (p, *forward)),
            view: Some(self.view),
            marks: &self.marks,
            visual: self.visual,
        }
    }
}

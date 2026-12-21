//! LSP commands. Each one pushes an `LspRequest` (`Editor::lsp_request`);
//! the app sends it after the document sync and handles the reply
//! (`app::lsp_features`). Without a server for the buffer, the message line
//! says so.
//!
//! The quickfix commands are here too, because `gr` fills the list.

use super::cmdline;
use crate::command;
use crate::core::cursor::Cursor;
use crate::editor::Editor;
use crate::editor::lsp_state::{GotoKind, LspRequest};
use crate::editor::quickfix::QuickfixItem;

command!(goto_definition, "Go to the definition (gd)", |cx| {
    cx.editor
        .lsp_request(LspRequest::Goto(GotoKind::Definition));
});

command!(goto_declaration, "Go to the declaration (gD)", |cx| {
    cx.editor
        .lsp_request(LspRequest::Goto(GotoKind::Declaration));
});

command!(
    goto_type_definition,
    "Go to the type definition (gy)",
    |cx| {
        cx.editor
            .lsp_request(LspRequest::Goto(GotoKind::TypeDefinition));
    }
);

command!(goto_implementation, "Go to the implementation (gI)", |cx| {
    cx.editor
        .lsp_request(LspRequest::Goto(GotoKind::Implementation));
});

command!(
    references,
    "List the references in the quickfix list (gr)",
    |cx| {
        cx.editor.lsp_request(LspRequest::References);
    }
);

command!(
    hover,
    "Show the documentation of the symbol under the cursor (K)",
    |cx| {
        cx.editor.lsp_request(LspRequest::Hover);
    }
);

command!(
    code_actions,
    "Show the code actions at the cursor (<Space>a)",
    |cx| {
        cx.editor.lsp_request(LspRequest::CodeActions);
    }
);

command!(
    rename,
    "Rename the symbol under the cursor (<Space>r)",
    |cx| {
        if !cx.editor.has_lsp() {
            return cx.editor.set_error("No language server for this buffer");
        }
        let word = word_under_cursor(cx.editor);
        cmdline::open(cx.editor, 'r');
        let line = &mut cx.editor.cmdline;
        line.label = "rename: ".to_string();
        line.cursor = word.chars().count();
        line.text = word;
    }
);

command!(
    complete,
    "Complete the word with the language server (<C-x><C-o>)",
    |cx| {
        cx.editor.lsp_request(LspRequest::Completion);
    }
);

command!(
    signature_help,
    "Show the signature of the call on the message line (<C-k>)",
    |cx| {
        cx.editor.lsp_request(LspRequest::SignatureHelp);
    }
);

command!(
    toggle_inlay_hints,
    "Temporarily toggle LSP inlay hints without changing 'inlayhints' (<Space>i)",
    |cx| {
        cx.editor.inlay_hints_override = !cx.editor.inlay_hints_override;
        let msg = match (
            cx.editor.inlay_hints_override,
            cx.editor.inlay_hints_active(),
        ) {
            (true, true) => "Inlay hints shown (Esc or <Space>i to hide)",
            (true, false) => "Inlay hints hidden (Esc or <Space>i to restore)",
            (false, true) => "Inlay hints restored",
            (false, false) => "Inlay hints hidden",
        };
        cx.editor.set_info(msg);
    }
);

command!(quickfix_next, "Go to the next quickfix item (]q)", |cx| {
    quickfix_step(cx.editor, cx.count_or(1), true);
});

command!(
    quickfix_prev,
    "Go to the previous quickfix item ([q)",
    |cx| {
        quickfix_step(cx.editor, cx.count_or(1), false);
    }
);

/// The word (letters, digits, `_`) under the cursor.
fn word_under_cursor(editor: &Editor) -> String {
    let (view, doc) = editor.current();
    let text = &doc.text;
    let pos = view.cursors.primary().pos.min(text.len_chars());
    let is_word = |i: usize| {
        i < text.len_chars() && {
            let c = text.char(i);
            c.is_alphanumeric() || c == '_'
        }
    };
    let mut start = pos;
    while start > 0 && is_word(start - 1) {
        start -= 1;
    }
    let mut end = pos;
    while is_word(end) {
        end += 1;
    }
    text.slice(start..end).to_string()
}

/// Move `count` items through the quickfix list and go there.
fn quickfix_step(editor: &mut Editor, count: usize, forward: bool) {
    let len = editor.quickfix.items.len();
    if len == 0 {
        return editor.set_error("E42: No Errors");
    }
    let index = editor.quickfix.index;
    let next = if forward {
        index.saturating_add(count)
    } else {
        index.saturating_sub(count)
    };
    if next >= len || (!forward && index == 0) {
        return editor.set_error("E553: No more items");
    }
    editor.quickfix.index = next;
    jump_to_quickfix(editor);
}

/// Go to the current quickfix item, and show "(n of total) text".
pub fn jump_to_quickfix(editor: &mut Editor) {
    let Some(item) = editor.quickfix.items.get(editor.quickfix.index).cloned() else {
        return;
    };
    jump_to_item(editor, &item);
    let total = editor.quickfix.items.len();
    editor.set_info(format!(
        "({} of {total}) {}",
        editor.quickfix.index + 1,
        item.text
    ));
}

/// Go to a location, opening its file if needed. The jump list gets the
/// old position.
pub fn jump_to_item(editor: &mut Editor, item: &QuickfixItem) {
    editor.with_jump(|editor| go_to_item(editor, item));
}

/// `jump_to_item` without the jump list entry.
fn go_to_item(editor: &mut Editor, item: &QuickfixItem) {
    let shown = editor.current().1.path.as_deref().map(std::path::absolute);
    if shown.and_then(Result::ok).as_deref() != Some(item.path.as_path())
        && let Err(message) = editor.open_path(&item.path)
    {
        return editor.set_error(message);
    }
    let (view, doc) = editor.current_mut();
    let line = item.line.min(crate::core::position::last_line(&doc.text));
    let pos = doc.text.line_to_char(line) + item.col;
    *view.cursors.primary_mut() = Cursor::at(crate::core::position::clamp_normal(&doc.text, pos));
}

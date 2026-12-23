//! Fuzzy picker commands (`<Space>f`, `<Space>b`, `<Space>s`, `<Space>d`, …)
//! and their ex-command equivalents (`:find-file`, `:buffer-picker`, `:symbols`,
//! `:grep`, `:recent`), and the undo tree picker (`:undo`).

use crate::command;
use crate::commands::ex::ExCommand;
use crate::editor::{Editor, PickerRequest};

command!(find_files, "Open the file fuzzy picker (<Space>f)", |cx| {
    cx.editor.picker_request = Some(PickerRequest::Files);
});

command!(
    pick_buffers,
    "Open the buffer fuzzy picker (<Space>b)",
    |cx| {
        cx.editor.picker_request = Some(PickerRequest::Buffers);
    }
);

command!(
    pick_symbols,
    "Open the document symbol picker (<Space>s)",
    |cx| {
        cx.editor.picker_request = Some(PickerRequest::DocumentSymbols);
    }
);

command!(
    pick_workspace_symbols,
    "Open the workspace symbol picker (<Space>S)",
    |cx| {
        cx.editor.picker_request = Some(PickerRequest::WorkspaceSymbols);
    }
);

command!(
    pick_diagnostics,
    "Open the diagnostics picker (<Space>d)",
    |cx| {
        cx.editor.picker_request = Some(PickerRequest::Diagnostics);
    }
);

command!(
    pick_commands,
    "Open the ex-command picker (<Space>:)",
    |cx| {
        cx.editor.picker_request = Some(PickerRequest::ExCommands);
    }
);

command!(pick_jumplist, "Open the jumplist picker (<Space>j)", |cx| {
    cx.editor.picker_request = Some(PickerRequest::Jumplist);
});

command!(
    pick_recent,
    "Open the recent-files picker (<Space>o)",
    |cx| {
        cx.editor.picker_request = Some(PickerRequest::Recent);
    }
);

command!(pick_undo, "Open the undo tree picker (<Space>u)", |cx| {
    cx.editor.picker_request = Some(PickerRequest::UndoTree);
});

command!(
    pick_grep,
    "Search the project for text, live in a picker (<Space>/, <Space>g)",
    |cx| {
        cx.editor.picker_request = Some(PickerRequest::Grep(String::new()));
    }
);

/// Ex commands for opening fuzzy pickers.
pub static EX_PICKER_COMMANDS: &[ExCommand] = &[
    ExCommand::new("find-file", "find-file", |editor, _| {
        pick(editor, PickerRequest::Files)
    })
    .with_doc("Open the file fuzzy picker")
    .with_aliases(&["Files", "file-picker"]),
    ExCommand::new("buffer-picker", "buffer-picker", |editor, _| {
        pick(editor, PickerRequest::Buffers)
    })
    .with_doc("Open the buffer fuzzy picker")
    .with_aliases(&["Buffers"]),
    ExCommand::new("symbols", "symbols", |editor, _| {
        pick(editor, PickerRequest::DocumentSymbols)
    })
    .with_doc("Open the document symbol picker")
    .with_aliases(&["symbol-picker"]),
    ExCommand::new("grep", "gr", |editor, args| {
        pick(editor, PickerRequest::Grep(args.args.trim().to_string()))
    })
    .with_doc("Search the project for text in a live picker: :grep [text]")
    .with_aliases(&["Grep", "global-search"])
    .with_args(),
    ExCommand::new("recent", "recent", |editor, _| {
        pick(editor, PickerRequest::Recent)
    })
    .with_doc("Open the recent-files picker")
    .with_aliases(&["oldfiles"]),
    ExCommand::new("undo", "undo", |editor, _| {
        pick(editor, PickerRequest::UndoTree)
    })
    .with_doc("Open the undo tree picker: preview and go to any text state")
    .with_aliases(&["undotree"]),
];

/// Ask the app to open a picker, as an ex command.
#[expect(
    clippy::unnecessary_wraps,
    reason = "every ex command has the ExFn signature"
)]
fn pick(editor: &mut Editor, request: PickerRequest) -> Result<(), String> {
    editor.picker_request = Some(request);
    Ok(())
}

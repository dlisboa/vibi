//! Ex commands for the language server of the current buffer, and for the
//! quickfix list. The app starts and stops the servers (`ExRequest::Lsp`),
//! because only it holds them.

use super::{ExArgs, ExCommand};
use crate::editor::{Editor, ExRequest, LspAction};

/// The commands of this module, in match order.
pub static COMMANDS: &[ExCommand] = &[
    ExCommand::new("lsp-log", "lsp-log", |editor, args| {
        request(editor, args, LspAction::Log)
    })
    .with_doc("Open the log (stderr) of the language server of this buffer"),
    ExCommand::new("lsp-start", "lsp-start", |editor, args| {
        request(editor, args, LspAction::Start)
    })
    .with_doc("Start the language server of this buffer, if none is running"),
    ExCommand::new("lsp-restart", "lsp-restart", |editor, args| {
        request(editor, args, LspAction::Restart)
    })
    .with_doc("Restart the running language server of this buffer"),
    ExCommand::new("lsp-stop", "lsp-stop", |editor, args| {
        request(editor, args, LspAction::Stop)
    })
    .with_doc("Stop the language server of this buffer"),
    ExCommand::new("format", "form", format)
        .with_doc("Format the buffer with the language server")
        .with_aliases(&["fmt"]),
    ExCommand::new("copen", "cope", copen)
        .with_doc("List the quickfix items")
        .with_aliases(&["quickfix-list"]),
    ExCommand::new("cnext", "cn", |editor, _| {
        run_command(editor, &crate::commands::lsp::quickfix_next)
    })
    .with_doc("Go to the next quickfix item")
    .with_aliases(&["quickfix-next"]),
    ExCommand::new("cprevious", "cp", |editor, _| {
        run_command(editor, &crate::commands::lsp::quickfix_prev)
    })
    .with_doc("Go to the previous quickfix item")
    .with_aliases(&["cprev", "quickfix-prev"]),
];

#[expect(
    clippy::unnecessary_wraps,
    reason = "every ex command has the ExFn signature"
)]
fn request(editor: &mut Editor, _args: &ExArgs, action: LspAction) -> Result<(), String> {
    editor.ex_requests.push(ExRequest::Lsp(action));
    Ok(())
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "every ex command has the ExFn signature"
)]
fn format(editor: &mut Editor, _args: &ExArgs) -> Result<(), String> {
    editor.lsp_request(crate::editor::lsp_state::LspRequest::Format(None));
    Ok(())
}

fn copen(editor: &mut Editor, _args: &ExArgs) -> Result<(), String> {
    if editor.quickfix.items.is_empty() {
        return Err("E42: No Errors".to_string());
    }
    let cwd = std::env::current_dir().unwrap_or_default();
    editor.set_info(editor.quickfix.listing(&cwd));
    Ok(())
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "every ex command has the ExFn signature"
)]
fn run_command(editor: &mut Editor, command: &crate::commands::Command) -> Result<(), String> {
    let mut cx = crate::commands::Context {
        editor,
        count: None,
        register: None,
        char_arg: None,
        char_arg2: None,
    };
    (command.run)(&mut cx);
    Ok(())
}

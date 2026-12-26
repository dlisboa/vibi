//! Ex commands for the language server of the current buffer, and for the
//! quickfix list. The app starts and stops the servers (`ExRequest::Lsp`),
//! because only it holds them.

use super::{ExArgs, ExCommand};
use crate::commands::lsp::quickfix_step;
use crate::editor::{Editor, ExRequest, LspAction};

/// The commands of this module, in match order.
pub static COMMANDS: &[ExCommand] = &[
    ExCommand::new("lsp-log", "lsp-log", |editor, _| {
        request(editor, LspAction::Log)
    })
    .with_doc("Open the log (stderr) of the language server of this buffer"),
    ExCommand::new("lsp-start", "lsp-start", |editor, _| {
        request(editor, LspAction::Start)
    })
    .with_doc("Start the language server of this buffer, if none is running"),
    ExCommand::new("lsp-restart", "lsp-restart", |editor, _| {
        request(editor, LspAction::Restart)
    })
    .with_doc("Restart the running language server of this buffer"),
    ExCommand::new("lsp-stop", "lsp-stop", |editor, _| {
        request(editor, LspAction::Stop)
    })
    .with_doc("Stop the language server of this buffer"),
    ExCommand::new("format", "form", format)
        .with_doc("Format the buffer with the language server")
        .with_aliases(&["fmt"]),
    ExCommand::new("copen", "cope", copen)
        .with_doc("List the quickfix items")
        .with_aliases(&["quickfix-list"]),
    ExCommand::new("cnext", "cn", |editor, _| step(editor, true))
        .with_doc("Go to the next quickfix item")
        .with_aliases(&["quickfix-next"]),
    ExCommand::new("cprevious", "cp", |editor, _| step(editor, false))
        .with_doc("Go to the previous quickfix item")
        .with_aliases(&["cprev", "quickfix-prev"]),
];

fn request(editor: &mut Editor, action: LspAction) -> Result<(), String> {
    editor.ex_requests.push(ExRequest::Lsp(action));
    Ok(())
}

/// The LSP and quickfix commands that the editor runs itself.
pub static FEATURE_COMMANDS: [ExCommand; 4] = [
    ExCommand {
        name: "format",
        abbrev: "form",
        aliases: &["fmt"],
        doc: "Format the buffer with the configured formatter or language server",
        bang: false,
        takes_args: false,
        run: format,
    },
    ExCommand {
        name: "copen",
        abbrev: "cope",
        aliases: &["quickfix-list"],
        doc: "List the quickfix items",
        bang: false,
        takes_args: false,
        run: copen,
    },
    ExCommand {
        name: "cnext",
        abbrev: "cn",
        aliases: &["quickfix-next"],
        doc: "Go to the next quickfix item",
        bang: false,
        takes_args: false,
        run: |editor, _| step(editor, true),
    },
    ExCommand {
        name: "cprevious",
        abbrev: "cp",
        aliases: &["cprev", "quickfix-prev"],
        doc: "Go to the previous quickfix item",
        bang: false,
        takes_args: false,
        run: |editor, _| step(editor, false),
    },
];

fn format(editor: &mut Editor, args: &ExArgs) -> Result<(), String> {
    let range = args.range.map(|r| {
        let text = &editor.current().1.text;
        let op = crate::core::op_range::OpRange::whole_lines(text, r.start, r.end);
        (op.start, op.end)
    });
    let spec = editor
        .current()
        .1
        .language()
        .and_then(|l| crate::commands::format::formatter_for(&editor.config.formatters, l))
        .cloned();
    if let Some(spec) = spec {
        match range {
            Some((start, end)) => {
                crate::commands::format::format_range(editor, &spec, start, end)?;
            }
            None => {
                crate::commands::format::format_buffer(editor, &spec, None)?;
            }
        }
        return Ok(());
    }
    editor.lsp_request(crate::editor::lsp_state::LspRequest::Format(range));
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

/// `:cnext` and `:cprevious`, as `]q` and `[q`.
fn step(editor: &mut Editor, forward: bool) -> Result<(), String> {
    quickfix_step(editor, 1, forward);
    Ok(())
}

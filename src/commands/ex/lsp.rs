//! Ex commands for the language server of the current buffer. The app
//! does the work (`ExRequest::Lsp`), because only it holds the servers.

use super::{ExArgs, ExCommand};
use crate::editor::{Editor, ExRequest, LspAction};

/// The commands of this module, in match order.
pub static COMMANDS: [ExCommand; 4] = [
    ExCommand {
        name: "lsp-log",
        abbrev: "lsp-log",
        aliases: &[],
        doc: "Open the log (stderr) of the language server of this buffer",
        bang: false,
        takes_args: false,
        run: |editor, args| request(editor, args, LspAction::Log),
    },
    ExCommand {
        name: "lsp-start",
        abbrev: "lsp-start",
        aliases: &[],
        doc: "Start the language server of this buffer, if none is running",
        bang: false,
        takes_args: false,
        run: |editor, args| request(editor, args, LspAction::Start),
    },
    ExCommand {
        name: "lsp-restart",
        abbrev: "lsp-restart",
        aliases: &[],
        doc: "Restart the running language server of this buffer",
        bang: false,
        takes_args: false,
        run: |editor, args| request(editor, args, LspAction::Restart),
    },
    ExCommand {
        name: "lsp-stop",
        abbrev: "lsp-stop",
        aliases: &[],
        doc: "Stop the language server of this buffer",
        bang: false,
        takes_args: false,
        run: |editor, args| request(editor, args, LspAction::Stop),
    },
];

#[expect(
    clippy::unnecessary_wraps,
    reason = "every ex command has the ExFn signature"
)]
fn request(editor: &mut Editor, _args: &ExArgs, action: LspAction) -> Result<(), String> {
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
        run: |editor, _| run_command(editor, &crate::commands::lsp::quickfix_next),
    },
    ExCommand {
        name: "cprevious",
        abbrev: "cp",
        aliases: &["cprev", "quickfix-prev"],
        doc: "Go to the previous quickfix item",
        bang: false,
        takes_args: false,
        run: |editor, _| run_command(editor, &crate::commands::lsp::quickfix_prev),
    },
];

fn format(editor: &mut Editor, args: &ExArgs) -> Result<(), String> {
    let range = args.range.map(|r| {
        let text = &editor.current().1.text;
        let op = crate::commands::operators::line_range(text, r.start, r.end);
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

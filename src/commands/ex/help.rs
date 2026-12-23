//! `:help [tag]`. The lookup and the window are in `commands::help`.

use super::{ExArgs, ExCommand};
use crate::editor::Editor;

/// The commands of this module.
pub static COMMANDS: &[ExCommand] = &[ExCommand::new("help", "h", help)
    .with_doc("Show the help for a tag, or the help index")
    .with_args()];

#[expect(
    clippy::unnecessary_wraps,
    reason = "every ex command has the ExFn signature"
)]
fn help(editor: &mut Editor, args: &ExArgs) -> Result<(), String> {
    crate::commands::help::open(editor, &args.args);
    Ok(())
}

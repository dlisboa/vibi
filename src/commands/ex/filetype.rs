//! `:filetype`, and the `ft` words of `:set` (ADR 0014).
//!
//! | Form | Action |
//! |---|---|
//! | `:filetype`, `:set ft`, `:set ft?` | show `filetype=yaml` |
//! | `:filetype yaml`, `:set ft=yaml` | set the language of the buffer |
//! | `:filetype yml`, `:set ft=sh` | the same, with a short name (`known_id`) |
//! | `:filetype detect` | remove the override, detect again |
//!
//! `filetype` is not in `OPTION_SPECS`: the table holds global options in
//! `Options`, and the filetype belongs to the buffer. So `set.rs` gives
//! each word to `set_word` before the table. The work is in
//! `editor/filetype.rs`.

use super::{ExArgs, ExCommand};
use crate::editor::Editor;

/// The command of this module.
pub static COMMANDS: &[ExCommand] = &[ExCommand::new("filetype", "filet", filetype)
    .with_doc("Show or set the filetype of the buffer: :filetype yaml, :filetype detect")
    .with_aliases(&["ft"])
    .with_args()];

/// The argument of `:filetype` that removes the override.
pub const DETECT: &str = "detect";

fn filetype(editor: &mut Editor, args: &ExArgs) -> Result<(), String> {
    let message = match args.args.trim() {
        "" => editor.filetype_text(),
        DETECT => editor.detect_filetype(),
        id => editor.set_filetype(id)?,
    };
    editor.set_info(message);
    Ok(())
}

/// Whether `name` is the filetype option in a `:set` word.
pub fn is_option_name(name: &str) -> bool {
    name == "ft" || name == "filetype"
}

/// Apply the `:set` word `word` if it names the filetype: `ft`,
/// `filetype`, `ft?`, `filetype?` (show), `ft=x`, `filetype=x` (set).
/// Return `None` for any other word. Else the text to show, or the
/// error.
pub fn set_word(editor: &mut Editor, word: &str) -> Option<Result<Option<String>, String>> {
    if let Some((name, id)) = word.split_once('=') {
        if !is_option_name(name) {
            return None;
        }
        if id.is_empty() {
            return Some(Err(format!("E474: Invalid argument: {word}")));
        }
        return Some(editor.set_filetype(id).map(Some));
    }
    is_option_name(word.strip_suffix('?').unwrap_or(word)).then(|| Ok(Some(editor.filetype_text())))
}

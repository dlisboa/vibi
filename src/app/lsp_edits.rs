//! Apply edits from a language server: `WorkspaceEdit` (rename, code
//! actions), `TextEdit[]` (formatting) and completion items.
//!
//! The edits of one document become one changeset, so one `u` undoes
//! them. A file that is not open is read into a new document (not shown);
//! it is then modified, and `:wa` writes it.

use crate::core::changeset::{ChangeSet, Edit};
use crate::core::cursor::Cursors;
use crate::core::position::clamp_normal;
use crate::core::textobject::word_start;
use crate::editor::Editor;
use crate::editor::document::DocId;
use crate::lsp::json::Json;
use crate::lsp::position::{Encoding, position_from_json};
use crate::lsp::protocol::{text_edits, uri_to_path};

/// Apply a `WorkspaceEdit`. Return the number of files that changed.
///
/// # Errors
///
/// A file that cannot be read, or a resource operation (create, rename,
/// delete a file), which vibi does not support.
pub fn apply_workspace_edit(
    editor: &mut Editor,
    edit: &Json,
    enc: Encoding,
) -> Result<usize, String> {
    let mut files = Vec::new();
    if let Some(Json::Obj(changes)) = edit.get("changes") {
        files.extend(
            changes
                .iter()
                .map(|(uri, edits)| (uri.clone(), edits.clone())),
        );
    }
    for change in edit
        .get("documentChanges")
        .and_then(Json::as_arr)
        .unwrap_or_default()
    {
        let uri = change.path(&["textDocument", "uri"]).and_then(Json::as_str);
        let (Some(uri), Some(edits)) = (uri, change.get("edits")) else {
            return Err(
                "vibi cannot create, rename or delete files from the language server".into(),
            );
        };
        files.push((uri.to_string(), edits.clone()));
    }
    let mut changed = 0;
    for (uri, edits) in files {
        let path = uri_to_path(&uri).ok_or_else(|| format!("Not a file: {uri}"))?;
        let doc = editor.load_doc(&path)?;
        if apply_text_edits(editor, doc, edits.as_arr().unwrap_or_default(), enc) {
            changed += 1;
        }
    }
    Ok(changed)
}

/// Apply `edits` to document `doc` as one changeset. Return true if the
/// text changed.
pub fn apply_text_edits(editor: &mut Editor, doc: DocId, edits: &[Json], enc: Encoding) -> bool {
    let Some(document) = editor.docs.get(&doc) else {
        return false;
    };
    let edits = text_edits(edits, &document.text, enc);
    apply_edits(editor, doc, edits)
}

/// Apply sorted, non-overlapping `edits` to `doc`. The cursors of the
/// focused view move with the text; the other views follow in
/// `Editor::sync_views`.
fn apply_edits(editor: &mut Editor, doc: DocId, edits: Vec<Edit>) -> bool {
    if edits.is_empty() {
        return false;
    }
    let focused = editor.current().1.id == doc;
    let Some(document) = editor.docs.get(&doc).filter(|d| d.modifiable) else {
        return false;
    };
    let cs = ChangeSet::from_edits(document.text.len_chars(), edits);
    if focused {
        let normal = !matches!(editor.mode, crate::editor::mode::Mode::Insert);
        let (view, document) = editor.current_mut();
        document.apply(cs, &mut view.cursors);
        if normal {
            for cursor in view.cursors.iter_mut() {
                cursor.pos = clamp_normal(&document.text, cursor.pos);
            }
        }
    } else if let Some(document) = editor.docs.get_mut(&doc) {
        document.apply(cs, &mut Cursors::single(0));
    }
    true
}

/// Apply a completion item in insert mode: replace the word before the
/// cursor (from the start of the item's `textEdit`, or the word start)
/// with its text, and apply its `additionalTextEdits`. The cursor ends
/// after the new text.
pub fn apply_completion(editor: &mut Editor, item: &Json, enc: Encoding) {
    let (view, doc) = editor.current();
    let cursor = view.cursors.primary().pos.min(doc.text.len_chars());
    let text_edit = item.get("textEdit");
    let new_text = text_edit
        .and_then(|e| e.get("newText"))
        .or_else(|| item.get("insertText"))
        .or_else(|| item.get("label"))
        .and_then(Json::as_str)
        .unwrap_or("")
        .to_string();
    let edit_start = text_edit
        .and_then(|e| e.get("range").or_else(|| e.get("replace")))
        .and_then(|r| position_from_json(&doc.text, r.get("start")?, enc));
    let start = edit_start
        .unwrap_or_else(|| word_start(&doc.text, cursor))
        .min(cursor);
    let additional = item
        .get("additionalTextEdits")
        .and_then(Json::as_arr)
        .unwrap_or_default();
    let mut edits = text_edits(additional, &doc.text, enc);
    edits.retain(|e| e.end <= start || e.start >= cursor);
    edits.push(Edit {
        start,
        end: cursor,
        text: Some(new_text),
    });
    edits.sort_by_key(|e| (e.start, e.end));
    let id = doc.id;
    apply_edits(editor, id, edits);
}

//! Apply edits from a language server: `WorkspaceEdit` (rename, code
//! actions), `TextEdit[]` (formatting) and completion items.
//!
//! `WorkspaceEdit` supports `changes` and sequential `documentChanges`,
//! including `create`, `rename` and `delete` resource operations. All URIs
//! and entries are validated before any file or buffer changes. Each text
//! edit batch becomes one changeset, so `u` undoes it. A closed file is
//! loaded into a hidden document (`Editor::load_doc`), and `:wa` writes it.

use std::collections::HashSet;
use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};

use crate::core::changeset::{ChangeSet, Edit};
use crate::core::cursor::Cursors;
use crate::core::position::clamp_normal;
use crate::editor::Editor;
use crate::editor::document::DocId;
use crate::lsp::json::Json;
use crate::lsp::position::{Encoding, position_from_json};
use crate::lsp::protocol::{text_edits, uri_to_path};

/// One parsed step of a `WorkspaceEdit`.
enum WorkspaceChange {
    Text {
        path: PathBuf,
        edits: Vec<Json>,
    },
    Create {
        path: PathBuf,
        overwrite: bool,
        ignore_if_exists: bool,
    },
    Rename {
        old_path: PathBuf,
        new_path: PathBuf,
        overwrite: bool,
        ignore_if_exists: bool,
    },
    Delete {
        path: PathBuf,
        recursive: bool,
        ignore_if_not_exists: bool,
    },
}

/// Apply a `WorkspaceEdit`. Return the number of files that changed.
///
/// # Errors
///
/// Returns an error if an entry or URI is invalid, or if a file operation
/// fails. All entries are validated before any change runs; a filesystem
/// error aborts remaining steps (`failureHandling: "abort"`).
pub fn apply_workspace_edit(
    editor: &mut Editor,
    edit: &Json,
    enc: Encoding,
) -> Result<usize, String> {
    let changes = parse_workspace_changes(edit)?;
    let mut affected = HashSet::new();
    for change in changes {
        apply_change(editor, change, enc, &mut affected)?;
    }
    Ok(affected.len())
}

/// Parse and validate all entries in `edit`. Prefer `documentChanges` over
/// `changes`, per the LSP specification.
fn parse_workspace_changes(edit: &Json) -> Result<Vec<WorkspaceChange>, String> {
    if edit.is_null() {
        return Ok(Vec::new());
    }
    if let Some(doc_changes) = edit.get("documentChanges").filter(|v| !v.is_null()) {
        let items = doc_changes
            .as_arr()
            .ok_or("Invalid documentChanges: expected an array")?;
        return items.iter().map(parse_document_change).collect();
    }
    let Some(changes) = edit.get("changes").filter(|v| !v.is_null()) else {
        return Ok(Vec::new());
    };
    let Json::Obj(entries) = changes else {
        return Err("Invalid changes: expected an object".into());
    };
    entries
        .iter()
        .map(|(uri, edits)| {
            let path = parse_uri_path(uri, false)?;
            let edits = edits
                .as_arr()
                .ok_or_else(|| format!("Invalid edits for {uri}"))?;
            Ok(WorkspaceChange::Text {
                path,
                edits: edits.to_vec(),
            })
        })
        .collect()
}

/// Parse one `documentChanges` entry (`TextDocumentEdit` or resource op).
fn parse_document_change(change: &Json) -> Result<WorkspaceChange, String> {
    let opts = change.get("options");
    match change.get("kind").and_then(Json::as_str) {
        Some("create") => Ok(WorkspaceChange::Create {
            path: parse_uri_field(change, "uri", true)?,
            overwrite: opt_bool(opts, "overwrite"),
            ignore_if_exists: opt_bool(opts, "ignoreIfExists"),
        }),
        Some("rename") => Ok(WorkspaceChange::Rename {
            old_path: parse_uri_field(change, "oldUri", true)?,
            new_path: parse_uri_field(change, "newUri", true)?,
            overwrite: opt_bool(opts, "overwrite"),
            ignore_if_exists: opt_bool(opts, "ignoreIfExists"),
        }),
        Some("delete") => Ok(WorkspaceChange::Delete {
            path: parse_uri_field(change, "uri", true)?,
            recursive: opt_bool(opts, "recursive"),
            ignore_if_not_exists: opt_bool(opts, "ignoreIfNotExists"),
        }),
        Some(other) => Err(format!("Unsupported resource operation: {other}")),
        None => parse_text_document_edit(change),
    }
}

fn parse_text_document_edit(change: &Json) -> Result<WorkspaceChange, String> {
    let uri = change
        .path(&["textDocument", "uri"])
        .and_then(Json::as_str)
        .ok_or("Invalid documentChange: missing textDocument.uri")?;
    let edits = change
        .get("edits")
        .and_then(Json::as_arr)
        .ok_or("Invalid documentChange: missing edits")?;
    Ok(WorkspaceChange::Text {
        path: parse_uri_path(uri, false)?,
        edits: edits.to_vec(),
    })
}

fn parse_uri_field(obj: &Json, key: &str, resource_op: bool) -> Result<PathBuf, String> {
    let uri = obj
        .get(key)
        .and_then(Json::as_str)
        .ok_or_else(|| format!("Invalid resource operation: missing {key}"))?;
    parse_uri_path(uri, resource_op)
}

/// Decode `uri` and reject non-file URIs, parent-dir traversal (`..`), and
/// the filesystem root for resource operations.
fn parse_uri_path(uri: &str, resource_op: bool) -> Result<PathBuf, String> {
    let path = uri_to_path(uri).ok_or_else(|| format!("Not a valid file URI: {uri}"))?;
    let has_parent_dir = path.components().any(|c| matches!(c, Component::ParentDir));
    if !path.is_absolute() || has_parent_dir || (resource_op && path.parent().is_none()) {
        return Err(format!("Unsafe file path: {uri}"));
    }
    Ok(path)
}

fn opt_bool(opts: Option<&Json>, key: &str) -> bool {
    opts.and_then(|o| o.get(key))
        .and_then(Json::as_bool)
        .unwrap_or(false)
}

fn apply_change(
    editor: &mut Editor,
    change: WorkspaceChange,
    enc: Encoding,
    changed: &mut HashSet<PathBuf>,
) -> Result<(), String> {
    match change {
        WorkspaceChange::Text { path, edits } => {
            let doc = editor.load_doc(&path)?;
            if apply_text_edits(editor, doc, &edits, enc) {
                changed.insert(path);
            }
        }
        WorkspaceChange::Create {
            path,
            overwrite,
            ignore_if_exists,
        } => {
            if apply_create_file(editor, &path, overwrite, ignore_if_exists)? {
                changed.insert(path);
            }
        }
        WorkspaceChange::Rename {
            old_path,
            new_path,
            overwrite,
            ignore_if_exists,
        } => {
            if apply_rename_file(editor, &old_path, &new_path, overwrite, ignore_if_exists)? {
                changed.remove(&old_path);
                changed.insert(new_path);
            }
        }
        WorkspaceChange::Delete {
            path,
            recursive,
            ignore_if_not_exists,
        } => {
            if apply_delete_file(editor, &path, recursive, ignore_if_not_exists)? {
                changed.insert(path);
            }
        }
    }
    Ok(())
}

/// Create `path` on disk and load or clear its document. `overwrite` wins
/// over `ignore_if_exists`.
fn apply_create_file(
    editor: &mut Editor,
    path: &Path,
    overwrite: bool,
    ignore_if_exists: bool,
) -> Result<bool, String> {
    if let Some(meta) = optional_metadata(path)? {
        if !overwrite {
            return if ignore_if_exists {
                Ok(false)
            } else {
                Err(format!("File already exists: {}", path.display()))
            };
        }
        if meta.is_dir() {
            return Err(format!("Cannot overwrite directory: {}", path.display()));
        }
    } else {
        create_parent_dirs(path)?;
    }
    fs::write(path, b"").map_err(|e| format!("Cannot create {}: {e}", path.display()))?;
    sync_created_doc(editor, path)?;
    Ok(true)
}

fn sync_created_doc(editor: &mut Editor, path: &Path) -> Result<(), String> {
    if let Some(id) = editor.find_doc_by_path(path) {
        let len = editor.docs.get(&id).map_or(0, |d| d.text.len_chars());
        if len > 0 {
            let clear = Edit {
                start: 0,
                end: len,
                text: Some(String::new()),
            };
            apply_edits(editor, id, vec![clear]);
        }
        if let Some(doc) = editor.docs.get_mut(&id) {
            doc.mark_saved();
            doc.set_path(path.to_path_buf());
        }
        return Ok(());
    }
    editor.load_doc(path)?;
    Ok(())
}

/// Rename `old_path` to `new_path` on disk and update open buffers in
/// place so views, cursors and marks keep the same `DocId`.
fn apply_rename_file(
    editor: &mut Editor,
    old_path: &Path,
    new_path: &Path,
    overwrite: bool,
    ignore_if_exists: bool,
) -> Result<bool, String> {
    if old_path == new_path {
        return Ok(false);
    }
    let old_meta = optional_metadata(old_path)?;
    let open_docs = editor.docs_under_path(old_path);
    if old_meta.is_none() && open_docs.is_empty() {
        return Err(format!("File does not exist: {}", old_path.display()));
    }
    if !check_rename_target(
        editor,
        old_meta.as_ref(),
        new_path,
        overwrite,
        ignore_if_exists,
    )? {
        return Ok(false);
    }
    if old_meta.is_some() {
        create_parent_dirs(new_path)?;
        fs::rename(old_path, new_path).map_err(|e| {
            format!(
                "Cannot rename {} to {}: {e}",
                old_path.display(),
                new_path.display()
            )
        })?;
    }
    update_renamed_docs(editor, old_path, new_path, &open_docs)?;
    Ok(true)
}

/// Check whether `new_path` can be renamed onto. Return `Ok(false)` when
/// `ignore_if_exists` skips the rename.
fn check_rename_target(
    editor: &Editor,
    old_meta: Option<&fs::Metadata>,
    new_path: &Path,
    overwrite: bool,
    ignore_if_exists: bool,
) -> Result<bool, String> {
    let new_meta = optional_metadata(new_path)?;
    // Case-only renames on case-insensitive macOS filesystems share one inode.
    let same_file = matches!((old_meta, &new_meta), (Some(a), Some(b)) if same_inode(a, b));
    let exists = !same_file && (new_meta.is_some() || editor.find_doc_by_path(new_path).is_some());
    if !exists {
        return Ok(true);
    }
    if !overwrite {
        return if ignore_if_exists {
            Ok(false)
        } else {
            Err(format!("Target already exists: {}", new_path.display()))
        };
    }
    if new_meta.as_ref().is_some_and(fs::Metadata::is_dir) && old_meta.is_none_or(|m| !m.is_dir()) {
        return Err(format!(
            "Cannot overwrite directory: {}",
            new_path.display()
        ));
    }
    Ok(true)
}

fn update_renamed_docs(
    editor: &mut Editor,
    old_path: &Path,
    new_path: &Path,
    open_docs: &[(DocId, PathBuf)],
) -> Result<(), String> {
    if open_docs.is_empty() {
        if let Some(target_id) = editor.find_doc_by_path(new_path) {
            editor.reload(target_id)?;
        }
        return Ok(());
    }
    let old_abs = std::path::absolute(old_path).unwrap_or_else(|_| old_path.to_path_buf());
    for (doc_id, doc_abs) in open_docs {
        let dest = match doc_abs.strip_prefix(&old_abs) {
            Ok(rel) if !rel.as_os_str().is_empty() => new_path.join(rel),
            _ => new_path.to_path_buf(),
        };
        if let Some(conflict) = editor.find_doc_by_path(&dest).filter(|id| id != doc_id) {
            editor.replace_doc_in_views(conflict, *doc_id);
        }
        if let Some(doc) = editor.docs.get_mut(doc_id) {
            doc.set_path(dest);
        }
    }
    Ok(())
}

/// Delete `path` from disk and close any open documents at or inside it.
fn apply_delete_file(
    editor: &mut Editor,
    path: &Path,
    recursive: bool,
    ignore_if_not_exists: bool,
) -> Result<bool, String> {
    let Some(meta) = optional_metadata(path)? else {
        return if ignore_if_not_exists {
            Ok(false)
        } else {
            Err(format!("File does not exist: {}", path.display()))
        };
    };
    if meta.is_dir() {
        let res = if recursive {
            fs::remove_dir_all(path)
        } else {
            fs::remove_dir(path)
        };
        res.map_err(|e| format!("Cannot delete directory {}: {e}", path.display()))?;
    } else {
        fs::remove_file(path).map_err(|e| format!("Cannot delete {}: {e}", path.display()))?;
    }
    for (id, _) in editor.docs_under_path(path) {
        editor.delete_doc(id);
    }
    Ok(true)
}

fn optional_metadata(path: &Path) -> Result<Option<fs::Metadata>, String> {
    match fs::symlink_metadata(path) {
        Ok(meta) => Ok(Some(meta)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("Cannot access {}: {e}", path.display())),
    }
}

fn create_parent_dirs(path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Cannot create directory {}: {e}", parent.display()))?;
    }
    Ok(())
}

fn same_inode(a: &fs::Metadata, b: &fs::Metadata) -> bool {
    a.dev() == b.dev() && a.ino() == b.ino()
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

fn word_start(text: &ropey::Rope, pos: usize) -> usize {
    let mut start = pos;
    while start > 0 && {
        let c = text.char(start - 1);
        c.is_alphanumeric() || c == '_'
    } {
        start -= 1;
    }
    start
}

//! LSP messages: builders for what vibi sends, and readers for what it
//! gets. Only the fields that vibi uses are here.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use ropey::Rope;

use super::json::Json;
use super::position::{Encoding, range_from_json, range_json};
use crate::core::changeset::{ChangeSet, Edit, Op};
use crate::editor::lsp_state::{Diagnostic, Severity};
use crate::obj;

/// A request: `{"jsonrpc":"2.0","id":…,"method":…,"params":…}`.
pub fn request(id: u64, method: &str, params: Json) -> Json {
    obj! { "jsonrpc" => "2.0", "id" => id, "method" => method, "params" => params }
}

/// A notification: a message without an id.
pub fn notification(method: &str, params: Json) -> Json {
    obj! { "jsonrpc" => "2.0", "method" => method, "params" => params }
}

/// A reply to a request of the server, for example
/// `workspace/configuration`.
pub fn response(id: &Json, result: Json) -> Json {
    obj! { "jsonrpc" => "2.0", "id" => id.clone(), "result" => result }
}

/// The `file://` URI of an absolute path. Bytes outside the unreserved
/// set and `/` are percent-encoded.
pub fn path_to_uri(path: &Path) -> String {
    let mut uri = String::from("file://");
    for &b in path.to_string_lossy().as_bytes() {
        if b.is_ascii_alphanumeric() || b"/-._~".contains(&b) {
            uri.push(char::from(b));
        } else {
            let _ = write!(uri, "%{b:02X}");
        }
    }
    uri
}

/// The path of a `file://` URI. Accepts empty and `localhost`
/// authorities, requires an absolute path, and rejects query or fragment
/// delimiters, NUL bytes and malformed percent-escapes.
pub fn uri_to_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let rest = rest.strip_prefix("localhost").unwrap_or(rest);
    if !rest.starts_with('/') || rest.contains(['?', '#']) {
        return None;
    }
    let mut bytes = Vec::with_capacity(rest.len());
    let mut iter = rest.bytes();
    while let Some(b) = iter.next() {
        let decoded = if b == b'%' {
            let hex = [iter.next()?, iter.next()?];
            u8::from_str_radix(std::str::from_utf8(&hex).ok()?, 16).ok()?
        } else {
            b
        };
        if decoded == 0 {
            return None;
        }
        bytes.push(decoded);
    }
    String::from_utf8(bytes).ok().map(PathBuf::from)
}

/// The params of `initialize`.
pub fn initialize_params(root: &Path, init_options: Option<&Json>) -> Json {
    let sync = obj! { "didSave" => true, "dynamicRegistration" => false };
    let text_document = obj! {
        "synchronization" => sync,
        "publishDiagnostics" => obj! { "relatedInformation" => false },
        "hover" => obj! { "contentFormat" => vec!["plaintext", "markdown"] },
        "completion" => obj! { "completionItem" => obj! { "snippetSupport" => false } },
        "rename" => obj! { "prepareSupport" => false },
    };
    let workspace_edit = obj! {
        "documentChanges" => true,
        "resourceOperations" => vec!["create", "rename", "delete"],
        "failureHandling" => "abort",
    };
    let capabilities = obj! {
        "general" => obj! { "positionEncodings" => vec!["utf-32", "utf-16"] },
        "textDocument" => text_document,
        "workspace" => obj! { "workspaceEdit" => workspace_edit },
        "window" => obj! { "workDoneProgress" => true },
    };
    let name = root
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let folder = obj! { "uri" => path_to_uri(root), "name" => name };
    obj! {
        "processId" => std::process::id(),
        "clientInfo" => obj! { "name" => "vibi", "version" => crate::VERSION },
        "rootUri" => path_to_uri(root),
        "workspaceFolders" => vec![folder],
        "capabilities" => capabilities,
        "initializationOptions" => init_options.cloned(),
    }
}

/// The `textDocument` of `didOpen`.
pub fn text_document_item(uri: &str, language: &str, version: i64, text: &Rope) -> Json {
    obj! { "uri" => uri, "languageId" => language, "version" => version, "text" => text.to_string() }
}

/// A `{ "uri": … }` identifier.
pub fn doc_id(uri: &str) -> Json {
    obj! { "uri" => uri }
}

/// The incremental content changes of `cs`, which applies to `old`.
///
/// The server applies the changes in order, each to the result of the
/// one before. The edits go from the end of the text to the start, so the
/// positions of each edit are still positions in `old`.
pub fn changeset_to_lsp_edits(cs: &ChangeSet, old: &Rope, enc: Encoding) -> Vec<Json> {
    let mut edits = Vec::new();
    let mut at = 0;
    for op in cs.ops() {
        match op {
            Op::Retain(n) => at += n,
            Op::Delete(n) => {
                edits.push((at, at + n, String::new()));
                at += n;
            }
            Op::Insert(s) => match edits.last_mut() {
                Some((_, end, text)) if *end == at => text.push_str(s),
                _ => edits.push((at, at, s.clone())),
            },
        }
    }
    let change = |(start, end, text): (usize, usize, String)| {
        obj! { "range" => range_json(old, start, end, enc), "text" => text }
    };
    edits.into_iter().rev().map(change).collect()
}

/// The diagnostics of a `publishDiagnostics`, with ranges in `text`.
pub fn diagnostics_from(params: &Json, text: &Rope, enc: Encoding) -> Vec<Diagnostic> {
    let items = params
        .get("diagnostics")
        .and_then(Json::as_arr)
        .unwrap_or_default();
    let mut out: Vec<Diagnostic> = items
        .iter()
        .filter_map(|d| diagnostic(d, text, enc))
        .collect();
    out.sort_by_key(|d| (d.range.0, d.severity));
    out
}

fn diagnostic(d: &Json, text: &Rope, enc: Encoding) -> Option<Diagnostic> {
    let range = range_from_json(text, d.get("range")?, enc)?;
    let code = d
        .get("code")
        .map(|c| c.as_str().map_or_else(|| c.to_string(), str::to_string));
    Some(Diagnostic {
        range,
        severity: Severity::from_lsp(d.get("severity").and_then(Json::as_i64)),
        message: d.get("message")?.as_str()?.to_string(),
        source: d.get("source").and_then(Json::as_str).map(str::to_string),
        code,
    })
}

/// `{ textDocument, position }` for the char `pos` of `text`.
pub fn text_document_position(uri: &str, text: &Rope, pos: usize, enc: Encoding) -> Json {
    obj! { "textDocument" => doc_id(uri), "position" => super::position::position_json(text, pos, enc) }
}

/// The `TextEdit`s of a reply as edits of `text`, sorted by start. An edit
/// that overlaps the one before it is dropped.
pub fn text_edits(edits: &[Json], text: &Rope, enc: Encoding) -> Vec<Edit> {
    let mut out: Vec<Edit> = edits
        .iter()
        .filter_map(|e| {
            let (start, end) = range_from_json(text, e.get("range")?, enc)?;
            let new_text = e.get("newText")?.as_str()?.to_string();
            Some(Edit {
                start,
                end,
                text: Some(new_text),
            })
        })
        .collect();
    out.sort_by_key(|e| (e.start, e.end));
    let mut last_end = 0;
    out.retain(|e| {
        let keep = e.start >= last_end;
        last_end = last_end.max(e.end);
        keep
    });
    out
}

/// The `(uri, range)` of each location in a goto or references reply: a
/// `Location`, a list of them, or a list of `LocationLink`s.
pub fn locations(result: &Json) -> Vec<(String, Json)> {
    let one = |l: &Json| -> Option<(String, Json)> {
        let uri = l
            .get("uri")
            .or_else(|| l.get("targetUri"))?
            .as_str()?
            .to_string();
        let range = l
            .get("range")
            .or_else(|| l.get("targetSelectionRange"))?
            .clone();
        Some((uri, range))
    };
    match result {
        Json::Arr(items) => items.iter().filter_map(one).collect(),
        Json::Obj(_) => one(result).into_iter().collect(),
        _ => Vec::new(),
    }
}

/// The Markdown text of a hover reply. Code fences stay, so the popup
/// can highlight the code. A `MarkedString` with a `language` becomes a
/// fenced block in that language.
pub fn hover_text(result: &Json) -> String {
    let contents = result.get("contents").unwrap_or(&Json::Null);
    let part = |c: &Json| -> String {
        if let Some(s) = c.as_str() {
            return s.to_string();
        }
        let value = c.get("value").and_then(Json::as_str).unwrap_or("");
        match c.get("language").and_then(Json::as_str) {
            Some(lang) => format!("```{lang}\n{value}\n```"),
            None => value.to_string(),
        }
    };
    let text = match contents {
        Json::Arr(items) => items.iter().map(part).collect::<Vec<_>>().join("\n\n"),
        other => part(other),
    };
    text.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changeset_to_incremental_edits_multi() {
        let old = Rope::from_str("foo\nbar foo\n");
        let edit = |start, end, text: &str| Edit {
            start,
            end,
            text: Some(text.to_string()),
        };
        let cs = ChangeSet::from_edits(12, [edit(0, 3, "quux"), edit(8, 11, "quux")]);
        let edits = changeset_to_lsp_edits(&cs, &old, Encoding::Utf32);
        let shown: Vec<String> = edits.iter().map(Json::to_string).collect();
        assert_eq!(
            shown,
            [
                r#"{"range":{"start":{"line":1,"character":4},"end":{"line":1,"character":7}},"text":"quux"}"#,
                r#"{"range":{"start":{"line":0,"character":0},"end":{"line":0,"character":3}},"text":"quux"}"#,
            ]
        );
        let mut text = old.to_string();
        for e in &edits {
            let r = e.get("range").expect("range");
            let (s, t) = range_from_json(&Rope::from_str(&text), r, Encoding::Utf32).expect("ok");
            let (bs, bt) = (
                Rope::from_str(&text).char_to_byte(s),
                Rope::from_str(&text).char_to_byte(t),
            );
            text.replace_range(bs..bt, e.get("text").and_then(Json::as_str).expect("text"));
        }
        assert_eq!(text, "quux\nbar quux\n");
    }

    #[test]
    fn uri_roundtrip() {
        let path = Path::new("/tmp/a b/é#1?2%3.rs");
        let uri = path_to_uri(path);
        assert_eq!(uri, "file:///tmp/a%20b/%C3%A9%231%3F2%253.rs");
        assert_eq!(uri_to_path(&uri).as_deref(), Some(path));
        assert_eq!(
            uri_to_path("file://localhost/tmp/a%20b/%c3%a9.rs").as_deref(),
            Some(Path::new("/tmp/a b/é.rs"))
        );
    }

    #[test]
    fn uri_rejects_invalid_and_non_file() {
        for bad in [
            "http://example.com/a.rs",
            "untitled:Untitled-1",
            "file://",
            "file://remote/a.rs",
            "file://relative/a.rs",
            "file:///tmp/a%00b.rs",
            "file:///tmp/a%2",
            "file:///tmp/a%ZZ.rs",
            "file:///tmp/a.rs?query=1",
            "file:///tmp/a.rs#frag",
        ] {
            assert_eq!(uri_to_path(bad), None, "{bad}");
        }
    }

    #[test]
    fn hover_text_keeps_code_fences() {
        let value = "```rust\nvibi::config\n```\n\n---\n\nAll configuration.";
        let reply = obj! { "contents" => obj! { "kind" => "markdown", "value" => value } };
        assert_eq!(hover_text(&reply), value);
    }

    #[test]
    fn hover_text_fences_a_marked_string() {
        let item = obj! { "language" => "rust", "value" => "fn main()" };
        let reply = obj! { "contents" => Json::Arr(vec![item, Json::from("Docs.")]) };
        assert_eq!(hover_text(&reply), "```rust\nfn main()\n```\n\nDocs.");
    }
}

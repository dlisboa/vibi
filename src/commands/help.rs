//! `:help`: find the help file for a tag and show it in a help window.
//!
//! The files come from `crate::help` (the packed `help/` directory). This
//! module gives them their tags:
//!
//! | Source | Tags | File |
//! |---|---|---|
//! | the front matter of a file | as written | that file |
//! | a topic, `topics/lsp.md` | `lsp` | that file |
//! | an ex command | `:bdelete`, `:bd`, each alias | `ex/bdelete.md` |
//! | an option | `'tabstop'`, `'ts'` | `options/tabstop.md` |
//! | a key in normal mode | `dd`, `<C-w>s` | the file of its action (`action_path`) |
//! | a key in visual, insert, operator-pending mode | `v_S`, `i_<C-r>`, `o_iw` | the same |
//!
//! The key tags come from the live keymaps, so a key that
//! `user_config.rs` binds finds the help of its command.
//!
//! `lookup` tries the query as typed, then as an ex command, an option and
//! a key in each mode, then a case-insensitive match, then the shortest
//! tag that starts with it: `:help bd` finds `:bd`.

use super::ex::{EX_COMMANDS, set::OPTION_SPECS};
use crate::command;
use crate::core::cursor::Cursor;
use crate::core::position::{Pos, char_to_pos};
use crate::editor::Editor;
use crate::editor::document::DocId;
use crate::editor::layout::Dir;
use crate::help::{HelpFile, file, files};
use crate::input::keymap::{Action, CharTarget, Keymap, Keymaps};
use crate::input::notation::parse_keys;

command!(
    follow_help_tag,
    "In a help window: show the help of the |tag| under the cursor (<C-]>)",
    |cx| {
        match tag_under_cursor(cx.editor) {
            Some(tag) => open(cx.editor, &tag),
            None => cx.editor.set_error("E426: No tag under the cursor"),
        }
    }
);

/// A tag and the path of its file.
pub type Tag = (String, String);

/// All tags, sorted by tag.
pub fn tags(keys: &Keymaps) -> Vec<Tag> {
    let mut out: Vec<Tag> = Vec::new();
    for f in files() {
        out.extend(f.tags.iter().map(|t| (t.clone(), f.path.clone())));
        if let Some(topic) = f
            .path
            .strip_prefix("topics/")
            .and_then(|p| p.strip_suffix(".md"))
        {
            out.push((topic.to_string(), f.path.clone()));
        }
    }
    for c in EX_COMMANDS.iter() {
        let path = ex_path(c.name);
        let names = [c.name, c.abbrev]
            .into_iter()
            .chain(c.aliases.iter().copied());
        out.extend(names.map(|n| (format!(":{n}"), path.clone())));
    }
    for o in &OPTION_SPECS {
        let path = format!("options/{}.md", o.name);
        out.extend([o.name, o.short].map(|n| (format!("'{n}'"), path.clone())));
    }
    let modes = [
        ("", &keys.normal),
        ("v_", &keys.visual),
        ("o_", &keys.operator_pending),
        ("i_", &keys.insert),
    ];
    for (prefix, map) in modes {
        out.extend(key_tags(prefix, map));
    }
    out.sort();
    out.dedup_by(|a, b| a.0 == b.0);
    out
}

/// The tags of the bindings of `map`, with the mode `prefix`.
fn key_tags(prefix: &str, map: &Keymap) -> Vec<Tag> {
    let tag = |(keys, action): (Vec<crate::input::key::KeyEvent>, Action)| {
        let notation: String = keys.iter().map(ToString::to_string).collect();
        Some((format!("{prefix}{notation}"), action_path(&action)?))
    };
    map.bindings().into_iter().filter_map(tag).collect()
}

/// The help file of the ex command `name`. The names that are symbols get
/// a word: `:!` is `ex/bang.md`.
pub fn ex_path(name: &str) -> String {
    let stem = match name {
        "!" => "bang",
        "&" => "ampersand",
        "<" => "lt",
        ">" => "gt",
        other => other,
    };
    format!("ex/{stem}.md")
}

/// The help file of an action, by the name of what it runs.
pub fn action_path(action: &Action) -> Option<String> {
    Some(match action {
        Action::Command(c)
        | Action::AwaitChar(CharTarget::Command(c) | CharTarget::TwoChars(c)) => {
            format!("commands/{}.md", c.name)
        }
        Action::Motion(m) => format!("motions/{}.md", kebab(&format!("{m:?}"))),
        Action::AwaitChar(CharTarget::Find { .. }) => "motions/find-char.md".to_string(),
        Action::AwaitChar(CharTarget::Mark { .. }) => "motions/mark.md".to_string(),
        Action::Operator(op) => format!("operators/{}.md", kebab(&format!("{op:?}"))),
        Action::TextObject { obj, .. } => format!("objects/{}.md", kebab(&format!("{obj:?}"))),
        Action::Search { .. } => "motions/search.md".to_string(),
        Action::Surround => "topics/surround.md".to_string(),
    })
}

/// `WordStart { big: false }` → `word-start`: the variant name in kebab
/// case.
fn kebab(debug: &str) -> String {
    let name = debug
        .split(|c: char| !c.is_alphanumeric())
        .next()
        .unwrap_or("");
    let mut out = String::new();
    for (i, c) in name.chars().enumerate() {
        if c.is_uppercase() && i > 0 {
            out.push('-');
        }
        out.extend(c.to_lowercase());
    }
    out
}

/// The path of the file for `query`. An empty query is the index.
pub fn lookup(tags: &[Tag], query: &str) -> Option<String> {
    let query = query.trim();
    if query.is_empty() {
        return Some("index.md".to_string());
    }
    let exact = |t: &str| {
        tags.binary_search_by(|(tag, _)| tag.as_str().cmp(t))
            .ok()
            .map(|i| tags[i].1.clone())
    };
    if let Some(path) = candidates(query).iter().find_map(|c| exact(c)) {
        return Some(path);
    }
    let lower = query.to_lowercase();
    if let Some((_, path)) = tags.iter().find(|(t, _)| t.to_lowercase() == lower) {
        return Some(path.clone());
    }
    let colon = format!(":{query}");
    let best = tags
        .iter()
        .filter(|(t, _)| t.starts_with(query) || t.starts_with(&colon))
        .min_by_key(|(t, _)| t.len());
    best.map(|(_, path)| path.clone())
}

/// The exact tags to try for `query`, in order.
fn candidates(query: &str) -> Vec<String> {
    let keys = normalize_keys(query);
    let mut out = vec![query.to_string(), keys.clone()];
    if !query.starts_with(':') {
        out.push(format!(":{query}"));
    }
    out.push(format!("'{query}'"));
    for prefix in ["v_", "o_", "i_"] {
        out.push(format!("{prefix}{keys}"));
    }
    out
}

/// `<c-w>s` → `<C-w>s`: the canonical key notation, if `query` (after a
/// mode prefix) is key notation; else `query`.
fn normalize_keys(query: &str) -> String {
    let (prefix, rest) = ["v_", "o_", "i_"]
        .iter()
        .find_map(|p| query.strip_prefix(p).map(|r| (*p, r)))
        .unwrap_or(("", query));
    match parse_keys(rest) {
        Ok(keys) if !keys.is_empty() => format!(
            "{prefix}{}",
            keys.iter().map(ToString::to_string).collect::<String>()
        ),
        _ => query.to_string(),
    }
}

/// Show the help for `query` in the help window. This is a jump: `<C-o>`
/// goes back to the old place.
pub fn open(editor: &mut Editor, query: &str) {
    let tags = tags(&editor.config.keys);
    let Some(file) = lookup(&tags, query).and_then(|p| file(&p)) else {
        return editor.set_error(format!("E149: Sorry, no help for {query}"));
    };
    let text = render(file, &tags);
    editor.with_jump(|editor| show(editor, file, &text));
}

/// Show the help file `path` in the help window again, for a jump list
/// entry whose help document is gone. This is not a jump. Return the new
/// document, or `None` if no help file has that path.
pub fn show_page(editor: &mut Editor, path: &str) -> Option<DocId> {
    let file = file(path)?;
    let text = render(file, &tags(&editor.config.keys));
    show(editor, file, &text);
    Some(editor.current().1.id)
}

/// The text of the help window: the body, with the forms of the command
/// and its keys under the title.
pub fn render(file: &HelpFile, tags: &[Tag]) -> String {
    let mut extra = Vec::new();
    if let Some(c) = EX_COMMANDS.iter().find(|c| ex_path(c.name) == file.path) {
        extra.push(format!(
            "Command: {}",
            ex_forms(c.name, c.abbrev, c.aliases)
        ));
    }
    let mut keys: Vec<String> = tags
        .iter()
        .filter(|(t, p)| *p == file.path && !t.starts_with(':') && !t.starts_with('\''))
        .filter(|(t, _)| !file.tags.contains(t) && !file.path.ends_with(&format!("/{t}.md")))
        .map(|(t, _)| t.clone())
        .collect();
    keys.sort_by_key(|k| (mode_rank(k), k.clone()));
    if !keys.is_empty() {
        extra.push(format!("Keys: {}", keys.join("  ")));
    }
    insert_after_title(&file.body, &extra)
}

/// The order of the modes in the "Keys:" line: normal, visual,
/// operator-pending, insert.
fn mode_rank(tag: &str) -> usize {
    ["v_", "o_", "i_"]
        .iter()
        .position(|p| tag.starts_with(p))
        .map_or(0, |i| i + 1)
}

/// `:bd[elete]`, then the aliases.
fn ex_forms(name: &str, abbrev: &str, aliases: &[&str]) -> String {
    let short = if abbrev.len() < name.len() && name.starts_with(abbrev) {
        format!(":{abbrev}[{}]", &name[abbrev.len()..])
    } else {
        format!(":{name}")
    };
    aliases.iter().fold(short, |acc, a| format!("{acc}  :{a}"))
}

/// `body` with `lines` after its first line (the title) and a blank line.
fn insert_after_title(body: &str, lines: &[String]) -> String {
    if lines.is_empty() {
        return body.to_string();
    }
    let (title, rest) = body.split_once('\n').unwrap_or((body, ""));
    format!("{title}\n\n{}\n{rest}", lines.join("\n"))
}

/// Put `text` in the help window: the window of a help document if one is
/// open, else a new split above. The old help document is dropped.
fn show(editor: &mut Editor, file: &HelpFile, text: &str) {
    let doc = editor.new_help_doc(&file.title, &file.path, text);
    let help_view = editor
        .views
        .iter()
        .find(|(_, v)| editor.docs.get(&v.doc).is_some_and(|d| d.help.is_some()))
        .map(|(id, v)| (*id, v.doc));
    match help_view {
        Some((view, old)) => {
            editor.set_focus(view);
            editor.show_doc(doc);
            editor.delete_doc(old);
        }
        None => {
            editor.split(Dir::Horizontal, Some(doc));
        }
    }
    *editor.current_mut().0.cursors.primary_mut() = Cursor::at(0);
    editor.current_mut().0.top_line = 0;
}

/// The tag under the cursor in a help window: the text between two `|`,
/// or the word (non-blank run) under the cursor.
fn tag_under_cursor(editor: &Editor) -> Option<String> {
    let (view, doc) = editor.current();
    doc.help.as_ref()?;
    let Pos { line, col } = char_to_pos(&doc.text, view.cursors.primary().pos);
    let line: Vec<char> = doc.text.line(line).chars().collect();
    let row: String = line.iter().collect();
    let is_table_row = row.trim().starts_with('|') && row.trim().ends_with('|');
    let bars: Vec<usize> = line
        .iter()
        .enumerate()
        .filter(|(_, c)| **c == '|')
        .map(|(i, _)| i)
        .collect();
    if !is_table_row
        && let Some(pair) = bars
            .chunks(2)
            .find(|p| p.len() == 2 && p[0] <= col && col <= p[1])
    {
        return Some(line[pair[0] + 1..pair[1]].iter().collect());
    }
    let is_tag = |c: &char| !c.is_whitespace() && *c != '`';
    let start = line[..col.min(line.len())]
        .iter()
        .rposition(|c| !is_tag(c))
        .map_or(0, |i| i + 1);
    let end = line[col.min(line.len())..]
        .iter()
        .position(|c| !is_tag(c))
        .map_or(line.len(), |i| col + i);
    (end > start).then(|| line[start..end].iter().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kebab_names() {
        assert_eq!(kebab("WordStart { big: false }"), "word-start");
        assert_eq!(kebab("Delete"), "delete");
        assert_eq!(kebab("FindChar(CharSearch { ch: 'x' })"), "find-char");
    }

    #[test]
    fn ex_forms_show_the_abbreviation() {
        assert_eq!(
            ex_forms("bdelete", "bd", &["buffer-delete"]),
            ":bd[elete]  :buffer-delete"
        );
        assert_eq!(ex_forms("only", "only", &[]), ":only");
    }

    #[test]
    fn lookup_order() {
        let tags: Vec<Tag> = [
            (":bd", "ex/bdelete.md"),
            (":bdelete", "ex/bdelete.md"),
            ("<C-w>s", "commands/split.md"),
            ("v_S", "commands/vs.md"),
            ("dd", "operators/delete.md"),
        ]
        .map(|(t, p)| (t.to_string(), p.to_string()))
        .into_iter()
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
        assert_eq!(lookup(&tags, "bd").as_deref(), Some("ex/bdelete.md"));
        assert_eq!(
            lookup(&tags, "<c-w>s").as_deref(),
            Some("commands/split.md")
        );
        assert_eq!(lookup(&tags, "S").as_deref(), Some("commands/vs.md"));
        assert_eq!(lookup(&tags, "bdel").as_deref(), Some("ex/bdelete.md"));
        assert_eq!(lookup(&tags, "").as_deref(), Some("index.md"));
        assert_eq!(lookup(&tags, "zzz"), None);
    }
}

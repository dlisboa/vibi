//! SQL in Go strings, as sqlc generates it.

use ropey::Rope;
use vibi::syntax::Syntax;
use vibi::testing::harness::Harness;

const GO: &str = include_str!("fixtures/query.sql.go");

/// The scopes that cover the first `needle` of `src`, in paint order.
fn scopes(language: &str, src: &str, needle: &str) -> Vec<&'static str> {
    let text = Rope::from_str(src);
    let syntax = Syntax::parse(&text, language).expect("a grammar");
    let pos = src[..src.find(needle).expect("needle")].chars().count();
    let line = text.char_to_line(pos);
    (syntax.highlights(&text, line..line + 1).iter())
        .filter(|h| h.start <= pos && pos < h.end)
        .map(|h| h.scope)
        .collect()
}

/// The scope painted last.
fn top(needle: &str) -> &'static str {
    scopes("go", GO, needle).pop().unwrap_or("")
}

fn has_sql(src: &str) -> bool {
    let syntax = Syntax::parse(&Rope::from_str(src), "go").expect("go");
    syntax.sexp().lines().any(|l| l.starts_with("sql "))
}

#[test]
fn sqlc_queries_have_sql_colors() {
    assert_eq!(top("-- name: CreateAuthor"), "comment");
    assert_eq!(top("INSERT INTO"), "keyword");
    assert_eq!(top("SELECT id"), "keyword");
    assert_eq!(top("'active'"), "string");
    assert_eq!(top("func (q"), "keyword");
}

/// The host paints the whole literal as a string. That color must not show
/// through on names that the SQL query leaves plain.
#[test]
fn sql_names_do_not_keep_the_go_string_color() {
    for needle in ["authors (", "bio\n)", "id, name, bio FROM"] {
        let found = scopes("go", GO, needle);
        assert!(!found.contains(&"string"), "{needle:?}: {found:?}");
    }
    assert_eq!(top("`-- name: List"), "string", "the backtick is Go");
}

#[test]
fn strings_that_start_as_sql_are_injected() {
    for src in [
        "package p\nvar q = `SELECT 1`\n",
        "package p\nvar q = \"DELETE FROM t WHERE id = ?\"\n",
        "package p\nvar q = `\n\tUPDATE users SET name = 'a'\n`\n",
        "package p\nvar q = `WITH x AS (SELECT 1) SELECT * FROM x`\n",
    ] {
        assert!(has_sql(src), "{src:?}");
    }
}

#[test]
fn other_strings_are_not_sql() {
    for src in [
        "package p\nvar s = \"hello world\"\n",
        "package p\nvar s = `--verbose  print more`\n",
        "package p\nvar s = \"select a file\"\n",
        "package p\nvar s = \"UPDATE failed: %v\"\n",
    ] {
        assert!(!has_sql(src), "{src:?}");
    }
}

#[test]
fn sql_files_have_colors() {
    assert_eq!(
        scopes("sql", "SELECT 1;\n", "SELECT").pop(),
        Some("keyword")
    );
    let detected = vibi::editor::language::language_for(std::path::Path::new("q.sql"), "");
    assert_eq!(detected, Some("sql"));
}

/// A harness with the sqlc file, after `keys`.
fn go(keys: &str) -> Harness {
    let mut h = Harness::new(&format!("|{GO}"));
    h.app.editor.current_mut().1.set_language(Some("go"));
    h.keys(keys);
    h
}

fn line_with(h: &Harness, needle: &str) -> String {
    let text = h.text();
    let found = text.lines().find(|l| l.contains(needle));
    found.expect("a line with the needle").to_string()
}

#[test]
fn gcc_in_a_query_writes_a_sql_comment() {
    let h = go("/WHERE state<CR>gcc");
    assert_eq!(line_with(&h, "state ="), "-- WHERE state = 'active'");
    let h = go("/return i, err<CR>gcc");
    assert_eq!(line_with(&h, "return i"), "\t// return i, err");
    let h = go("/const listAuthors<CR>gcc");
    assert!(line_with(&h, "const listAuthors").starts_with("// const"));
}

#[test]
fn o_continues_a_sql_comment() {
    let mut h = Harness::new("package p\n\nconst q = `-- name: X :one\n-- a |note\nSELECT 1\n`\n");
    h.app.editor.current_mut().1.set_language(Some("go"));
    h.keys("oand more<Esc>");
    assert_eq!(h.text().lines().nth(4), Some("-- and more"), "{}", h.text());
}

#[test]
fn incremental_go_layers_match_a_full_parse() {
    use vibi::core::changeset::{ChangeSet, Edit};
    let pieces = ["`", "SELECT ", "-- ", "\"", "\n", "x", "'", "é", ""];
    let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut next = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        usize::try_from(seed % u64::try_from(n.max(1)).expect("fits")).expect("fits")
    };
    let mut text = Rope::from_str(GO);
    let mut syntax = Syntax::parse(&text, "go").expect("go");
    for _ in 0..300 {
        let len = text.len_chars();
        let start = next(len + 1);
        let edit = Edit {
            start,
            end: (start + next(4)).min(len),
            text: Some(pieces[next(pieces.len())].to_string()),
        };
        let cs = ChangeSet::from_edits(len, [edit]);
        let old = text.clone();
        cs.apply(&mut text);
        syntax.update(&cs, &old, &text);
        let fresh = Syntax::parse(&text, "go").expect("go");
        assert_eq!(syntax.sexp(), fresh.sexp(), "{text}");
        let lines = 0..text.len_lines();
        assert_eq!(
            syntax.highlights(&text, lines.clone()),
            fresh.highlights(&text, lines),
            "{text}"
        );
    }
}

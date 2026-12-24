//! Integration tests for built-in `.editorconfig` support.

use std::fs;
use std::path::{Path, PathBuf};

use vibi::config::filetypes::Filetypes;
use vibi::config::options::Options;
use vibi::core::editorconfig::Charset;
use vibi::core::line_ending::LineEnding;
use vibi::editor::document::{DocId, Document};
use vibi::testing::harness::Harness;

/// A clean temporary directory under `target/test-tmp/ec-<name>`.
fn tmp(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("target/test-tmp")
        .join(format!("ec-{name}"));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create test directory");
    dir
}

fn open(path: &Path) -> Harness {
    let mut h = Harness::new("");
    h.keys(&format!(":e {}<CR>", path.display()));
    h
}

#[test]
fn document_open_and_save_apply_trim_eol_final_newline_and_bom() {
    let dir = tmp("save_rules");
    fs::write(
        dir.join(".editorconfig"),
        "root = true\n\
         [*.crlf]\n\
         end_of_line = crlf\n\
         insert_final_newline = true\n\
         trim_trailing_whitespace = true\n\
         max_line_length = 80\n\
         \n\
         [*.nofinal]\n\
         end_of_line = lf\n\
         insert_final_newline = false\n\
         \n\
         [*.cr]\n\
         end_of_line = cr\n\
         insert_final_newline = true\n\
         \n\
         [*.bom]\n\
         charset = utf-8-bom\n\
         \n\
         [*.lat]\n\
         charset = latin1\n",
    )
    .expect("write editorconfig");

    let crlf_path = dir.join("a.crlf");
    fs::write(&crlf_path, "one   \ntwo\t\t").expect("write");
    let (mut doc, _) = Document::open(DocId(1), &crlf_path, &Filetypes::default()).expect("open");
    assert_eq!(doc.editorconfig.max_line_length, Some(80));
    doc.save(None, false).expect("save");
    assert_eq!(
        fs::read_to_string(&crlf_path).expect("read"),
        "one\r\ntwo\r\n"
    );
    assert_eq!(doc.text.to_string(), "one\ntwo");
    assert!(!doc.is_modified());

    let nofinal_path = dir.join("b.nofinal");
    fs::write(&nofinal_path, "alpha\nbeta\n").expect("write");
    let (mut doc, _) =
        Document::open(DocId(2), &nofinal_path, &Filetypes::default()).expect("open");
    doc.save(None, false).expect("save");
    assert_eq!(
        fs::read_to_string(&nofinal_path).expect("read"),
        "alpha\nbeta"
    );

    let cr_path = dir.join("c.cr");
    fs::write(&cr_path, "first\rsecond\r").expect("write");
    let (mut doc, _) = Document::open(DocId(3), &cr_path, &Filetypes::default()).expect("open");
    assert_eq!(doc.line_ending, LineEnding::Cr);
    assert_eq!(doc.text.to_string(), "first\nsecond\n");
    doc.save(None, false).expect("save");
    assert_eq!(
        fs::read_to_string(&cr_path).expect("read"),
        "first\rsecond\r"
    );

    let bom_path = dir.join("d.bom");
    fs::write(&bom_path, "\u{feff}hi\n").expect("write");
    let (mut doc, _) = Document::open(DocId(4), &bom_path, &Filetypes::default()).expect("open");
    assert_eq!(doc.editorconfig.charset, Some(Charset::Utf8Bom));
    assert_eq!(doc.text.to_string(), "hi\n");
    doc.save(None, false).expect("save");
    assert_eq!(fs::read_to_string(&bom_path).expect("read"), "\u{feff}hi\n");

    let lat_path = dir.join("e.lat");
    fs::write(&lat_path, "ascii\n").expect("write");
    let (doc, msg) = Document::open(DocId(5), &lat_path, &Filetypes::default()).expect("open");
    assert_eq!(doc.editorconfig.charset, Some(Charset::Latin1));
    assert!(msg.contains("charset=latin1"), "{msg}");
}

#[test]
fn indent_editing_and_render_respect_per_document_editorconfig() {
    let dir = tmp("indent_render");
    fs::write(
        dir.join(".editorconfig"),
        "root = true\n\
         [*.js]\n\
         indent_style = space\n\
         indent_size = 2\n\
         \n\
         [*.go]\n\
         indent_style = tab\n\
         tab_width = 6\n\
         indent_size = tab\n\
         \n\
         [*.mix]\n\
         indent_style = space\n\
         indent_size = 2\n\
         tab_width = 8\n",
    )
    .expect("write editorconfig");

    let js_path = dir.join("app.js");
    fs::write(&js_path, "let x = 1;\n").expect("write");
    let mut h = open(&js_path);
    h.keys(">>");
    assert_eq!(h.text(), "  let x = 1;\n");
    h.keys("i<Tab><Esc>");
    assert_eq!(h.text(), "    let x = 1;\n");
    h.keys("<<");
    assert_eq!(h.text(), "  let x = 1;\n");

    // Global options must remain untouched for other buffers.
    assert_eq!(h.app.editor.config.options.tab_width, 4);
    assert!(!h.app.editor.config.options.expand_tab);

    // Open a Go file in the same editor: tabs of width 6.
    let go_path = dir.join("main.go");
    fs::write(&go_path, "\tx\n").expect("write");
    h.keys(&format!(":e {}<CR>", go_path.display()));
    assert_eq!(h.app.editor.config.options.tab_width, 4);
    assert!(!h.app.editor.config.options.expand_tab);
    h.keys(">>");
    assert_eq!(h.text(), "\t\tx\n");
    // Check rendered screen: two tabs of width 6 put `x` at column 12.
    let first_line = h.screen().lines().next().unwrap_or("").to_string();
    assert!(first_line.contains("            x"), "{first_line:?}");

    // Switching back to the JS buffer keeps its 2-space indent.
    h.keys(":e #<CR>>>");
    assert_eq!(h.text(), "    let x = 1;\n");

    // Separate indent_size (2) and tab_width (8).
    let mix_path = dir.join("m.mix");
    fs::write(&mix_path, "a\n").expect("write");
    h.keys(&format!(":e {}<CR>>>", mix_path.display()));
    assert_eq!(h.text(), "  a\n");
    let doc = h.app.editor.current().1;
    let opts = &h.app.editor.config.options;
    assert_eq!(doc.effective_tab_width(opts), 8);
    assert_eq!(doc.effective_indent_width(opts), 2);
}

#[test]
fn set_queries_and_overrides_current_buffer_and_toggle_works() {
    let dir = tmp("set_interaction");
    fs::write(
        dir.join(".editorconfig"),
        "root = true\n\
         [*.js]\n\
         indent_style = space\n\
         indent_size = 2\n\
         trim_trailing_whitespace = true\n\
         \n\
         [*.go]\n\
         indent_style = tab\n\
         tab_width = 8\n",
    )
    .expect("write editorconfig");

    let js_path = dir.join("a.js");
    let go_path = dir.join("b.go");
    fs::write(&js_path, "x   \n").expect("write");
    fs::write(&go_path, "y\n").expect("write");

    let mut h = open(&js_path);
    h.keys(&format!(":e {}<CR>", go_path.display()));

    h.keys(":set ts?<CR>");
    assert_eq!(h.message().as_deref(), Some("tabstop=8"));
    h.keys(":set et?<CR>");
    assert_eq!(h.message().as_deref(), Some("noexpandtab"));

    // Override current Go buffer with :set ts=3 et; JS buffer keeps its 2 spaces.
    h.keys(":set ts=3 et<CR>>>");
    assert_eq!(h.text(), "   y\n");
    h.keys(":e #<CR>:set ts?<CR>");
    assert_eq!(h.message().as_deref(), Some("tabstop=2"));

    // Disable editorconfig globally with :set noec: save skips trailing trim.
    h.keys(":set noec<CR>:w<CR>");
    assert_eq!(fs::read_to_string(&js_path).expect("read"), "x   \n");
    assert_eq!(h.text(), "x   \n");

    // Re-enable editorconfig and save: trailing whitespace is stripped and cursor clamps safely.
    h.keys(":set ec<CR>$:w<CR>");
    assert_eq!(fs::read_to_string(&js_path).expect("read"), "x\n");
    assert_eq!(h.text(), "x\n");
    assert!(!h.screen().contains("[+]"));
    assert_eq!(h.app.editor.current().0.cursors.primary().pos, 0);
}

#[test]
fn scratch_buffer_applies_editorconfig_when_saved_with_path() {
    let dir = tmp("scratch_save");
    fs::write(
        dir.join(".editorconfig"),
        "root = true\n\
         [*.txt]\n\
         indent_style = space\n\
         indent_size = 2\n\
         end_of_line = crlf\n\
         trim_trailing_whitespace = true\n\
         insert_final_newline = true\n",
    )
    .expect("write editorconfig");

    let target = dir.join("note.txt");
    let mut h = Harness::new("");
    h.keys(&format!("ihello   <Esc>:w {}<CR>", target.display()));
    assert_eq!(fs::read_to_string(&target).expect("read"), "hello\r\n");
    assert_eq!(h.text(), "hello");
    h.keys(">>");
    assert_eq!(h.text(), "  hello");
}

#[test]
fn no_editorconfig_match_preserves_existing_behavior() {
    let dir = tmp("no_match");
    fs::write(
        dir.join(".editorconfig"),
        "root = true\n[*.py]\nindent_size = 2\n",
    )
    .expect("write editorconfig");
    let path = dir.join("plain.txt");
    fs::write(&path, "a  \r\nb").expect("write");

    let mut h = open(&path);
    h.keys(">>:w<CR>");
    assert_eq!(fs::read_to_string(&path).expect("read"), "\ta  \r\nb");
}

#[test]
fn new_file_inherits_ancestor_editorconfig_and_respects_root_true() {
    let base = tmp("ancestors");
    let sub = base.join("project/src");
    fs::create_dir_all(&sub).expect("mkdir");
    fs::write(base.join(".editorconfig"), "[*]\nend_of_line = crlf\n").expect("write");
    fs::write(
        base.join("project/.editorconfig"),
        "root = true\n[*]\nindent_style = space\nindent_size = 4\ntrim_trailing_whitespace = true\n",
    )
    .expect("write");
    fs::write(sub.join(".editorconfig"), "[*.rs]\nindent_size = 2\n").expect("write");

    let new_file = sub.join("fresh.rs");
    let mut h = open(&new_file);
    assert!(h.message().is_some_and(|m| m.contains("[New]")));
    h.keys("i<Tab>fn main() {}   <Esc>:w<CR>");
    assert_eq!(
        fs::read_to_string(&new_file).expect("read"),
        "  fn main() {}\n"
    );
}

#[test]
fn statusline_shows_editorconfig_line_ending_and_bom() {
    use vibi::config::options::StatusSegment;

    let dir = tmp("statusline");
    fs::write(
        dir.join(".editorconfig"),
        "root = true\n[*.txt]\nend_of_line = cr\ncharset = utf-8-bom\n",
    )
    .expect("write");
    let path = dir.join("a.txt");
    fs::write(&path, "hi\n").expect("write");

    let mut h = Harness::new("");
    h.app.editor.config.options.statusline.right =
        vec![StatusSegment::LineEnding, StatusSegment::Encoding];
    h.keys(&format!(":e {}<CR>", path.display()));
    let screen = h.screen();
    assert!(screen.contains("CR"), "{screen}");
    assert!(screen.contains("UTF-8 BOM"), "{screen}");
}

#[test]
fn editorconfig_beats_auto_detected_and_language_default_indent() {
    let dir = tmp("beats_detect_and_lang");
    fs::write(
        dir.join(".editorconfig"),
        "root = true\n[*.rb]\nindent_style = tab\ntab_width = 4\n",
    )
    .expect("write");
    // Ruby defaults to 2-space expandtab and the file contains 2-space lines,
    // yet .editorconfig must win until :set overrides it.
    let path = dir.join("app.rb");
    fs::write(&path, "def f\n  x\n  y\nend\n").expect("write");
    let mut h = open(&path);
    h.keys(">>");
    assert_eq!(h.text(), "\tdef f\n  x\n  y\nend\n");
}

#[test]
fn the_option_off_ignores_every_property() {
    let dir = tmp("option_off");
    fs::write(
        dir.join(".editorconfig"),
        "root = true\n[*]\nindent_style = space\nindent_size = 3\ntab_width = 7\n\
         end_of_line = cr\ncharset = utf-8-bom\n",
    )
    .expect("write");
    let path = dir.join("a.txt");
    fs::write(&path, "hi\n").expect("write");
    let (doc, _) = Document::open(DocId(1), &path, &Filetypes::default()).expect("open");
    let mut options = Options::default();
    let read = |options: &Options| {
        (
            doc.effective_tab_width(options),
            doc.effective_indent_width(options),
            doc.effective_expand_tab(options),
            doc.effective_line_ending(options.editorconfig),
            doc.effective_charset(options.editorconfig),
        )
    };
    let on = (7, 3, true, LineEnding::Cr, Some(Charset::Utf8Bom));
    assert_eq!(read(&options), on);
    options.editorconfig = false;
    let width = options.tab_width;
    let off = (width, width, options.expand_tab, LineEnding::Lf, None);
    assert_eq!(read(&options), off);
}

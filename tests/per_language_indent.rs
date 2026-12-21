//! Per-language `tab_width` and `expand_tab` settings configured in `Config`.

use std::fs;
use std::path::PathBuf;

use vibi::config::Config;
use vibi::config::options::{IndentConfig, Options};
use vibi::testing::harness::Harness;

/// Create Go, Makefile, Ruby, Python and Rust files in a clean temp directory.
fn sample_files(name: &str) -> (PathBuf, PathBuf, PathBuf, PathBuf, PathBuf) {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("target/test-tmp/per_language_indent")
        .join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create dir");
    let go = dir.join("main.go");
    let make = dir.join("Makefile");
    let ruby = dir.join("app.rb");
    let py = dir.join("script.py");
    let rust = dir.join("main.rs");
    fs::write(&go, "func main() {}\n").expect("write go");
    fs::write(&make, "all:\n").expect("write Makefile");
    fs::write(&ruby, "def hi\nend\n").expect("write ruby");
    fs::write(&py, "def hi():\n    pass\n").expect("write py");
    fs::write(&rust, "fn main() {}\n").expect("write rust");
    (go, make, ruby, py, rust)
}

/// Apply typical per-language indent rules on `cfg`.
fn configure_languages(cfg: &mut Config) {
    cfg.options.tab_width = 4;
    cfg.options.expand_tab = true;
    cfg.language_indent("go", 4, false);
    cfg.language_indent("makefile", 8, false);
    cfg.language_indent("ruby", 2, true);
    cfg.options.per_language.insert(
        "python",
        IndentConfig {
            tab_width: Some(4),
            expand_tab: None,
        },
    );
}

#[test]
fn options_per_language_defaults_and_fallback() {
    let mut cfg = Config::default();
    assert!(cfg.options.per_language.is_empty());
    assert_eq!(cfg.options.tab_width_for(Some("go")), 4);
    assert!(cfg.options.expand_tab_for(Some("go")));

    cfg.language_indent("go", 4, false);
    cfg.options.per_language.insert(
        "ruby",
        IndentConfig {
            tab_width: Some(2),
            expand_tab: None,
        },
    );
    cfg.options.per_language.insert(
        "zero",
        IndentConfig {
            tab_width: Some(0),
            expand_tab: Some(false),
        },
    );

    assert_eq!(cfg.options.tab_width_for(Some("go")), 4);
    assert!(!cfg.options.expand_tab_for(Some("go")));
    assert_eq!(cfg.options.tab_width_for(Some("ruby")), 2);
    assert!(cfg.options.expand_tab_for(Some("ruby")));
    assert_eq!(cfg.options.tab_width_for(Some("zero")), 1);
    assert_eq!(cfg.options.tab_width_for(Some("rust")), 4);
    assert_eq!(cfg.options.tab_width_for(None), 4);

    let clone = cfg.options.clone();
    assert_eq!(cfg.options, clone);
    assert_ne!(cfg.options, Options::default());
}

#[test]
fn tab_and_indent_operators_follow_each_buffer_language() {
    let (go, make, ruby, py, rust) = sample_files("tab_and_indent");
    let mut h = Harness::new("");
    configure_languages(&mut h.app.editor.config);

    // Go: tab_width = 4, expand_tab = false.
    h.keys(&format!(":e {}<CR>i<Tab><Esc>", go.display()));
    assert_eq!(h.text(), "\tfunc main() {}\n");
    h.keys(">>");
    assert_eq!(h.text(), "\t\tfunc main() {}\n");
    h.keys("<<");
    assert_eq!(h.text(), "\tfunc main() {}\n");

    // Makefile: tab_width = 8, expand_tab = false.
    h.keys(&format!(":e {}<CR>o<Tab>echo hi<Esc>", make.display()));
    assert_eq!(h.text(), "all:\n\techo hi\n");
    h.keys(":><CR>");
    assert_eq!(h.text(), "all:\n\t\techo hi\n");
    h.keys(":<lt><CR>");
    assert_eq!(h.text(), "all:\n\techo hi\n");

    // Ruby: tab_width = 2, expand_tab = true.
    h.keys(&format!(":e {}<CR>jI<Tab><Esc>", ruby.display()));
    assert_eq!(h.text(), "def hi\n  end\n");
    h.keys(">>");
    assert_eq!(h.text(), "def hi\n    end\n");
    h.keys("<<");
    assert_eq!(h.text(), "def hi\n  end\n");

    // Ruby <Tab> at column 1 pads to the next 2-column stop (1 space).
    h.keys("0ix<Tab><Esc>");
    assert_eq!(h.text(), "def hi\nx   end\n");

    // Python: tab_width = 4, expand_tab inherited (true).
    h.keys(&format!(":e {}<CR>I<Tab><Esc>", py.display()));
    assert_eq!(h.text(), "    def hi():\n    pass\n");

    // Rust: unconfigured, uses global tab_width = 4, expand_tab = true.
    h.keys(&format!(":e {}<CR>>>", rust.display()));
    assert_eq!(h.text(), "    fn main() {}\n");
    h.keys("<<");
    assert_eq!(h.text(), "fn main() {}\n");

    // Switch back to Go and confirm its settings still apply.
    h.keys(":b main.go<CR><<");
    assert_eq!(h.text(), "func main() {}\n");
}

#[test]
fn set_query_listing_and_buffer_local_override() {
    let (go, make, ruby, _, rust) = sample_files("set_queries");
    let mut h = Harness::new("");
    configure_languages(&mut h.app.editor.config);

    h.keys(&format!(":e {}<CR>", go.display()));
    h.keys(":set ts?<CR>");
    assert_eq!(h.message().as_deref(), Some("tabstop=4"));
    h.keys(":set et?<CR>");
    assert_eq!(h.message().as_deref(), Some("noexpandtab"));
    h.keys(":set<CR>");
    let listing = h.message().expect("set listing");
    let et_row = listing
        .lines()
        .find(|l| l.contains("expandtab"))
        .expect("expandtab row");
    assert!(et_row.starts_with("off"), "{et_row}");

    h.keys(&format!(":e {}<CR>", make.display()));
    h.keys(":set ts? et?<CR>");
    assert_eq!(h.message().as_deref(), Some("tabstop=8  noexpandtab"));

    h.keys(&format!(":e {}<CR>", ruby.display()));
    h.keys(":set ts? et?<CR>");
    assert_eq!(h.message().as_deref(), Some("tabstop=2  expandtab"));
    h.keys(":set<CR>");
    let listing = h.message().expect("set listing");
    let et_row = listing
        .lines()
        .find(|l| l.contains("expandtab"))
        .expect("expandtab row");
    assert!(et_row.starts_with("on "), "{et_row}");

    h.keys(&format!(":e {}<CR>", rust.display()));
    h.keys(":set ts? et?<CR>");
    assert_eq!(h.message().as_deref(), Some("tabstop=4  expandtab"));

    // Buffer-local :set overrides only the active buffer.
    h.keys(":b main.go<CR>:set ts=2 et<CR>:set ts? et?<CR>");
    assert_eq!(h.message().as_deref(), Some("tabstop=2  expandtab"));
    h.keys("I<Tab><Esc>");
    assert_eq!(h.text(), "  func main() {}\n");

    // Other buffers keep their language or global settings.
    h.keys(":b Makefile<CR>:set ts? et?<CR>");
    assert_eq!(h.message().as_deref(), Some("tabstop=8  noexpandtab"));
    h.keys(":b main.rs<CR>:set ts? et?<CR>");
    assert_eq!(h.message().as_deref(), Some("tabstop=4  expandtab"));
}

#[test]
fn side_by_side_splits_render_each_buffers_tab_width() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("target/test-tmp/per_language_indent/split_render");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create dir");
    let make = dir.join("Makefile");
    let ruby = dir.join("app.rb");
    fs::write(&make, "\tx\n").expect("write Makefile");
    fs::write(&ruby, "\tx\n").expect("write ruby");

    let mut h = Harness::with_size("", 60, 8);
    configure_languages(&mut h.app.editor.config);
    h.app.editor.config.options.gutters.clear();
    h.keys(&format!(
        ":e {}<CR>:vsp {}<CR>",
        make.display(),
        ruby.display()
    ));

    let screen = h.screen();
    let row0 = screen.lines().next().expect("first row");
    let parts: Vec<&str> = row0.split('│').collect();
    assert_eq!(parts.len(), 2, "two side-by-side windows:\n{screen}");
    let left_x = parts[0]
        .chars()
        .position(|c| c == 'x')
        .expect("x in Makefile");
    let right_x = parts[1].chars().position(|c| c == 'x').expect("x in Ruby");
    assert_eq!(
        left_x, 8,
        "Makefile renders tab as 8 columns: {:?}",
        parts[0]
    );
    assert_eq!(right_x, 2, "Ruby renders tab as 2 columns: {:?}", parts[1]);

    // Switching window focus moves cursor column with each buffer's tab width.
    h.keys("l");
    let ruby_cursor = h.app.backend().cursor.pos.expect("ruby cursor");
    h.keys("<C-w>hl");
    let make_cursor = h.app.backend().cursor.pos.expect("makefile cursor");
    assert_eq!(make_cursor.0, 8, "Makefile cursor after tab at col 8");
    let divider_x = u16::try_from(parts[0].chars().count()).expect("divider x");
    assert_eq!(
        ruby_cursor.0 - divider_x - 1,
        2,
        "Ruby cursor after tab at col 2"
    );
}

#[test]
fn indent_guides_use_language_tab_width() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("target/test-tmp/per_language_indent/guides");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create dir");
    let ruby = dir.join("app.rb");
    let rust = dir.join("main.rs");
    fs::write(&ruby, "    x\n").expect("write ruby");
    fs::write(&rust, "    x\n").expect("write rust");

    let mut h = Harness::with_size("", 40, 6);
    configure_languages(&mut h.app.editor.config);
    h.app.editor.config.options.number = false;
    h.app.editor.config.options.indent_guides = true;

    h.keys(&format!(":e {}<CR>", ruby.display()));
    let ruby_row = h.screen().lines().next().expect("ruby row").to_string();
    assert_eq!(
        ruby_row.chars().filter(|&c| c == '│').count(),
        2,
        "Ruby (ts=2) shows two indent guides for 4 spaces: {ruby_row:?}"
    );

    h.keys(&format!(":e {}<CR>", rust.display()));
    let rust_row = h.screen().lines().next().expect("rust row").to_string();
    assert_eq!(
        rust_row.chars().filter(|&c| c == '│').count(),
        1,
        "Rust (ts=4) shows one indent guide for 4 spaces: {rust_row:?}"
    );
}

#[test]
fn vertical_motion_tracks_language_tab_width() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("target/test-tmp/per_language_indent/motion");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create dir");
    let make = dir.join("Makefile");
    let go = dir.join("main.go");
    fs::write(&make, "\tx\n0123456789\n").expect("write Makefile");
    fs::write(&go, "\tx\n0123456789\n").expect("write go");

    let mut h = Harness::new("");
    configure_languages(&mut h.app.editor.config);

    // Makefile (ts=8): moving right onto 'x' puts display col at 8, so j lands on '8'.
    h.keys(&format!(":e {}<CR>lj", make.display()));
    assert_eq!(h.markup(), "\tx\n01234567|89\n");

    // Go (ts=4): moving right onto 'x' puts display col at 4, so j lands on '4'.
    h.keys(&format!(":e {}<CR>lj", go.display()));
    assert_eq!(h.markup(), "\tx\n0123|456789\n");
}

#[test]
fn visual_and_multicursor_indent_follow_language() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("target/test-tmp/per_language_indent/visual_multi");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create dir");
    let go = dir.join("main.go");
    let ruby = dir.join("app.rb");
    fs::write(&go, "a\nb\n").expect("write go");
    fs::write(&ruby, "a\nb\n").expect("write ruby");

    let mut h = Harness::new("");
    configure_languages(&mut h.app.editor.config);

    // Visual line indent/dedent in Go uses literal tabs.
    h.keys(&format!(":e {}<CR>Vj>", go.display()));
    assert_eq!(h.text(), "\ta\n\tb\n");
    h.keys("Vj<lt>");
    assert_eq!(h.text(), "a\nb\n");

    // Multi-cursor >> and << in Ruby uses 2 spaces.
    h.keys(&format!(":e {}<CR><A-j>>>", ruby.display()));
    assert_eq!(h.text(), "  a\n  b\n");
    h.keys("<<");
    assert_eq!(h.text(), "a\nb\n");
}

#[test]
fn save_unnamed_buffer_adopts_language_indent() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("target/test-tmp/per_language_indent/save_adopts");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create dir");
    let ruby = dir.join("fresh.rb");

    let mut h = Harness::new("|puts 1\n");
    configure_languages(&mut h.app.editor.config);
    h.keys(":set ts?<CR>");
    assert_eq!(h.message().as_deref(), Some("tabstop=4"));

    h.keys(&format!(":w {}<CR>:set ts?<CR>", ruby.display()));
    assert_eq!(h.message().as_deref(), Some("tabstop=2"));
    h.keys(">>");
    assert_eq!(h.text(), "  puts 1\n");
}

#[test]
fn horizontal_scroll_and_soft_wrap_use_language_tab_width() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("target/test-tmp/per_language_indent/scroll_wrap");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create dir");
    let make = dir.join("Makefile");
    let ruby = dir.join("app.rb");
    fs::write(&make, "\t\tabcdef\n").expect("write Makefile");
    fs::write(&ruby, "\t\tabcdef\n").expect("write ruby");

    // 14-wide window with no gutter: Makefile "\t\tabcdef" ends at display col 21
    // (must scroll horizontally), while Ruby ends at display col 9 (no scroll).
    let mut h = Harness::with_size("", 14, 6);
    configure_languages(&mut h.app.editor.config);
    h.app.editor.config.options.gutters.clear();

    h.keys(&format!(":e {}<CR>$", make.display()));
    assert!(
        h.app.editor.current().0.left_col > 0,
        "Makefile (ts=8) scrolls horizontally at EOL"
    );

    h.keys(&format!(":e {}<CR>$", ruby.display()));
    assert_eq!(
        h.app.editor.current().0.left_col,
        0,
        "Ruby (ts=2) fits without horizontal scroll"
    );

    // With soft_wrap on in a 14-wide body, Makefile "\t\tabcdef" wraps onto 2 rows
    // (16 + 6 = 22 cols), so gj moves within line 0. Ruby (4 + 6 = 10 cols) does not wrap.
    h.app.editor.config.options.soft_wrap = true;
    h.keys(&format!(":e {}<CR>", make.display()));
    h.keys("0gj");
    assert!(
        h.app.editor.current().0.cursors.primary().pos > 0,
        "Makefile wraps so gj advances on line 0"
    );
    h.keys(&format!(":e {}<CR>", ruby.display()));
    h.keys("0gj");
    assert_eq!(
        h.app.editor.current().0.cursors.primary().pos,
        0,
        "Ruby fits on one row so gj stays at col 0"
    );
}

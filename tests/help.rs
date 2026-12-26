//! The help: `:help` opens the right file, and every command, key,
//! option and command-line flag has help.

use std::collections::BTreeMap;

use vibi::commands::ALL;
use vibi::commands::ex::{EX_COMMANDS, set::OPTION_SPECS};
use vibi::commands::help::{action_path, ex_path, lookup, tags};
use vibi::config::Config;
use vibi::help::{file, files};
use vibi::testing::harness::Harness;

/// Each missing file, with what needs it.
fn missing() -> BTreeMap<String, Vec<String>> {
    let mut need: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for c in ALL {
        need.entry(format!("commands/{}.md", c.name))
            .or_default()
            .push(c.doc.to_string());
    }
    for c in EX_COMMANDS.iter() {
        need.entry(ex_path(c.name))
            .or_default()
            .push(format!(":{} {}", c.name, c.doc));
    }
    for o in &OPTION_SPECS {
        need.entry(format!("options/{}.md", o.name))
            .or_default()
            .push(o.doc.to_string());
    }
    let keys = Config::default().keys;
    let modes = [
        ("", &keys.normal),
        ("v_", &keys.visual),
        ("o_", &keys.operator_pending),
        ("i_", &keys.insert),
    ];
    for (prefix, map) in modes {
        for (seq, action) in map.bindings() {
            let notation: String = seq.iter().map(ToString::to_string).collect();
            let path = action_path(&action).expect("every action has a path");
            need.entry(path)
                .or_default()
                .push(format!("{prefix}{notation}: {}", action.doc()));
        }
    }
    need.retain(|path, _| file(path).is_none());
    need
}

#[test]
fn every_command_key_and_option_has_help() {
    let missing = missing();
    let report: Vec<String> = missing
        .iter()
        .map(|(p, why)| format!("{p}\n    {}", why.join("\n    ")))
        .collect();
    assert!(
        missing.is_empty(),
        "{} help files are missing:\n{}",
        missing.len(),
        report.join("\n")
    );
}

#[test]
fn every_command_line_flag_has_help() {
    let main = include_str!("../src/main.rs");
    let tags = tags(&Config::default().keys);
    let usage = main
        .lines()
        .find(|l| l.starts_with("const USAGE"))
        .expect("USAGE");
    for flag in usage
        .split(|c: char| !(c.is_alphanumeric() || c == '-'))
        .filter(|w| w.starts_with("--"))
    {
        assert!(lookup(&tags, flag).is_some(), "no help for {flag}");
    }
}

#[test]
fn every_link_resolves() {
    let tags = tags(&Config::default().keys);
    for f in files() {
        for line in f.body.lines().filter(|l| !is_table_row(l)) {
            for (i, part) in line.split('|').enumerate() {
                let is_link = i % 2 == 1 && !part.is_empty() && !part.contains(char::is_whitespace);
                if is_link {
                    assert!(
                        lookup(&tags, part).is_some(),
                        "{}: no help for |{part}|",
                        f.path
                    );
                }
            }
        }
    }
}

/// A Markdown table row starts and ends with `|`; its bars are not links.
fn is_table_row(line: &str) -> bool {
    let line = line.trim();
    line.len() > 1 && line.starts_with('|') && line.ends_with('|')
}

#[test]
fn every_file_has_a_title() {
    for f in files() {
        assert!(
            f.body.starts_with("# "),
            "{} must start with a `# ` title",
            f.path
        );
    }
}

#[test]
fn help_opens_the_index_in_a_split() {
    let mut h = Harness::new("hello");
    h.keys(":help<CR>");
    assert_eq!(h.app.editor.views.len(), 2);
    assert!(h.text().starts_with("# vibi help"));
    assert!(h.screen().contains("[help]"));
    h.keys(":help bd<CR>");
    assert_eq!(h.app.editor.views.len(), 2, "the help window is reused");
    assert!(h.text().contains(":bd[elete]"), "{}", h.text());
    h.keys(":q<CR>");
    assert_eq!(h.app.editor.views.len(), 1);
    assert_eq!(h.text(), "hello");
}

#[test]
fn help_for_keys_shows_the_bindings() {
    let mut h = Harness::new("");
    h.keys(":h <lt>c-w>s<CR>");
    assert!(h.text().contains("Keys:"), "{}", h.text());
    assert!(h.text().contains("<C-w>s"));
    h.keys(":h v_S<CR>");
    assert!(h.text().to_lowercase().contains("surround"), "{}", h.text());
}

#[test]
fn filetype_option_tags_find_the_option_page() {
    let mut h = Harness::new("");
    for tag in ["'ft'", "'filetype'"] {
        h.keys(&format!(":help {tag}<CR>"));
        assert!(h.text().starts_with("# 'filetype'"), "{tag}: {}", h.text());
    }
    h.keys(":help ft<CR>");
    assert!(h.text().starts_with("# :filetype"), "{}", h.text());
}

#[test]
fn unknown_tag_is_an_error() {
    let mut h = Harness::new("");
    h.keys(":help nosuchthing<CR>");
    assert_eq!(
        h.message().as_deref(),
        Some("E149: Sorry, no help for nosuchthing")
    );
    assert_eq!(h.app.editor.views.len(), 1);
}

#[test]
fn ctrl_bracket_follows_a_link() {
    let mut h = Harness::new("");
    h.keys(":help<CR>");
    let text = h.text();
    let line = text
        .lines()
        .position(|l| l.contains("|motions|"))
        .expect("the index links |motions|");
    let col = text
        .lines()
        .nth(line)
        .expect("line")
        .find("|motions|")
        .expect("link")
        + 2;
    h.keys(&format!("{}G0{col}l<C-]>", line + 1));
    assert!(h.text().starts_with("# Motions"), "{}", h.text());
}

#[test]
fn tab_completes_help_tags() {
    let mut h = Harness::new("");
    h.keys(":h bdel<Tab>");
    assert_eq!(h.app.editor.cmdline.text, "h :bdelete");
}

#[test]
fn every_line_fits_the_help_window() {
    for f in files() {
        for line in f.body.lines() {
            let width = line.chars().count();
            assert!(
                width <= 76,
                "{}: a line of {width} chars (at most 76): {line}",
                f.path
            );
        }
    }
}

/// The style of the first cell of `needle` on the help screen.
fn style_of(h: &Harness, needle: &str) -> vibi::ui::style::Style {
    let screen = h.screen();
    let (y, line) = screen
        .lines()
        .enumerate()
        .find(|(_, l)| l.contains(needle))
        .unwrap_or_else(|| panic!("{needle} is on the screen:\n{screen}"));
    let before = &line[..line.find(needle).expect("found above")];
    let (x, y) = (before.chars().count(), y);
    let frame = &h.app.backend().screen;
    let cell = frame.get(u16::try_from(x).expect("x"), u16::try_from(y).expect("y"));
    cell.expect("a cell").style
}

#[test]
fn help_text_is_highlighted() {
    let mut h = Harness::with_size("|", 80, 40);
    h.keys(":help<CR>");
    let theme = h.app.editor.config.theme.clone();
    let heading = theme.get("markup.heading");
    let title = style_of(&h, "vibi help");
    assert_eq!((title.fg, title.mods), (heading.fg, heading.mods));
    assert_eq!(style_of(&h, "terminal editor").fg, None, "plain prose");
    assert_eq!(style_of(&h, "help bd").fg, theme.get("markup.raw").fg);
    let link = style_of(&h, "|:help|");
    assert_eq!(link.fg, theme.get("markup.link").fg);
    assert!(link.fg.is_some(), "a link has a color");
    assert!(link.mods.contains(vibi::ui::style::Modifiers::UNDERLINE));
}

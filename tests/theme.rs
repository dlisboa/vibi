//! Themes: the palettes, the choice of dark or light, scopes and the
//! 256-color fallback.

use vibi::config::options::ThemeChoice;
use vibi::config::themes::{dark, light, resolve};
use vibi::term::probe::parse_background_reply;
use vibi::ui::style::{Color, Style};
use vibi::ui::theme::{Theme, is_dark};

#[test]
fn scope_fallback() {
    let mut theme = dark();
    theme.scopes = vec![("function", Style::new().fg(Color::Indexed(1)))];
    assert_eq!(theme.get("function.method"), theme.get("function"));
    assert_eq!(theme.get("function").fg, Some(Color::Indexed(1)));
    assert_eq!(theme.get("keyword"), Style::new());
}

#[test]
fn parse_osc_11_reply() {
    let white = b"\x1b]11;rgb:ffff/ffff/ffff\x1b\\";
    assert_eq!(parse_background_reply(white), Some((255, 255, 255)));
    let short = b"\x1b]11;rgb:1e/1e/2e\x07";
    assert_eq!(parse_background_reply(short), Some((0x1e, 0x1e, 0x2e)));
    assert_eq!(parse_background_reply(b"garbage"), None);
    assert!(is_dark((0x1e, 0x1e, 0x2e)));
    assert!(!is_dark((0xfa, 0xf4, 0xed)));
}

#[test]
fn auto_theme_follows_the_terminal_background() {
    let never = || panic!("the appearance is read only without a reply");
    assert!(
        resolve(&ThemeChoice::Auto, Some((255, 255, 255)), never)
            .palette
            .light
    );
    assert!(
        !resolve(&ThemeChoice::Auto, Some((0, 0, 0)), never)
            .palette
            .light
    );
    assert!(resolve(&ThemeChoice::Auto, None, || false).palette.light);
    assert!(!resolve(&ThemeChoice::Auto, None, || true).palette.light);
    assert!(
        resolve(&ThemeChoice::Light, Some((0, 0, 0)), never)
            .palette
            .light
    );
}

#[test]
fn shades_come_from_the_terminal_background() {
    let theme = resolve(&ThemeChoice::Auto, Some((0x30, 0x20, 0x20)), || true);
    let Some(Color::Rgb(r, g, b)) = theme.cursorline.bg else {
        panic!("an rgb cursor line")
    };
    assert!(
        r > g && r.abs_diff(0x30) < 24,
        "a shade near the terminal background: {r} {g} {b}"
    );
}

#[test]
fn text_uses_the_terminal_colors() {
    for theme in [dark(), light()] {
        assert_eq!(
            theme.text,
            Style::new(),
            "no painted background or foreground"
        );
    }
}

/// The WCAG contrast ratio of two colors.
fn contrast(a: Color, b: Color) -> f64 {
    let lum = |c: Color| {
        let (red, green, blue) = c.to_rgb().expect("an rgb color");
        let ch = |v: u8| {
            let v = f64::from(v) / 255.0;
            if v <= 0.039_28 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * ch(red) + 0.7152 * ch(green) + 0.0722 * ch(blue)
    };
    let (la, lb) = (lum(a), lum(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

#[test]
fn colors_are_readable_in_both_themes() {
    for theme in [dark(), light()] {
        let p = &theme.palette;
        let bg = Color::Rgb(p.bg.0, p.bg.1, p.bg.2);
        for (name, style) in readable_styles(&theme) {
            let fg = style.fg.expect("a foreground");
            let back = style.bg.unwrap_or(bg);
            let ratio = contrast(fg, back);
            assert!(
                ratio >= 3.0,
                "{} theme: {name} has contrast {ratio:.1}",
                if p.light { "light" } else { "dark" }
            );
        }
    }
}

fn readable_styles(t: &Theme) -> Vec<(&'static str, Style)> {
    vec![
        ("status_normal", t.status_normal),
        ("status_insert", t.status_insert),
        ("status_text", t.status_text),
        ("message_info", t.message_info),
        ("message_error", t.message_error),
        ("gutter_current", t.gutter_current),
        ("popup", t.popup),
        ("popup_border", t.popup_border),
        ("which_key_key", t.which_key_key),
        ("diagnostic_error", t.diagnostic_error),
        ("diagnostic_warning", t.diagnostic_warning),
        ("inlay_hint", t.inlay_hint),
    ]
}

#[test]
fn rgb_to_256_nearest() {
    assert_eq!(Color::Rgb(255, 0, 0).to_256(), Color::Indexed(196));
    assert_eq!(Color::Rgb(0, 0, 0).to_256(), Color::Indexed(16));
    assert_eq!(Color::Rgb(128, 128, 128).to_256(), Color::Indexed(244));
    assert_eq!(Color::Indexed(3).to_256(), Color::Indexed(3));
    assert_eq!(Color::Reset.to_256(), Color::Reset);
}

#[test]
fn syntax_scopes_exist_in_both_themes() {
    for theme in [dark(), light()] {
        for scope in [
            "keyword",
            "function",
            "type",
            "string",
            "comment",
            "constant",
            "variable",
            "operator",
            "punctuation",
        ] {
            assert!(
                theme.scopes.iter().any(|(s, _)| *s == scope),
                "missing scope {scope}"
            );
        }
    }
}

#[test]
fn markdown_scopes_have_styles() {
    for theme in [dark(), light()] {
        for scope in [
            "markup.heading",
            "markup.raw",
            "markup.bold",
            "markup.italic",
            "markup.link",
            "markup.link.url",
            "ui.virtual.inlay-hint",
        ] {
            assert_ne!(theme.get(scope), Style::new(), "{scope} has a style");
        }
        assert_ne!(theme.get("markup.bold"), theme.get("markup.italic"));
    }
}

#[test]
fn theme_follows_a_new_terminal_background() {
    use vibi::app::App;
    use vibi::editor::Editor;
    use vibi::event::Event;
    use vibi::term::backend::TestBackend;

    let mut editor = Editor::new(vibi::config::Config::default());
    editor.config.theme = resolve(&ThemeChoice::Auto, Some((0, 0, 0)), || true);
    let dark_cursorline = editor.config.theme.cursorline;
    let mut app = App::new(editor, TestBackend::new(20, 3));
    app.handle_event(Event::Background((255, 255, 255)));
    let theme = &app.editor.config.theme;
    assert!(theme.palette.light);
    assert_ne!(theme.cursorline, dark_cursorline);
}

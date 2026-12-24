//! `cargo xtask shot` and `cargo xtask gallery`: pictures of the real
//! running editor.
//!
//! A `.keys` script drives the release binary in a pty:
//!
//! ```text
//! # size 80x20 file=tests/fixtures/hello.txt bg=ffffff
//! jw          keys in Vim notation
//! @sleep 200  wait 200 ms
//! @snap name  write name.svg and name.png
//! ```
//!
//! The output goes through `testing::vt::Screen`, then
//! `testing::svg::surface_to_svg`. `rsvg-convert` (Homebrew `librsvg`)
//! makes the PNG; without it, `qlmanage` (part of macOS) does.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use vibi::testing::pty::Pty;
use vibi::testing::svg::{SvgColors, surface_to_svg};
use vibi::testing::vt::Screen;

use crate::{build_release, root};

const QUIET: Duration = Duration::from_millis(200);

/// `cargo xtask shot <script.keys> [--out DIR]`.
pub fn run(args: &[String]) -> Result<(), String> {
    let script = args
        .first()
        .ok_or("usage: cargo xtask shot <script.keys> [--out DIR]")?;
    let out = match args.get(1).map(String::as_str) {
        Some("--out") => PathBuf::from(args.get(2).ok_or("--out needs a directory")?),
        _ => root().join("target/shots"),
    };
    let binary = build_release()?;
    for picture in run_script(&binary, Path::new(script), &out)? {
        println!("wrote {}", picture.display());
    }
    Ok(())
}

/// `cargo xtask gallery`: run each `shots/*.keys` into `docs/screenshots/`.
pub fn gallery() -> Result<(), String> {
    let binary = build_release()?;
    let out = root().join("docs/screenshots");
    let mut scripts: Vec<PathBuf> = fs::read_dir(root().join("shots"))
        .map_err(|e| e.to_string())?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "keys"))
        .collect();
    scripts.sort();
    let mut pictures = Vec::new();
    for script in scripts {
        pictures.extend(run_script(&binary, &script, &out)?);
    }
    write_gallery_readme(&out, &pictures)
}

/// The header line of a script: `# size WxH file=PATH bg=RRGGBB`.
struct Header {
    size: (u16, u16),
    file: Option<String>,
    /// The terminal background. vibi gets it in `VIBI_BACKGROUND`, and the
    /// SVG uses it for cells without a background. Dark by default.
    bg: (u8, u8, u8),
}

fn parse_header(line: &str) -> Result<Header, String> {
    let mut header = Header {
        size: (80, 24),
        file: None,
        bg: (0x1a, 0x1b, 0x26),
    };
    for word in line.trim_start_matches('#').split_whitespace() {
        if let Some((w, h)) = word
            .split_once('x')
            .filter(|_| word.starts_with(|c: char| c.is_ascii_digit()))
        {
            header.size = (
                w.parse().map_err(|_| "bad size")?,
                h.parse().map_err(|_| "bad size")?,
            );
        } else if let Some(path) = word.strip_prefix("file=") {
            header.file = Some(path.to_string());
        } else if let Some(hex) = word.strip_prefix("bg=") {
            let v = u32::from_str_radix(hex, 16).map_err(|_| "bad bg")?;
            let [_, r, g, b] = v.to_be_bytes();
            header.bg = (r, g, b);
        }
    }
    Ok(header)
}

/// The SVG colors for a terminal with background `bg`: a light or dark
/// default text color, as a terminal theme would have.
fn svg_colors(bg: (u8, u8, u8)) -> SvgColors {
    let fg = if vibi::ui::theme::is_dark(bg) {
        (0xc0, 0xca, 0xf5)
    } else {
        (0x34, 0x3b, 0x58)
    };
    SvgColors { fg, bg }
}

/// Run one script with the vibi at `binary`. Return the PNG paths.
fn run_script(binary: &Path, script: &Path, out: &Path) -> Result<Vec<PathBuf>, String> {
    let text = fs::read_to_string(script).map_err(|e| format!("{}: {e}", script.display()))?;
    let mut lines = text.lines();
    let header = parse_header(lines.next().unwrap_or(""))?;
    let size = header.size;
    let args: Vec<&str> = header.file.iter().map(String::as_str).collect();
    let (r, g, b) = header.bg;
    let bg = format!("{r:02x}{g:02x}{b:02x}");
    let home = crate::pty_home();
    let env = [
        ("HOME", home.as_str()),
        ("VIBI_BACKGROUND", bg.as_str()),
        ("COLORTERM", "truecolor"),
    ];
    let mut pty = Pty::spawn(binary, &args, size, &env).map_err(|e| e.to_string())?;
    let mut screen = Screen::new(size.0, size.1);
    show_output(&mut pty, &mut screen, Duration::from_millis(500))?;
    fs::create_dir_all(out).map_err(|e| e.to_string())?;
    let mut pictures = Vec::new();
    for line in lines
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
    {
        if let Some(name) = line.strip_prefix("@snap ") {
            pictures.push(snap(&screen, out, name.trim(), svg_colors(header.bg))?);
        } else if let Some(ms) = line.strip_prefix("@sleep ") {
            std::thread::sleep(Duration::from_millis(
                ms.trim().parse().map_err(|_| "bad @sleep")?,
            ));
            show_output(&mut pty, &mut screen, QUIET)?;
        } else {
            pty.write_keys(line).map_err(|e| format!("{line}: {e}"))?;
            show_output(&mut pty, &mut screen, QUIET)?;
        }
    }
    Ok(pictures)
}

/// Draw what vibi writes on `screen`, until vibi is quiet for `quiet`.
fn show_output(pty: &mut Pty, screen: &mut Screen, quiet: Duration) -> Result<(), String> {
    let bytes = pty.read_until_quiet(quiet).map_err(|e| e.to_string())?;
    screen.feed(&bytes);
    Ok(())
}

/// Write `name.svg` and `name.png`. Return the PNG path.
fn snap(screen: &Screen, out: &Path, name: &str, colors: SvgColors) -> Result<PathBuf, String> {
    let svg_path = out.join(format!("{name}.svg"));
    let png_path = out.join(format!("{name}.png"));
    fs::write(
        &svg_path,
        surface_to_svg(&screen.surface, screen.visible_cursor(), colors),
    )
    .map_err(|e| e.to_string())?;
    to_png(&svg_path, &png_path)?;
    Ok(png_path)
}

fn to_png(svg: &Path, png: &Path) -> Result<(), String> {
    let rsvg = Command::new("rsvg-convert")
        .args(["-z", "2"])
        .arg(svg)
        .arg("-o")
        .arg(png)
        .status();
    if rsvg.is_ok_and(|s| s.success()) {
        return Ok(());
    }
    let dir = png.parent().unwrap_or(Path::new("."));
    let ql = Command::new("qlmanage")
        .args(["-t", "-s", "2000", "-o"])
        .arg(dir)
        .arg(svg)
        .output();
    let produced = dir.join(format!(
        "{}.png",
        svg.file_name().and_then(|n| n.to_str()).unwrap_or("")
    ));
    if ql.is_ok() && produced.exists() {
        return fs::rename(&produced, png).map_err(|e| e.to_string());
    }
    Err("no SVG to PNG converter: install librsvg (brew install librsvg)".to_string())
}

fn write_gallery_readme(out: &Path, pictures: &[PathBuf]) -> Result<(), String> {
    let mut readme = String::from(
        "<!-- Generated by `cargo xtask gallery`. Do not edit by hand. -->\n\n# Screenshots\n\n",
    );
    readme.push_str("Each picture comes from a script in `shots/`, run on the real release binary in a pty.\n\n");
    for png in pictures {
        let name = png.file_stem().and_then(|n| n.to_str()).unwrap_or("");
        readme.push_str(&format!("## {name}\n\n![{name}]({name}.png)\n\n"));
    }
    fs::write(out.join("README.md"), readme).map_err(|e| e.to_string())
}

//! The `vibi` binary: parse the command line and start the editor.
//!
//! ```text
//! vibi [FILE ...]                edit each FILE as a buffer, show the first
//!                               (a missing file opens as a new buffer)
//! vibi -O FILE ...               one window per FILE, side by side
//! vibi -o FILE ...               one window per FILE, one above the other
//! vibi --version                 print the version
//! vibi --keytest                 print each decoded key (see term::keytest)
//! vibi --health                  list the language servers and whether they are on PATH
//! vibi --startuptime FILE ...    write the startup log to FILE (any other mode, any place)
//! vibi --headless [OPTIONS] [-O | -o] [FILE ...]
//!     --size WxH                screen size (default 80x24)
//!     --keys NOTATION           keys to send, in Vim notation
//!     --print-screen            print the final screen
//!     --print-text              print the final text of the buffer
//! ```
//!
//! `--headless` runs without a terminal and exits with status 1 if the
//! final message is an error. Use it for quick checks by hand or by a
//! script. It has no crash recovery and does not use the saved list of
//! recent files. `VIBI_DEBUG_PANIC=1` makes the terminal mode panic after the
//! first frame, and `VIBI_DEBUG_PANIC='<C-y>'` when that key arrives, for
//! the panic tests.
//!
//! The files become the argument list (`:args`). `Editor::open_args`
//! opens them and makes the windows of `-O` and `-o`.

use std::path::PathBuf;
use std::process::ExitCode;

use vibi::config::Config;
use vibi::editor::Editor;
use vibi::editor::layout::Dir;
use vibi::editor::message::Level;

const USAGE: &str = "usage: vibi [--startuptime FILE] [-O | -o] [FILE ...] | --version | --keytest | --health | --headless [--size WxH] [--keys K] [--print-screen] [--print-text] [-O | -o] [FILE ...]";

fn main() -> ExitCode {
    let args = match take_startuptime(std::env::args().skip(1).collect()) {
        Ok(args) => args,
        Err(message) => {
            eprintln!("vibi: {message}");
            return ExitCode::from(2);
        }
    };
    let result = match args.first().map(String::as_str) {
        Some("--version") if args.len() == 1 => {
            println!("vibi {}", vibi::VERSION);
            Ok(true)
        }
        Some("--keytest") if args.len() == 1 => vibi::term::keytest::run()
            .map(|()| true)
            .map_err(|e| e.to_string()),
        Some("--headless") => headless(&args[1..]),
        Some("--health") if args.len() == 1 => health(),
        Some(flag) if flag.starts_with("--") => Err(USAGE.to_string()),
        _ => parse_files(&args)
            .and_then(|files| edit(&files))
            .map(|()| true),
    };
    vibi::startup::write();
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(message) => {
            eprintln!("vibi: {message}");
            ExitCode::from(2)
        }
    }
}

/// Remove `--startuptime FILE` from `args` and turn the startup log on.
fn take_startuptime(mut args: Vec<String>) -> Result<Vec<String>, String> {
    if let Some(i) = args.iter().position(|a| a == "--startuptime") {
        if i + 1 >= args.len() {
            return Err(USAGE.to_string());
        }
        let path = args.remove(i + 1);
        args.remove(i);
        vibi::startup::start(path.into());
    }
    Ok(args)
}

/// The files of the command line, and the split of `-O` or `-o`.
#[derive(Default)]
struct Files {
    paths: Vec<PathBuf>,
    split: Option<Dir>,
}

impl Files {
    /// Take `arg` if it is `-O`, `-o` or a file. Return false for another
    /// flag.
    fn take(&mut self, arg: &str) -> bool {
        match arg {
            "-O" => self.split = Some(Dir::Vertical),
            "-o" => self.split = Some(Dir::Horizontal),
            flag if flag.starts_with('-') => return false,
            file => self.paths.push(PathBuf::from(file)),
        }
        true
    }
}

/// The files and split flags of `args`.
fn parse_files(args: &[String]) -> Result<Files, String> {
    let mut files = Files::default();
    for arg in args {
        if !files.take(arg) {
            return Err(USAGE.to_string());
        }
    }
    Ok(files)
}

/// Open `files` in `editor`. An open error goes to the message line;
/// the other files open all the same. Without files, show the start
/// screen.
fn open_files(mut editor: Editor, files: &Files) -> Editor {
    if files.paths.is_empty() {
        editor.show_start_screen = true;
        return editor;
    }
    match editor.open_args(&files.paths, files.split) {
        Ok(message) => editor.set_info(message),
        Err(message) => editor.set_error(message),
    }
    editor
}

/// Start the editor in the terminal.
fn edit(files: &Files) -> Result<(), String> {
    let mut editor = Editor::new(Config::load());
    editor.recovery_dir = vibi::editor::recovery::default_dir();
    editor.use_recent_store(vibi::editor::recent::default_store());
    editor.registers.system_clipboard = true;
    vibi::app::run_in_terminal(open_files(editor, files)).map_err(|e| e.to_string())
}

/// `vibi --health`: print the language servers, configured formatters and
/// server roots for the working directory.
fn health() -> Result<bool, String> {
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    let root = vibi::editor::root::project_root(None, &cwd);
    let config = Config::load();
    print!("{}", vibi::lsp::registry::health(&config.lsp, &cwd, &root));
    if !config.formatters.is_empty() {
        println!("\nFormatters:");
        for spec in &config.formatters {
            let status = if vibi::program::find_program(spec.program()).is_some() {
                "found"
            } else {
                "not found"
            };
            println!("\n  {}", spec.command.join(" "));
            println!("    status:      {status}");
            println!("    languages:   {}", spec.languages.join(", "));
        }
    }
    Ok(true)
}

/// The options of `--headless`.
#[derive(Default)]
struct Headless {
    size: Option<(u16, u16)>,
    keys: String,
    print_screen: bool,
    print_text: bool,
    files: Files,
}

/// `vibi --headless`. Return `Ok(false)` if the final message is an error.
fn headless(args: &[String]) -> Result<bool, String> {
    let opts = parse_headless(args)?;
    let editor = open_files(Editor::new(Config::load()), &opts.files);
    let app = vibi::app::run_headless(editor, opts.size.unwrap_or((80, 24)), &opts.keys)?;
    if opts.print_screen {
        println!("{}", app.backend().screen.to_text());
    }
    if opts.print_text {
        print!("{}", app.editor.current().1.text);
    }
    Ok(!app
        .editor
        .message
        .as_ref()
        .is_some_and(|m| m.level == Level::Error))
}

fn parse_headless(args: &[String]) -> Result<Headless, String> {
    let mut opts = Headless::default();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--size" => opts.size = Some(parse_size(it.next().ok_or(USAGE)?)?),
            "--keys" => opts.keys.clone_from(it.next().ok_or(USAGE)?),
            "--print-screen" => opts.print_screen = true,
            "--print-text" => opts.print_text = true,
            other if !opts.files.take(other) => return Err(USAGE.to_string()),
            _ => {}
        }
    }
    Ok(opts)
}

/// `"100x30"` → `(100, 30)`.
fn parse_size(s: &str) -> Result<(u16, u16), String> {
    let (w, h) = s.split_once('x').ok_or(USAGE)?;
    Ok((w.parse().map_err(|_| USAGE)?, h.parse().map_err(|_| USAGE)?))
}

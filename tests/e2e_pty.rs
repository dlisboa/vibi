//! End-to-end tests: the real `vibi` binary in a pseudo-terminal.
//!
//! Each test starts the binary on a pty, types keys, and replays the
//! output with `testing::vt::Screen`. The VT parser accepts only the
//! sequences in `docs/terminal.md`.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use vibi::testing::pty::Pty;
use vibi::testing::vt::Screen;

const QUIET: Duration = Duration::from_millis(250);

fn binary() -> &'static Path {
    Path::new(env!("CARGO_BIN_EXE_vibi"))
}

fn tmp_copy(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("target/test-tmp/e2e")
        .join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create dir");
    let path = dir.join("hello.txt");
    fs::copy("tests/fixtures/hello.txt", &path).expect("copy fixture");
    path
}

/// The home directory of the vibi that these tests start: not the real one,
/// where vibi keeps the recent files of the user.
fn home() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/test-tmp/e2e/home")
}

/// Start vibi with `args` and the environment `env`, in `home()`. A `HOME`
/// in `env` replaces that directory.
fn spawn(args: &[&str], size: (u16, u16), env: &[(&str, &str)]) -> Pty {
    spawn_program(binary(), args, size, env)
}

/// `spawn` for another program: a shell that starts vibi.
fn spawn_program(program: &Path, args: &[&str], size: (u16, u16), env: &[(&str, &str)]) -> Pty {
    let home = home();
    let mut all = vec![("HOME", home.to_str().expect("utf-8 path"))];
    all.extend(env);
    Pty::spawn(program, args, size, &all).expect("spawn")
}

/// Start vibi on `file`, wait for the first frame, and return the pty and
/// the screen.
fn start(file: &Path, size: (u16, u16)) -> (Pty, Screen) {
    let mut pty = spawn(&[file.to_str().expect("utf-8 path")], size, &[]);
    let mut screen = Screen::new(size.0, size.1);
    screen.feed(
        &pty.read_until_quiet(Duration::from_millis(600))
            .expect("read"),
    );
    (pty, screen)
}

fn rows(screen: &Screen) -> Vec<String> {
    screen
        .surface
        .to_text()
        .split('\n')
        .map(str::to_string)
        .collect()
}

#[test]
fn opens_file_and_quits() {
    let path = tmp_copy("open_quit");
    let (mut pty, mut screen) = start(&path, (40, 8));
    assert!(screen.alt_screen);
    let rows = rows(&screen);
    assert_eq!(rows[0], "  1 hello from vibi");
    assert!(
        rows[6].contains("NOR") && rows[6].contains("hello.txt"),
        "{rows:?}"
    );
    assert_eq!(screen.visible_cursor(), Some((4, 0)));
    pty.write_keys(":q<CR>").expect("keys");
    screen.feed(&pty.read_until_quiet(QUIET).expect("read"));
    assert!(pty.wait(Duration::from_secs(2)).expect("wait").success());
    assert!(!screen.alt_screen, "vibi leaves the alternate screen");
    assert!(screen.cursor_visible);
}

#[test]
fn edits_and_saves() {
    let path = tmp_copy("edit_save");
    let (mut pty, _) = start(&path, (40, 8));
    pty.write_keys("ccbye<Esc>jdd:wq<CR>").expect("keys");
    assert!(pty.wait(Duration::from_secs(2)).expect("wait").success());
    assert_eq!(
        fs::read_to_string(&path).expect("read"),
        "bye\nthird line\n"
    );
}

#[test]
fn big_o_shows_two_windows_side_by_side() {
    let a = tmp_copy("split_files");
    let b = a.with_file_name("other.txt");
    fs::write(&b, "other file\n").expect("write");
    let args = ["-O", a.to_str().expect("utf-8"), b.to_str().expect("utf-8")];
    let mut pty = spawn(&args, (60, 8), &[]);
    let mut screen = Screen::new(60, 8);
    screen.feed(
        &pty.read_until_quiet(Duration::from_millis(600))
            .expect("read"),
    );
    let rows = rows(&screen);
    assert!(
        rows[0].starts_with("  1 hello from vibi") && rows[0].contains("│  1 other file"),
        "{rows:?}"
    );
    assert!(
        rows[6].contains("hello.txt") && rows[6].contains("other.txt"),
        "two status lines: {rows:?}"
    );
    assert_eq!(screen.visible_cursor(), Some((4, 0)), "focus on the left");
    pty.write_keys(":qa<CR>").expect("keys");
    assert!(pty.wait(Duration::from_secs(2)).expect("wait").success());
}

#[test]
fn read_only_file_refuses_insert_mode() {
    use std::os::unix::fs::PermissionsExt;
    let path = tmp_copy("read_only");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).expect("chmod");
    let (mut pty, mut screen) = start(&path, (40, 8));
    assert!(rows(&screen)[6].contains("[RO]"), "{:?}", rows(&screen));
    pty.write_keys("ixy").expect("keys");
    screen.feed(&pty.read_until_quiet(QUIET).expect("read"));
    let shown = screen.surface.to_text();
    assert!(shown.contains("Buffer is not modifiable"), "{shown}");
    assert!(!shown.contains("INS"), "{shown}");
    assert!(shown.contains("hello from vibi"), "{shown}");
    pty.write_keys("<Esc>:q<CR>").expect("keys");
    assert!(pty.wait(Duration::from_secs(2)).expect("wait").success());
}

#[test]
fn resize_redraws() {
    let path = tmp_copy("resize");
    let (mut pty, _) = start(&path, (40, 8));
    pty.resize(30, 5).expect("resize");
    let mut screen = Screen::new(30, 5);
    screen.feed(
        &pty.read_until_quiet(Duration::from_millis(500))
            .expect("read"),
    );
    let rows = rows(&screen);
    assert!(
        rows.get(3).is_some_and(|r| r.contains("NOR")),
        "status on the last-but-one row: {rows:?}"
    );
    pty.write_keys(":q<CR>").expect("keys");
    assert!(pty.wait(Duration::from_secs(2)).expect("wait").success());
}

#[test]
fn panic_restores_terminal() {
    let path = tmp_copy("panic");
    let args = [path.to_str().expect("utf-8")];
    let mut pty = spawn(&args, (40, 8), &[("VIBI_DEBUG_PANIC", "1")]);
    let out = pty
        .read_until_quiet(Duration::from_millis(800))
        .expect("read");
    let status = pty.wait(Duration::from_secs(2)).expect("wait");
    assert!(!status.success());
    let text = String::from_utf8_lossy(&out);
    let restore_at = text
        .rfind("\x1b[?1049l")
        .expect("leaves the alternate screen");
    let message_at = text
        .find("VIBI_DEBUG_PANIC")
        .expect("the panic message is printed");
    assert!(
        restore_at < message_at,
        "the terminal is restored before the message"
    );
    assert!(
        text[..message_at].contains("\x1b[?25h"),
        "the cursor is shown"
    );
}

/// The recovery files under the home directory `home`.
fn recovery_files(home: &Path) -> Vec<PathBuf> {
    fs::read_dir(home.join("Library/Application Support/vibi/recovery"))
        .into_iter()
        .flatten()
        .map(|entry| entry.expect("entry").path())
        .collect()
}

#[test]
fn panic_saves_unsaved_text_and_recover_loads_it() {
    let path = tmp_copy("panic_recover");
    let home = path.with_file_name("home");
    let home_arg = home.to_str().expect("utf-8");
    let before = fs::read_to_string(&path).expect("read");
    let args = [path.to_str().expect("utf-8")];

    let env = [("VIBI_DEBUG_PANIC", "<C-y>"), ("HOME", home_arg)];
    let mut pty = spawn(&args, (90, 10), &env);
    pty.read_until_quiet(Duration::from_millis(600))
        .expect("read");
    pty.write_keys("iunsaved <C-y>").expect("keys");
    let out = pty.read_until_quiet(QUIET).expect("read");
    assert!(!pty.wait(Duration::from_secs(2)).expect("wait").success());
    let out = String::from_utf8_lossy(&out);
    let restore_at = out.rfind("\x1b[?1049l").expect("leaves the screen");
    let report_at = out.rfind(":recover").expect("the report names :recover");
    assert!(restore_at < report_at, "the report is on the shell screen");
    assert!(out[restore_at..].contains("hello.txt"), "{out}");
    assert_eq!(fs::read_to_string(&path).expect("read"), before);
    assert_eq!(recovery_files(&home).len(), 1);

    let mut pty = spawn(&args, (90, 10), &[("HOME", home_arg)]);
    pty.read_until_quiet(Duration::from_millis(600))
        .expect("read");
    pty.write_keys(":recover<CR>:wq<CR>").expect("keys");
    pty.read_until_quiet(QUIET).expect("read");
    assert!(pty.wait(Duration::from_secs(2)).expect("wait").success());
    assert_eq!(
        fs::read_to_string(&path).expect("read"),
        format!("unsaved {before}")
    );
    assert_eq!(recovery_files(&home).len(), 0);
}

/// The saved list of recent files under the home directory `home`.
fn recent_list(home: &Path) -> PathBuf {
    home.join("Library/Application Support/vibi/recent")
}

#[test]
fn the_recent_files_stay_after_a_restart() {
    let path = tmp_copy("recent");
    let home = path.with_file_name("home");
    let env = [("HOME", home.to_str().expect("utf-8"))];
    let mut pty = spawn(&[path.to_str().expect("utf-8")], (60, 12), &env);
    pty.read_until_quiet(Duration::from_millis(600))
        .expect("read");
    pty.write_keys(":q<CR>").expect("keys");
    assert!(pty.wait(Duration::from_secs(2)).expect("wait").success());
    let saved = fs::read_to_string(recent_list(&home)).expect("the list is saved");
    assert_eq!(saved, format!("{}\n", path.display()));

    let mut pty = spawn(&[], (60, 12), &env);
    pty.read_until_quiet(Duration::from_millis(600))
        .expect("read");
    pty.write_keys("<Space>o<CR>").expect("keys");
    pty.read_until_quiet(QUIET).expect("read");
    pty.write_keys(":s/hello/again/<CR>:wq<CR>").expect("keys");
    pty.read_until_quiet(QUIET).expect("read");
    assert!(pty.wait(Duration::from_secs(2)).expect("wait").success());
    let text = fs::read_to_string(&path).expect("read");
    assert!(text.starts_with("again from vibi"), "{text}");
}

#[test]
fn headless_does_not_read_or_write_the_recent_files() {
    let path = tmp_copy("recent_headless");
    let home = path.with_file_name("home");
    let run = |keys: &str| {
        let out = std::process::Command::new(binary())
            .env("HOME", &home)
            .args(["--headless", "--keys", keys, "--print-screen"])
            .arg(&path)
            .output()
            .expect("run headless");
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    run("");
    assert!(!recent_list(&home).exists(), "headless saved the list");
    let list = recent_list(&home);
    fs::create_dir_all(list.parent().expect("dir")).expect("create dir");
    let other = path.with_file_name("other.txt");
    fs::write(&other, "x\n").expect("write");
    let saved = format!("{}\n", other.display());
    fs::write(&list, &saved).expect("write");
    let screen = run("<Space>o");
    assert!(!screen.contains("other.txt"), "{screen}");
    assert_eq!(fs::read_to_string(&list).expect("read"), saved);
}

#[test]
fn only_documented_escapes() {
    let path = tmp_copy("escapes");
    let (mut pty, mut screen) = start(&path, (50, 10));
    pty.write_keys("jwcwnew<Esc>/line<CR>nGgg<C-d>ixyz<Esc>u:w<CR>:q<CR>")
        .expect("keys");
    screen.feed(&pty.read_until_quiet(QUIET).expect("read"));
    assert!(pty.wait(Duration::from_secs(2)).expect("wait").success());
    assert_eq!(screen.unsupported, Vec::<String>::new());
}

#[test]
fn headless_prints_screen_and_text() {
    let out = std::process::Command::new(binary())
        .args([
            "--headless",
            "--size",
            "30x5",
            "--keys",
            "ddp",
            "--print-screen",
            "--print-text",
            "tests/fixtures/hello.txt",
        ])
        .output()
        .expect("run headless");
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("  1 second line"), "{stdout}");
    assert!(
        stdout.ends_with("second line\nhello from vibi\nthird line\n"),
        "{stdout}"
    );
}

#[test]
fn headless_error_exit_status() {
    let out = std::process::Command::new(binary())
        .args(["--headless", "--keys", ":nope<CR>"])
        .output()
        .expect("run headless");
    assert_eq!(out.status.code(), Some(1));
}

#[test]
fn bang_command_suspends_and_resumes() {
    let path = tmp_copy("bang");
    let (mut pty, _) = start(&path, (40, 8));
    pty.write_keys(":!echo vibi-shell-test<CR>").expect("keys");
    let out = String::from_utf8_lossy(&pty.read_until_quiet(QUIET).expect("read")).into_owned();
    assert!(
        out.contains("\x1b[?1049l"),
        "leaves the alternate screen for the command"
    );
    assert!(
        out.contains("vibi-shell-test"),
        "the command output is visible: {out:?}"
    );
    assert!(out.contains("Press ENTER"));
    pty.write_keys("<CR>").expect("keys");
    let mut screen = Screen::new(40, 8);
    screen.feed(&pty.read_until_quiet(QUIET).expect("read"));
    assert!(screen.alt_screen, "back on the alternate screen");
    assert!(
        rows(&screen)[0].contains("hello from vibi"),
        "the editor redraws everything"
    );
    pty.write_keys(":q<CR>").expect("keys");
    assert!(pty.wait(Duration::from_secs(2)).expect("wait").success());
}

#[test]
fn startuptime_writes_the_log_at_the_first_frame_and_at_exit() {
    let path = tmp_copy("startuptime");
    let log = path.with_file_name("startup.out");
    let size = (40, 8);
    let args = [
        "--startuptime",
        log.to_str().expect("utf-8 path"),
        path.to_str().expect("utf-8 path"),
    ];
    let mut pty = spawn(&args, size, &[]);
    pty.read_until_quiet(Duration::from_millis(600))
        .expect("read");
    let first = fs::read_to_string(&log).expect("log after the first frame");
    assert!(first.contains("# loaded: "), "{first}");
    assert!(first.contains("terminal: raw mode on"), "{first}");
    assert!(first.contains("file: read "), "{first}");
    assert!(first.contains("ready: first frame drawn"), "{first}");
    assert!(!first.contains("exit"), "{first}");
    pty.write_keys(":q<CR>").expect("keys");
    assert!(pty.wait(Duration::from_secs(2)).expect("wait").success());
    let last = fs::read_to_string(&log).expect("log at exit");
    assert!(last.trim_end().ends_with("exit"), "{last}");
}

#[test]
fn startuptime_shows_the_language_server_starting_after_the_first_frame() {
    let path = tmp_copy("startuptime_lsp").with_file_name("hello.rs");
    fs::write(&path, "fn main() {}\n").expect("write");
    let log = path.with_file_name("startup_lsp.out");
    let args = [
        "--startuptime",
        log.to_str().expect("utf-8 path"),
        path.to_str().expect("utf-8 path"),
    ];
    let mut pty = spawn(&args, (40, 8), &[]);
    pty.read_until_quiet(Duration::from_millis(600))
        .expect("read");
    pty.write_keys(":q<CR>").expect("keys");
    assert!(pty.wait(Duration::from_secs(2)).expect("wait").success());
    let text = fs::read_to_string(&log).expect("log");
    let line_of = |what: &str| text.lines().position(|l| l.contains(what));
    let ready = line_of("ready: first frame").expect("ready mark");
    let lsp = line_of("lsp: enabled after the first frame").expect("lsp mark");
    assert!(ready < lsp, "{text}");
    assert!(line_of("lsp: enabled").is_some_and(|i| i > ready), "{text}");
}

/// Alt and Ctrl-digit keys reach the real editor through the real decoder,
/// in each form that a terminal can send: `ESC o`, kitty `CSI 111;3u` and
/// kitty `CSI 57;5u` for `<C-9>`.
#[test]
fn widen_keys_arrive_in_every_encoding() {
    for (name, bytes) in [
        ("esc_prefix", b"\x1bo".as_slice()),
        ("kitty_alt", b"\x1b[111;3u".as_slice()),
        ("kitty_ctrl_9", b"\x1b[57;5u".as_slice()),
    ] {
        let path = tmp_copy(&format!("widen_{name}"));
        let (mut pty, mut screen) = start(&path, (40, 8));
        pty.write_raw(bytes).expect("write");
        screen.feed(&pty.read_until_quiet(QUIET).expect("read"));
        let status = rows(&screen)[6].clone();
        assert!(status.contains("VIS"), "{name}: {status:?}");
        pty.write_keys("<Esc>:q<CR>").expect("keys");
        assert!(pty.wait(Duration::from_secs(2)).expect("wait").success());
    }
}

#[test]
fn ctrl_z_and_stop_suspend_to_shell_and_resume_with_resize() {
    let path = tmp_copy("suspend");
    let mut pty = spawn_program(Path::new("/bin/zsh"), &["-f", "-i", "-m"], (40, 8), &[]);
    pty.read_until_quiet(QUIET).expect("read prompt");

    let launch = format!(
        "'{}' '{}'\r",
        binary().display(),
        path.to_str().expect("utf-8 path")
    );
    pty.write_raw(launch.as_bytes()).expect("launch vibi");
    let start_bytes = pty
        .read_until_quiet(Duration::from_millis(800))
        .expect("read vibi");
    let alt_start = start_bytes
        .windows(8)
        .position(|w| w == b"\x1b[?1049h")
        .unwrap_or_else(|| {
            panic!(
                "vibi starts on the alternate screen: {:?}",
                String::from_utf8_lossy(&start_bytes)
            )
        });
    let mut screen = Screen::new(40, 8);
    screen.feed(&start_bytes[alt_start..]);
    assert!(screen.alt_screen, "vibi starts on the alternate screen");
    assert!(rows(&screen)[0].contains("hello from vibi"));

    // `<C-z>` suspends vibi back to zsh.
    pty.write_keys("<C-z>").expect("ctrl-z");
    let suspended =
        String::from_utf8_lossy(&pty.read_until_quiet(QUIET).expect("read")).into_owned();
    assert!(
        suspended.contains("\x1b[?1049l"),
        "leaves the alternate screen on suspend: {suspended:?}"
    );
    assert!(
        suspended.contains("suspended"),
        "zsh reports the suspended job: {suspended:?}"
    );

    // Run a command in the shell and resize the terminal while suspended.
    pty.write_raw(b"echo vibi-in-shell\r").expect("echo");
    let shell_out =
        String::from_utf8_lossy(&pty.read_until_quiet(QUIET).expect("read")).into_owned();
    assert!(
        shell_out.contains("vibi-in-shell"),
        "shell receives stdin while vibi is suspended: {shell_out:?}"
    );
    pty.resize(30, 6).expect("resize while suspended");

    // `fg` resumes vibi, enters alt screen, and redraws at the new size.
    pty.write_raw(b"fg\r").expect("fg");
    let resumed_bytes = pty
        .read_until_quiet(Duration::from_millis(500))
        .expect("read resumed");
    let alt_at = resumed_bytes
        .windows(8)
        .position(|w| w == b"\x1b[?1049h")
        .expect("re-enters the alternate screen on fg");
    let mut resumed = Screen::new(30, 6);
    resumed.feed(&resumed_bytes[alt_at..]);
    assert!(resumed.alt_screen);
    let r = rows(&resumed);
    assert!(r[0].contains("hello from vibi"), "redrawn text: {r:?}");
    assert!(
        r.get(4).is_some_and(|row| row.contains("NOR")),
        "status line matches the resized 30x6 screen: {r:?}"
    );

    // `:stop` suspends vibi again, and `fg` resumes it.
    pty.write_keys(":stop<CR>").expect(":stop");
    let stopped = String::from_utf8_lossy(&pty.read_until_quiet(QUIET).expect("read")).into_owned();
    assert!(stopped.contains("\x1b[?1049l"), "{stopped:?}");
    assert!(stopped.contains("suspended"), "{stopped:?}");

    pty.write_raw(b"fg\r").expect("fg again");
    let resumed2 = pty
        .read_until_quiet(Duration::from_millis(500))
        .expect("read resumed again");
    let alt_at2 = resumed2
        .windows(8)
        .position(|w| w == b"\x1b[?1049h")
        .expect("re-enters alt screen after :stop");
    let mut screen2 = Screen::new(30, 6);
    screen2.feed(&resumed2[alt_at2..]);
    assert!(rows(&screen2)[0].contains("hello from vibi"));

    pty.write_keys(":q<CR>").expect("quit vibi");
    pty.read_until_quiet(QUIET).expect("read after quit");
    pty.write_raw(b"exit\r").expect("exit zsh");
    assert!(pty.wait(Duration::from_secs(2)).expect("wait").success());
}

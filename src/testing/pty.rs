//! A pseudo-terminal for end-to-end tests: run the real `vibi` binary,
//! type keys into it, and read what it writes.
//!
//! This is one of the two files where `unsafe` is permitted (with
//! `term/sys.rs`). It calls `openpty`, `setsid` and `ioctl` to give the
//! child a controlling terminal of a known size.
//!
//! ```text
//! test ──write_keys──▶ master fd ══ pty ══ slave fd ──▶ vibi (stdin)
//! test ◀─read_until_quiet── master fd ◀═══════════════ vibi (stdout)
//! ```

use std::ffi::{c_char, c_int, c_ulong, c_void};
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use crate::input::key::{KeyCode, KeyEvent, Mods};
use crate::input::notation::parse_keys;
use crate::term::sys::poll_readable;

/// `_IO('t', 97)`: make the terminal the controlling terminal.
const TIOCSCTTY: c_ulong = 0x2000_7461;
/// `_IOW('t', 103, struct winsize)`: set the window size.
const TIOCSWINSZ: c_ulong = 0x8008_7467;
/// After `<Esc>`, wait longer than `ESC_TIMEOUT`, so that the next key is
/// not read as an Alt key.
const AFTER_ESC: Duration = Duration::from_millis(60);

#[repr(C)]
struct WinSize {
    rows: u16,
    cols: u16,
    xpixel: u16,
    ypixel: u16,
}

impl WinSize {
    fn new(cols: u16, rows: u16) -> Self {
        Self {
            rows,
            cols,
            xpixel: 0,
            ypixel: 0,
        }
    }
}

unsafe extern "C" {
    fn openpty(
        master: *mut c_int,
        slave: *mut c_int,
        name: *mut c_char,
        termp: *const c_void,
        winp: *const WinSize,
    ) -> c_int;
    fn setsid() -> c_int;
    fn ioctl(fd: c_int, request: c_ulong, ...) -> c_int;
}

/// A child process on a pseudo-terminal.
#[derive(Debug)]
pub struct Pty {
    master: File,
    child: Child,
}

impl Pty {
    /// Start `program` with `args` on a new pty of `size` (columns, rows),
    /// with extra environment variables `env`.
    ///
    /// # Errors
    ///
    /// Fails if the pty cannot be created or the program cannot start.
    pub fn spawn(
        program: &Path,
        args: &[&str],
        size: (u16, u16),
        env: &[(&str, &str)],
    ) -> io::Result<Pty> {
        let (master, slave) = open_pty(size)?;
        let mut command = Command::new(program);
        command
            .args(args)
            .env("TERM", "xterm-256color")
            .envs(env.iter().copied());
        command.stdin(Stdio::from(slave.try_clone()?));
        command.stdout(Stdio::from(slave.try_clone()?));
        command.stderr(Stdio::from(slave));
        // SAFETY: the closure runs in the child after fork. It calls only
        // the async-signal-safe functions setsid and ioctl.
        unsafe {
            command.pre_exec(|| {
                setsid();
                ioctl(0, TIOCSCTTY, 0);
                Ok(())
            });
        }
        let child = command.spawn()?;
        Ok(Pty { master, child })
    }

    /// Type the keys in `notation` (Vim notation), one key at a time.
    ///
    /// # Errors
    ///
    /// Fails if the notation is invalid or the write fails.
    pub fn write_keys(&mut self, notation: &str) -> io::Result<()> {
        let keys = parse_keys(notation).map_err(io::Error::other)?;
        for key in keys {
            self.master.write_all(&encode_key(key))?;
            if key.code == KeyCode::Esc {
                self.master.flush()?;
                std::thread::sleep(AFTER_ESC);
            }
        }
        self.master.flush()
    }

    /// Write `bytes` to the terminal as they are, for sequences that Vim
    /// notation cannot say (for example `ESC [ 111 ; 3 u`).
    ///
    /// # Errors
    ///
    /// Fails if the write fails.
    pub fn write_raw(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.master.write_all(bytes)?;
        self.master.flush()
    }

    /// Read all output until no byte arrives for `quiet`, or the child
    /// closes the terminal.
    ///
    /// # Errors
    ///
    /// Fails if a read fails for another reason than the end of output.
    pub fn read_until_quiet(&mut self, quiet: Duration) -> io::Result<Vec<u8>> {
        let mut out = Vec::new();
        let mut buf = [0u8; 8192];
        let wait = i32::try_from(quiet.as_millis()).unwrap_or(i32::MAX);
        while poll_readable(self.master.as_raw_fd(), wait)? {
            match self.master.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => out.extend_from_slice(&buf[..n]),
                Err(e) if e.raw_os_error() == Some(5) => break,
                Err(e) => return Err(e),
            }
        }
        Ok(out)
    }

    /// Change the pty size. The child gets `SIGWINCH`.
    ///
    /// # Errors
    ///
    /// Returns the OS error if the call fails.
    pub fn resize(&mut self, cols: u16, rows: u16) -> io::Result<()> {
        let win = WinSize::new(cols, rows);
        // SAFETY: TIOCSWINSZ reads one `struct winsize` from the pointer,
        // which is valid for the call.
        let ret = unsafe { ioctl(self.master.as_raw_fd(), TIOCSWINSZ, &raw const win) };
        if ret == -1 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }

    /// Wait up to `timeout` for the child to exit. Kill it after that.
    ///
    /// # Errors
    ///
    /// Fails if the child cannot be waited for.
    pub fn wait(&mut self, timeout: Duration) -> io::Result<ExitStatus> {
        let start = Instant::now();
        loop {
            if let Some(status) = self.child.try_wait()? {
                return Ok(status);
            }
            if start.elapsed() > timeout {
                self.child.kill()?;
                return self.child.wait();
            }
            let _ = self.read_until_quiet(Duration::from_millis(20));
        }
    }
}

impl Drop for Pty {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Open a pty pair of `size` (columns, rows). Return (master, slave).
fn open_pty(size: (u16, u16)) -> io::Result<(File, File)> {
    let (mut master_fd, mut slave_fd) = (0, 0);
    let win = WinSize::new(size.0, size.1);
    // SAFETY: the pointers are valid for the call. openpty writes two
    // file descriptors and reads `win`. A null name and termios are
    // allowed.
    let ret = unsafe {
        openpty(
            &raw mut master_fd,
            &raw mut slave_fd,
            std::ptr::null_mut(),
            std::ptr::null(),
            &raw const win,
        )
    };
    if ret != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: openpty succeeded, so both descriptors are open and owned by
    // us only. Each `File` closes its descriptor once.
    Ok(unsafe { (File::from_raw_fd(master_fd), File::from_raw_fd(slave_fd)) })
}

/// The bytes that a terminal sends for `key`. The inverse of
/// `term::decode` for the keys that tests use.
pub fn encode_key(key: KeyEvent) -> Vec<u8> {
    // Ctrl with a digit has no legacy byte. A terminal that has the kitty
    // keyboard protocol on sends `CSI code ; mods u` (see `escape::ENABLE_KEY_REPORTING`).
    if let KeyCode::Char(c) = key.code
        && c.is_ascii_digit()
        && key.mods.contains(Mods::CTRL)
    {
        let mods = 1 + 4 + if key.mods.contains(Mods::ALT) { 2 } else { 0 };
        return format!("\x1b[{};{mods}u", u32::from(c)).into_bytes();
    }
    let mut out = Vec::new();
    if key.mods.contains(Mods::ALT) {
        out.push(0x1b);
    }
    match key.code {
        KeyCode::Char(c) if key.mods.contains(Mods::CTRL) => out.push(ctrl_byte(c)),
        KeyCode::Char(c) => out.extend_from_slice(c.to_string().as_bytes()),
        KeyCode::Esc => out.push(0x1b),
        KeyCode::Enter => out.push(b'\r'),
        KeyCode::Backspace => out.push(0x7f),
        KeyCode::Tab => out.push(b'\t'),
        KeyCode::BackTab => out.extend_from_slice(b"\x1b[Z"),
        KeyCode::Up => out.extend_from_slice(b"\x1b[A"),
        KeyCode::Down => out.extend_from_slice(b"\x1b[B"),
        KeyCode::Right => out.extend_from_slice(b"\x1b[C"),
        KeyCode::Left => out.extend_from_slice(b"\x1b[D"),
        KeyCode::Home => out.extend_from_slice(b"\x1b[H"),
        KeyCode::End => out.extend_from_slice(b"\x1b[F"),
        KeyCode::Delete => out.extend_from_slice(b"\x1b[3~"),
        KeyCode::Insert => out.extend_from_slice(b"\x1b[2~"),
        KeyCode::PageUp => out.extend_from_slice(b"\x1b[5~"),
        KeyCode::PageDown => out.extend_from_slice(b"\x1b[6~"),
        KeyCode::F(n) => out.extend_from_slice(format!("\x1b[{}~", 10 + n).as_bytes()),
    }
    out
}

/// The control byte for `<C-c>`: the low 5 bits of the char.
fn ctrl_byte(c: char) -> u8 {
    match c {
        ' ' => 0,
        c => u8::try_from(u32::from(c.to_ascii_uppercase()) & 0x1f).unwrap_or(0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::notation::key;
    use crate::term::decode::{DecodedInput, Decoder};

    #[test]
    fn encode_then_decode_roundtrips() {
        for k in [
            "a", "é", "<C-w>", "<Esc>", "<CR>", "<BS>", "<Tab>", "<Up>", "<A-j>", "<Del>",
            "<S-Tab>", "<C-9>", "<C-0>",
        ] {
            let mut d = Decoder::default();
            let mut out = d.feed(&encode_key(key(k)));
            out.extend(d.flush_pending());
            assert_eq!(out, vec![DecodedInput::Key(key(k))], "{k}");
        }
    }
}

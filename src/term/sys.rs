//! FFI to the macOS C library: termios, window size, poll and signals.
//!
//! This is one of the two files where `unsafe` is permitted. Each public
//! function here is a safe wrapper. It checks the C return value and turns
//! `-1` into an `io::Error`.
//!
//! The struct layouts and constants are for Darwin (macOS) on 64-bit Apple
//! Silicon, from `<sys/termios.h>`, `<sys/ttycom.h>` and `<poll.h>`. vibi
//! supports no other platform (ADR 0002).

use std::ffi::{c_int, c_ulong, c_void};
use std::io;

/// Darwin `tcflag_t` is `unsigned long`.
type TcFlag = c_ulong;
/// Darwin `speed_t` is `unsigned long`.
type Speed = c_ulong;
/// Darwin `NCCS`.
const NCCS: usize = 20;
/// Index of `VMIN` in `c_cc`.
const VMIN: usize = 16;
/// Index of `VTIME` in `c_cc`.
const VTIME: usize = 17;
/// `tcsetattr` action: apply now.
const TCSANOW: c_int = 0;
/// `ioctl` request to read the window size: `_IOR('t', 104, struct winsize)`.
const TIOCGWINSZ: c_ulong = 0x4008_7468;
/// `poll` event: data to read.
const POLLIN: i16 = 0x1;
/// The terminal-stop signal on macOS (`<sys/signal.h>`).
pub const SIGTSTP: c_int = 18;
/// The window-size-change signal on macOS.
pub const SIGWINCH: c_int = 28;
/// Default signal disposition (`SIG_DFL` in `<sys/signal.h>`).
const SIG_DFL: usize = 0;
/// Error sentinel returned by `signal` (`SIG_ERR` in `<sys/signal.h>`).
const SIG_ERR: usize = usize::MAX;

/// The terminal settings (`struct termios` on Darwin).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
#[expect(
    clippy::struct_field_names,
    reason = "the names of the C struct fields"
)]
pub struct Termios {
    c_iflag: TcFlag,
    c_oflag: TcFlag,
    c_cflag: TcFlag,
    c_lflag: TcFlag,
    c_cc: [u8; NCCS],
    c_ispeed: Speed,
    c_ospeed: Speed,
}

#[repr(C)]
#[expect(
    clippy::struct_field_names,
    reason = "the names of the C struct fields"
)]
struct WinSize {
    ws_row: u16,
    ws_col: u16,
    ws_xpixel: u16,
    ws_ypixel: u16,
}

#[repr(C)]
struct PollFd {
    fd: c_int,
    events: i16,
    revents: i16,
}

unsafe extern "C" {
    fn tcgetattr(fd: c_int, termios: *mut Termios) -> c_int;
    fn tcsetattr(fd: c_int, action: c_int, termios: *const Termios) -> c_int;
    fn cfmakeraw(termios: *mut Termios);
    fn ioctl(fd: c_int, request: c_ulong, ...) -> c_int;
    fn poll(fds: *mut PollFd, nfds: u32, timeout: c_int) -> c_int;
    fn signal(signum: c_int, handler: usize) -> usize;
    fn raise(signum: c_int) -> c_int;
    fn isatty(fd: c_int) -> c_int;
    fn read(fd: c_int, buf: *mut c_void, count: usize) -> isize;
}

/// Turn a C return value into a `Result`: `-1` is the error in `errno`.
fn check(ret: c_int) -> io::Result<c_int> {
    if ret == -1 {
        Err(io::Error::last_os_error())
    } else {
        Ok(ret)
    }
}

/// Read the terminal settings of `fd`.
///
/// # Errors
///
/// Returns the OS error if the call fails.
pub fn get_termios(fd: c_int) -> io::Result<Termios> {
    let mut termios = std::mem::MaybeUninit::<Termios>::uninit();
    // SAFETY: tcgetattr writes a full `struct termios` to the pointer on
    // success. We read the value only if it returns 0.
    check(unsafe { tcgetattr(fd, termios.as_mut_ptr()) })?;
    // SAFETY: tcgetattr succeeded, so the value is initialized.
    Ok(unsafe { termios.assume_init() })
}

/// Apply terminal settings to `fd` now.
///
/// # Errors
///
/// Returns the OS error if the call fails.
pub fn set_termios(fd: c_int, termios: &Termios) -> io::Result<()> {
    // SAFETY: the pointer is valid for the duration of the call, and
    // tcsetattr only reads from it.
    check(unsafe { tcsetattr(fd, TCSANOW, termios) }).map(drop)
}

/// A copy of `termios` in raw mode: no echo, no line buffering, no signal
/// keys, no output processing. `read` returns after 1 byte.
pub fn make_raw(termios: &Termios) -> Termios {
    let mut raw = *termios;
    // SAFETY: cfmakeraw only changes fields of the struct it gets.
    unsafe { cfmakeraw(&raw mut raw) };
    raw.c_cc[VMIN] = 1;
    raw.c_cc[VTIME] = 0;
    raw
}

/// The size of the terminal on stdout, as `(columns, rows)`. Some ptys
/// report 0 × 0 when no size is set; `terminal_size` handles that.
///
/// # Errors
///
/// Returns the OS error if the call fails.
pub fn window_size() -> io::Result<(u16, u16)> {
    let mut size = WinSize {
        ws_row: 0,
        ws_col: 0,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    // SAFETY: TIOCGWINSZ writes one `struct winsize` to the pointer, which
    // is valid for the duration of the call.
    check(unsafe { ioctl(1, TIOCGWINSZ, &raw mut size) })?;
    Ok((size.ws_col, size.ws_row))
}

/// Wait up to `timeout_ms` for data to read on `fd`. Return true if data
/// is available. A negative timeout waits forever.
///
/// # Errors
///
/// Returns the OS error if the call fails.
pub fn poll_readable(fd: c_int, timeout_ms: i32) -> io::Result<bool> {
    let mut pfd = PollFd {
        fd,
        events: POLLIN,
        revents: 0,
    };
    // SAFETY: the pointer refers to one valid `pollfd` for the duration of
    // the call, and nfds is 1.
    let ready = unsafe { poll(&raw mut pfd, 1, timeout_ms) };
    match check(ready) {
        Ok(n) => Ok(n > 0),
        Err(e) if e.kind() == io::ErrorKind::Interrupted => Ok(false),
        Err(e) => Err(e),
    }
}

/// Install `handler` for `SIGWINCH`. The handler runs in signal context:
/// it must only store to an atomic.
pub fn on_sigwinch(handler: extern "C" fn(c_int)) {
    // SAFETY: `signal` with a valid function pointer has no memory-safety
    // conditions. The handler contract is in this function's doc.
    unsafe { signal(SIGWINCH, handler as usize) };
}

/// Suspend the process with `SIGTSTP` until the shell sends `SIGCONT`.
///
/// Resets `SIGTSTP` to `SIG_DFL` before raising it so the process stops
/// cleanly, then restores the previous disposition after resume.
///
/// # Errors
///
/// Returns the OS error if `raise` fails.
pub fn suspend_self() -> io::Result<()> {
    // SAFETY: `signal` with `SIG_DFL` sets the default disposition for
    // `SIGTSTP` and has no memory-safety conditions.
    let prev = unsafe { signal(SIGTSTP, SIG_DFL) };
    // SAFETY: `raise(SIGTSTP)` sends a terminal-stop signal to this process.
    let ret = unsafe { raise(SIGTSTP) };
    let err = (ret != 0).then(io::Error::last_os_error);
    if prev != SIG_ERR {
        // SAFETY: `prev` is the disposition returned by `signal` above.
        unsafe { signal(SIGTSTP, prev) };
    }
    err.map_or(Ok(()), Err)
}

/// True if `fd` is a terminal.
pub fn is_tty(fd: c_int) -> bool {
    // SAFETY: isatty has no pointer arguments.
    unsafe { isatty(fd) == 1 }
}

/// Read up to `buf.len()` bytes from `fd`, with no buffer in between.
///
/// `std::io::stdin()` has its own buffer. Bytes in that buffer are not
/// visible to `poll`, so the input loop uses this function instead.
///
/// # Errors
///
/// Returns the OS error if the call fails.
pub fn read_fd(fd: c_int, buf: &mut [u8]) -> io::Result<usize> {
    // SAFETY: the pointer and length describe `buf`, which is valid and
    // writable for the duration of the call.
    let n = unsafe { read(fd, buf.as_mut_ptr().cast::<c_void>(), buf.len()) };
    usize::try_from(n).map_err(|_| io::Error::last_os_error())
}

/// The terminal size, or 80 × 24 if the terminal does not report one (an
/// error, or 0 columns or 0 rows).
pub fn terminal_size() -> (u16, u16) {
    window_size()
        .ok()
        .filter(|&(w, h)| w > 0 && h > 0)
        .unwrap_or((80, 24))
}

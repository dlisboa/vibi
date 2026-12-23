//! Backends: where a frame goes. The real terminal, or a test grid.
//!
//! `App` draws each frame into a `Surface` and gives it to a `Backend`
//! with the previous frame and the cursor state. Two backends exist:
//!
//! - `TerminalBackend` writes the changed cells as escape sequences, in
//!   one `write` call, inside a synchronized update. The terminal shows
//!   the full frame at once, with no tearing.
//! - `TestBackend` keeps the frame in memory, for the headless harness.
//!
//! The cursor position and shape are part of the same write, so that the
//! terminal never shows the cursor in an old place.

use std::io::{self, Write};

use super::escape;
use super::sys;
use crate::core::rect::Rect;
use crate::ui::cursor::CursorState;
use crate::ui::style::Style;
use crate::ui::surface::Surface;

/// A place that can show frames.
pub trait Backend {
    /// The size of the screen, as `(columns, rows)`.
    fn size(&self) -> (u16, u16);

    /// Show `frame`. `prev` is the frame that is on the screen now.
    ///
    /// # Errors
    ///
    /// Returns the error of the write.
    fn draw(&mut self, frame: &Surface, prev: &Surface, cursor: CursorState) -> io::Result<()>;

    /// True if this backend is a real terminal that a shell command can
    /// use (`:!cmd`).
    fn interactive(&self) -> bool {
        false
    }

    /// Give the terminal back to the shell: leave the alternate screen and
    /// raw mode.
    ///
    /// # Errors
    ///
    /// Returns the error of a terminal call.
    fn suspend(&mut self) -> io::Result<()> {
        Ok(())
    }

    /// Stop the editor process with `SIGTSTP` until the shell resumes it.
    /// Non-interactive backends do nothing.
    ///
    /// # Errors
    ///
    /// Returns the OS error if raising `SIGTSTP` fails.
    fn stop_process(&mut self) -> io::Result<()> {
        Ok(())
    }

    /// Take the terminal again after `suspend`.
    ///
    /// # Errors
    ///
    /// Returns the error of a terminal call.
    fn resume(&mut self) -> io::Result<()> {
        Ok(())
    }

    /// Read the screen size from the terminal again, after `SIGWINCH` or
    /// after resuming from a suspend.
    fn refresh_size(&mut self) {}

    /// Turn the mouse reports on or off (`Options::mouse`).
    fn set_mouse(&mut self, _on: bool) {}

    /// Ask the terminal for its background color (OSC 11). The reply
    /// comes on stdin and arrives as `Event::Background`. A backend
    /// without a terminal does nothing.
    fn request_background(&mut self) {}
}

/// The real terminal, or any writer in tests.
#[derive(Debug)]
pub struct TerminalBackend<W: Write> {
    out: W,
    size: (u16, u16),
    truecolor: bool,
    mouse: bool,
}

impl<W: Write> TerminalBackend<W> {
    /// A backend that writes to `out`, with an initial screen size.
    pub fn new(out: W, size: (u16, u16)) -> Self {
        Self {
            out,
            size,
            truecolor: true,
            mouse: false,
        }
    }

    /// Send 24-bit colors as they are (`true`), or as the nearest of the
    /// 256 colors. See `probe::truecolor`.
    #[must_use]
    pub fn with_truecolor(mut self, truecolor: bool) -> Self {
        self.truecolor = truecolor;
        self
    }

    /// Read the screen size from the terminal again, after `SIGWINCH`.
    pub fn refresh_size(&mut self) {
        self.size = sys::terminal_size();
    }

    /// Give back the writer. For tests.
    pub fn into_inner(self) -> W {
        self.out
    }
}

impl TerminalBackend<Vec<u8>> {
    /// All bytes written so far. For tests.
    pub fn output(&self) -> &[u8] {
        &self.out
    }
}

impl<W: Write> Backend for TerminalBackend<W> {
    fn size(&self) -> (u16, u16) {
        self.size
    }

    fn interactive(&self) -> bool {
        sys::is_tty(0) && sys::is_tty(1)
    }

    fn suspend(&mut self) -> io::Result<()> {
        super::raw::suspend()
    }

    fn stop_process(&mut self) -> io::Result<()> {
        sys::suspend_self()
    }

    fn resume(&mut self) -> io::Result<()> {
        super::raw::resume()?;
        if self.mouse {
            self.out.write_all(escape::ENABLE_MOUSE.as_bytes())?;
            self.out.flush()?;
        }
        Ok(())
    }

    fn refresh_size(&mut self) {
        TerminalBackend::refresh_size(self);
    }

    fn set_mouse(&mut self, on: bool) {
        if on != self.mouse {
            self.mouse = on;
            let seq = if on {
                escape::ENABLE_MOUSE
            } else {
                escape::DISABLE_MOUSE
            };
            let _ = self.out.write_all(seq.as_bytes());
            let _ = self.out.flush();
        }
    }

    fn request_background(&mut self) {
        if std::env::var_os("VIBI_BACKGROUND").is_none() {
            let _ = self
                .out
                .write_all(super::escape::QUERY_BACKGROUND.as_bytes());
            let _ = self.out.flush();
        }
    }

    fn draw(&mut self, frame: &Surface, prev: &Surface, cursor: CursorState) -> io::Result<()> {
        let bytes = frame_bytes(frame, prev, cursor, self.truecolor);
        self.out.write_all(bytes.as_bytes())?;
        self.out.flush()
    }
}

/// Build the bytes for one frame. See the module doc.
fn frame_bytes(frame: &Surface, prev: &Surface, cursor: CursorState, truecolor: bool) -> String {
    let mut out = String::with_capacity(4096);
    out.push_str(escape::SYNC_BEGIN);
    out.push_str(escape::HIDE_CURSOR);
    if frame.area != prev.area {
        out.push_str(escape::RESET_STYLE);
        out.push_str(escape::CLEAR_SCREEN);
    }
    push_cells(&mut out, frame, prev, truecolor);
    if let Some((x, y)) = cursor.pos {
        out.push_str(&escape::move_to(x, y));
        out.push_str(escape::cursor_shape(cursor.shape));
        out.push_str(escape::SHOW_CURSOR);
    }
    out.push_str(escape::SYNC_END);
    out
}

/// Write the changed cells. Skip a cursor move when the terminal cursor is
/// already there, and an SGR when the style is already active.
fn push_cells(out: &mut String, frame: &Surface, prev: &Surface, truecolor: bool) {
    let mut at: Option<(u16, u16)> = None;
    let mut style: Option<Style> = None;
    for (x, y, cell) in frame.diff(prev) {
        if at != Some((x, y)) {
            out.push_str(&escape::move_to(x, y));
        }
        if style != Some(cell.style) {
            out.push_str(&escape::sgr_for(&cell.style, truecolor));
            style = Some(cell.style);
        }
        out.push_str(&cell.symbol);
        at = Some((x + cell.width().max(1), y));
    }
    if style.is_some() {
        out.push_str(escape::RESET_STYLE);
    }
}

/// A backend that keeps the last frame in memory. For tests.
#[derive(Debug, Clone)]
pub struct TestBackend {
    /// The last frame.
    pub screen: Surface,
    /// The last cursor state.
    pub cursor: CursorState,
}

impl TestBackend {
    /// A blank screen of `w` × `h` cells.
    pub fn new(w: u16, h: u16) -> Self {
        Self {
            screen: Surface::new(Rect::new(0, 0, w, h)),
            cursor: CursorState::default(),
        }
    }

    /// Change the screen size, as a terminal resize does.
    pub fn resize(&mut self, w: u16, h: u16) {
        self.screen.resize(Rect::new(0, 0, w, h));
    }
}

impl Backend for TestBackend {
    fn size(&self) -> (u16, u16) {
        (self.screen.area.w, self.screen.area.h)
    }

    fn draw(&mut self, frame: &Surface, _prev: &Surface, cursor: CursorState) -> io::Result<()> {
        self.screen.clone_from(frame);
        self.cursor = cursor;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::rect::Rect;
    use crate::ui::cursor::CursorShape;
    use crate::ui::style::{Color, Style};

    #[test]
    fn terminal_backend_output_skips_redundant_sgr_and_moves() {
        let area = Rect::new(0, 0, 10, 2);
        let prev = Surface::new(area);
        let mut next = Surface::new(area);
        let red = Style::new().fg(Color::Indexed(1));
        next.set_str(2, 1, "ab", red, 10);
        let mut backend = TerminalBackend::new(Vec::new(), (10, 2));
        let cursor = CursorState {
            pos: Some((3, 1)),
            shape: CursorShape::Bar,
        };
        backend.draw(&next, &prev, cursor).expect("write to a Vec");
        let out = String::from_utf8(backend.into_inner()).expect("utf8");
        assert!(out.starts_with(escape::SYNC_BEGIN) && out.ends_with(escape::SYNC_END));
        assert_eq!(out.matches(&escape::sgr(&red)).count(), 1);
        assert!(out.contains(&format!("{}{}ab", escape::move_to(2, 1), escape::sgr(&red))));
        assert!(out.contains(&format!(
            "{}{}",
            escape::move_to(3, 1),
            escape::cursor_shape(CursorShape::Bar)
        )));
    }

    #[test]
    fn terminal_backend_clears_on_resize() {
        let mut backend = TerminalBackend::new(Vec::new(), (2, 1));
        let next = Surface::new(Rect::new(0, 0, 2, 1));
        let prev = Surface::new(Rect::new(0, 0, 1, 1));
        backend
            .draw(&next, &prev, CursorState::default())
            .expect("write");
        let out = String::from_utf8(backend.into_inner()).expect("utf8");
        assert!(out.contains(escape::CLEAR_SCREEN));
        assert!(
            !out.contains(escape::SHOW_CURSOR),
            "no cursor position: keep it hidden"
        );
    }

    #[test]
    fn test_backend_keeps_the_frame() {
        let mut backend = TestBackend::new(4, 1);
        let mut frame = Surface::new(Rect::new(0, 0, 4, 1));
        frame.set_str(0, 0, "ok", Style::new(), 4);
        let prev = backend.screen.clone();
        backend
            .draw(
                &frame,
                &prev,
                CursorState {
                    pos: Some((1, 0)),
                    shape: CursorShape::Block,
                },
            )
            .expect("ok");
        assert_eq!(backend.screen.to_text(), "ok");
        assert_eq!(backend.cursor.pos, Some((1, 0)));
    }
}

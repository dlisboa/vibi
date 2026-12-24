//! The background job of `:sh`: run a command with `$SHELL -c`, send its
//! output line by line, then send how it ended.

use std::path::Path;

use crate::commands::ex::shell::shell_command;
use crate::job::{self, Job, Waker};
use crate::ui::shell_output::{Chunk, MAX_LINES};

/// Start `command` in `cwd`. The job sends at most `MAX_LINES` lines and
/// then the `Chunk::Done`. A command that writes more lines is killed.
pub fn shell_job(command: &str, cwd: &Path, wake: Option<Waker>) -> Job<Chunk> {
    let mut cmd = shell_command(command);
    cmd.current_dir(cwd);
    // One extra item for `Done`.
    job::spawn(wake, MAX_LINES + 1, move |sink| {
        let mut lines = 0;
        let mut truncated = false;
        let result = sink.merged_lines(cmd, |line| {
            if lines == MAX_LINES {
                truncated = true;
                return false;
            }
            lines += 1;
            sink.add(Chunk::Line(line.to_string()))
        });
        let code = match result {
            Ok(status) => status.and_then(|s| s.code()),
            Err(e) => {
                sink.add(Chunk::Line(format!("E282: Cannot run the shell: {e}")));
                None
            }
        };
        if !sink.is_cancelled() {
            sink.add(Chunk::Done { code, truncated });
        }
    })
}

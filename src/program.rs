//! Find the programs that vibi starts: language servers and formatters.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

/// The full path of `program`: as given if it has a `/`, else the first
/// executable file of that name in a `PATH` directory.
pub fn find_program(program: &str) -> Option<PathBuf> {
    let is_exec = |p: &Path| {
        p.metadata()
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    };
    if program.contains('/') {
        return Some(Path::new(program).to_path_buf()).filter(|p| is_exec(p));
    }
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(program))
        .find(|p| is_exec(p))
}

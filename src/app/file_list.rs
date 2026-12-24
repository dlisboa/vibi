//! The file list of the file picker (`<Space>f`). It runs on a worker
//! thread (`job`), so a large tree does not stop the editor.
//!
//! The default lister tries, in this order:
//!
//! 1. `rg --files`, if `rg` is on `PATH`. It skips hidden files and the
//!    files that `.gitignore` names. It is not sorted: `--sort=path`
//!    makes `rg` print nothing until it has read a large tree.
//! 2. `git ls-files -co --exclude-standard`, if the root holds `.git`.
//! 3. A directory walk. It skips hidden directories.
//!
//! All three skip the directories in `HEAVY_DIRS`. The listing stops at
//! `MAX_FILES` files. A test replaces the lister with `App::file_lister`.

use std::borrow::Cow;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use super::pickers::{open_at, split_for};
use crate::editor::Editor;
use crate::job::{self, Job, Sink, Waker};
use crate::ui::picker::{Open, PickerItem, PreviewTarget};

/// The listing stops after this many files.
pub const MAX_FILES: usize = 100_000;

/// Directories that the listing never enters: they hold many generated
/// files.
const HEAVY_DIRS: [&str; 5] = ["node_modules", "target", "Library", ".Trash", ".cache"];

/// One file in the file picker.
#[derive(Debug, Clone)]
pub struct FileItem {
    /// The path from the root, as shown.
    label: String,
    /// The full path.
    path: PathBuf,
}

impl FileItem {
    /// The file `rel` under `root`.
    pub fn new(root: &Path, rel: &Path) -> Self {
        Self {
            label: rel.display().to_string(),
            path: root.join(rel),
        }
    }
}

impl PickerItem for FileItem {
    fn text(&self) -> Cow<'_, str> {
        Cow::Borrowed(&self.label)
    }

    fn preview(&self) -> Option<PreviewTarget> {
        Some(PreviewTarget::File {
            path: self.path.clone(),
            line: 0,
        })
    }

    fn on_accept(&self, ed: &mut Editor, how: Open) {
        split_for(ed, how);
        ed.with_jump(|ed| open_at(ed, &self.path, 0, 0));
    }
}

/// The work of a file listing: the root in, the files into the sink.
type ListFn = dyn Fn(&Path, &Sink<FileItem>) + Send + Sync;

/// A function that lists the files under a root. It stops when
/// `Sink::add` returns false.
#[derive(Clone)]
pub struct FileLister(Arc<ListFn>);

impl FileLister {
    /// A lister that runs `list`.
    pub fn new(list: impl Fn(&Path, &Sink<FileItem>) + Send + Sync + 'static) -> Self {
        Self(Arc::new(list))
    }
}

impl Default for FileLister {
    /// `rg`, then `git`, then the walk.
    fn default() -> Self {
        Self::new(|root, sink| {
            list_paths(root, sink, true, &mut |rel| {
                sink.add(FileItem::new(root, &rel))
            });
        })
    }
}

impl std::fmt::Debug for FileLister {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("FileLister")
    }
}

/// Start `lister` on a worker thread for `root`. It keeps at most
/// `MAX_FILES` files. `wake` runs when files arrive.
pub fn file_job(lister: &FileLister, root: &Path, wake: Option<Waker>) -> Job<FileItem> {
    let list = Arc::clone(&lister.0);
    let root = root.to_path_buf();
    job::spawn(wake, MAX_FILES, move |sink| list(&root, sink))
}

/// Give the path of each file under `root` (from the root) to `emit`,
/// until `emit` returns false. Use `rg` only if `use_rg`. A child process
/// is registered with `sink`, so a cancel kills it.
pub(super) fn list_paths<T>(
    root: &Path,
    sink: &Sink<T>,
    use_rg: bool,
    emit: &mut dyn FnMut(PathBuf) -> bool,
) {
    if use_rg {
        let mut rg = Command::new("rg");
        rg.arg("--files").current_dir(root);
        for dir in HEAVY_DIRS {
            rg.arg(format!("--glob=!{dir}/"));
        }
        if sink
            .lines(&mut rg, |line| emit(PathBuf::from(line)))
            .is_ok()
        {
            return;
        }
    }
    if root.join(".git").exists() {
        let mut any = false;
        let mut git = Command::new("git");
        git.args(["ls-files", "-co", "--exclude-standard"])
            .current_dir(root);
        let _ = sink.lines(&mut git, |line| {
            any = true;
            let rel = PathBuf::from(line);
            heavy(&rel) || emit(rel)
        });
        if any || sink.is_cancelled() {
            return;
        }
    }
    walk_paths(root, &mut |rel| !sink.is_cancelled() && emit(rel));
}

/// True if a component of `rel` is one of `HEAVY_DIRS`.
fn heavy(rel: &Path) -> bool {
    let mut dirs = rel.parent().into_iter().flat_map(Path::components);
    dirs.any(|c| HEAVY_DIRS.iter().any(|&h| c.as_os_str() == h))
}

/// Walk the tree under `root`, each directory in name order, and give
/// the path of each file (from the root) to `emit`, until `emit` returns
/// false. Skip hidden directories and `HEAVY_DIRS`. Return false if
/// `emit` stopped the walk.
pub fn walk_paths(root: &Path, emit: &mut dyn FnMut(PathBuf) -> bool) -> bool {
    walk_dir(root, root, emit)
}

fn walk_dir(root: &Path, dir: &Path, emit: &mut dyn FnMut(PathBuf) -> bool) -> bool {
    let Ok(entries) = fs::read_dir(dir) else {
        return true;
    };
    let mut entries: Vec<fs::DirEntry> = entries.flatten().collect();
    entries.sort_by_key(fs::DirEntry::file_name);
    for entry in entries {
        let path = entry.path();
        let is_dir = entry.file_type().is_ok_and(|t| t.is_dir());
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if is_dir {
            if name.starts_with('.') || HEAVY_DIRS.contains(&name.as_ref()) {
                continue;
            }
            if !walk_dir(root, &path, emit) {
                return false;
            }
        } else if let Ok(rel) = path.strip_prefix(root)
            && !emit(rel.to_path_buf())
        {
            return false;
        }
    }
    true
}

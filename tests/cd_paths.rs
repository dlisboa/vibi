//! A relative path keeps its file after `:cd`. This test changes the
//! working directory of the process, so it has a test binary of its own.

use std::fs;
use std::path::Path;

use vibi::testing::harness::Harness;

#[test]
fn after_cd_each_relative_path_names_the_same_file() {
    let before = std::env::current_dir().expect("a working directory");
    let base = fs::canonicalize(std::env::temp_dir()).expect("the temp directory");
    let dir = base.join(format!("vibi-cd-paths-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("sub")).expect("create dir");
    fs::write(dir.join("f.txt"), "orig\n").expect("write file");
    std::env::set_current_dir(&dir).expect("enter the directory");

    let mut h = Harness::new("");
    h.keys(":e f.txt<CR>");
    h.keys(":cd sub<CR>ix<Esc>:w<CR>");
    let wrote_copy = dir.join("sub/f.txt").exists();
    let saved = fs::read_to_string(dir.join("f.txt")).expect("read file");
    // The same file by another name is the same buffer, and `:w name`
    // of that file saves the buffer.
    let open = h.app.editor.docs.len();
    h.keys(":cd ..<CR>:e f.txt<CR>iy<Esc>:w f.txt<CR>");
    let buffers = h.app.editor.docs.len();
    let modified = h.app.editor.current().1.is_modified();
    let path = h.app.editor.current().1.path.clone();
    std::env::set_current_dir(&before).expect("restore the working directory");

    assert!(!wrote_copy, ":w wrote a new file in the new directory");
    assert_eq!(saved, "xorig\n");
    assert_eq!(buffers, open);
    assert!(!modified);
    assert_eq!(path.as_deref().map(Path::is_absolute), Some(true));
}

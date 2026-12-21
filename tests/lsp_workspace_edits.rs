//! LSP `WorkspaceEdit` resource operations (`create`, `rename`, `delete`)
//! and interleaved `documentChanges` against the fake language server.

use std::fs;
use std::path::{Path, PathBuf};

use vibi::lsp::json::Json;
use vibi::lsp::protocol::path_to_uri;
use vibi::obj;
use vibi::testing::fake_lsp::FakeLsp;
use vibi::testing::harness::Harness;

const MAIN: &str = "fn main() {\n    let x = 1;\n}\n";
const LIB: &str = "pub fn x() {}\n";

/// A Cargo project with `.git`, `src/main.rs` and `src/lib.rs` under the
/// temp directory.
fn project(name: &str) -> PathBuf {
    let base = fs::canonicalize(std::env::temp_dir()).expect("the temp directory");
    let dir = base.join(format!("vibi-lsp-ws-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("src")).expect("create project");
    fs::create_dir_all(dir.join(".git")).expect("create .git");
    fs::write(dir.join("Cargo.toml"), "[package]\n").expect("write Cargo.toml");
    fs::write(dir.join("src/main.rs"), MAIN).expect("write main.rs");
    fs::write(dir.join("src/lib.rs"), LIB).expect("write lib.rs");
    dir
}

/// Start a harness with `src/main.rs` open and the fake server initialized.
fn start(name: &str, fake: &FakeLsp) -> (Harness, PathBuf) {
    let dir = project(name);
    let mut h = Harness::with_lsp(fake.spawner());
    h.keys(&format!(":e {}<CR>", dir.join("src/main.rs").display()));
    h.wait_until(|_| fake.count("textDocument/didOpen") == 1);
    (h, dir)
}

fn uri(path: &Path) -> String {
    path_to_uri(path)
}

fn edit(l1: i64, c1: i64, l2: i64, c2: i64, text: &str) -> Json {
    obj! {
        "range" => obj! {
            "start" => obj! { "line" => l1, "character" => c1 },
            "end" => obj! { "line" => l2, "character" => c2 },
        },
        "newText" => text,
    }
}

fn doc_edit(path: &Path, edits: Vec<Json>) -> Json {
    obj! {
        "textDocument" => obj! { "uri" => uri(path), "version" => Option::<i64>::None },
        "edits" => edits,
    }
}

/// Trigger `textDocument/rename` returning `workspace_edit` and wait until
/// the editor shows a message.
fn run_edit(h: &mut Harness, fake: &FakeLsp, workspace_edit: Json) {
    fake.on("textDocument/rename", move |_| workspace_edit.clone());
    h.app.editor.message = None;
    h.keys("<Space>r<CR>");
    h.wait_until(|h| h.message().is_some());
}

#[test]
fn initialize_advertises_resource_operations() {
    let fake = FakeLsp::new();
    let (_h, _dir) = start("caps", &fake);
    let init = &fake.messages("initialize")[0];
    let ws = init
        .path(&["params", "capabilities", "workspace", "workspaceEdit"])
        .expect("workspaceEdit capability");
    assert_eq!(
        ws.get("documentChanges").and_then(Json::as_bool),
        Some(true)
    );
    assert_eq!(
        ws.get("resourceOperations").map(Json::to_string).as_deref(),
        Some(r#"["create","rename","delete"]"#)
    );
    assert_eq!(
        ws.get("failureHandling").and_then(Json::as_str),
        Some("abort")
    );
}

#[test]
fn create_new_file_and_nested_dirs() {
    let fake = FakeLsp::new();
    let (mut h, dir) = start("create_nested", &fake);
    let created = dir.join("src/nested/deep/new_mod.rs");
    let ws_edit = obj! {
        "documentChanges" => vec![obj! { "kind" => "create", "uri" => uri(&created) }],
    };
    run_edit(&mut h, &fake, ws_edit);
    assert!(created.is_file(), "created on disk");
    assert_eq!(fs::read_to_string(&created).expect("read"), "");
    assert!(
        h.app
            .editor
            .docs
            .values()
            .any(|d| d.path.as_deref() == Some(created.as_path())),
        "loaded in editor"
    );
    assert!(
        h.message().is_some_and(|m| m.contains("Changed 1")),
        "{:?}",
        h.message()
    );
}

#[test]
fn create_options_existing_overwrite_and_ignore() {
    let fake = FakeLsp::new();
    let (mut h, dir) = start("create_opts", &fake);
    let lib = dir.join("src/lib.rs");

    // Without options: error, content untouched.
    let fail = obj! {
        "documentChanges" => vec![obj! { "kind" => "create", "uri" => uri(&lib) }],
    };
    run_edit(&mut h, &fake, fail);
    assert!(
        h.message().is_some_and(|m| m.contains("exists")),
        "{:?}",
        h.message()
    );
    assert_eq!(fs::read_to_string(&lib).expect("read"), LIB);

    // ignoreIfExists: no-op, content untouched.
    let ignore = obj! {
        "documentChanges" => vec![obj! {
            "kind" => "create",
            "uri" => uri(&lib),
            "options" => obj! { "ignoreIfExists" => true },
        }],
    };
    run_edit(&mut h, &fake, ignore);
    assert_eq!(h.message().as_deref(), Some("Nothing to change"));
    assert_eq!(fs::read_to_string(&lib).expect("read"), LIB);

    // Open lib.rs, then overwrite with both overwrite and ignoreIfExists
    // true: overwrite wins and updates the open buffer.
    h.keys(&format!(":e {}<CR>", lib.display()));
    let overwrite = obj! {
        "documentChanges" => vec![obj! {
            "kind" => "create",
            "uri" => uri(&lib),
            "options" => obj! { "overwrite" => true, "ignoreIfExists" => true },
        }],
    };
    run_edit(&mut h, &fake, overwrite);
    assert_eq!(fs::read_to_string(&lib).expect("read"), "");
    assert_eq!(h.text(), "");

    // Overwriting an existing directory fails cleanly.
    let src_dir = dir.join("src");
    let over_dir = obj! {
        "documentChanges" => vec![obj! {
            "kind" => "create",
            "uri" => uri(&src_dir),
            "options" => obj! { "overwrite" => true },
        }],
    };
    run_edit(&mut h, &fake, over_dir);
    assert!(
        h.message().is_some_and(|m| m.contains("directory")),
        "{:?}",
        h.message()
    );
    assert!(src_dir.is_dir());
}

#[test]
fn rename_open_buffer_keeps_doc_id_views_marks_and_notifies_lsp() {
    let fake = FakeLsp::new();
    let (mut h, dir) = start("rename_open", &fake);
    let old = dir.join("src/main.rs");
    let new = dir.join("src/renamed/app.rs");

    // Set a mark, move cursor, and create a split view on the same doc.
    h.keys("jma<C-w>v");
    let doc_id = h.app.editor.current().1.id;
    let mark_before = h.app.editor.current().1.marks.get(&'a').copied();
    let cursor_before = h.app.editor.current().0.cursors.primary().pos;
    assert_eq!(h.app.editor.views.len(), 2);

    let ws_edit = obj! {
        "documentChanges" => vec![obj! {
            "kind" => "rename",
            "oldUri" => uri(&old),
            "newUri" => uri(&new),
        }],
    };
    run_edit(&mut h, &fake, ws_edit);
    h.wait_until(|_| {
        fake.count("textDocument/didClose") == 1 && fake.count("textDocument/didOpen") == 2
    });

    assert!(!old.exists(), "old file moved");
    assert!(new.is_file(), "new file exists");
    assert_eq!(h.app.editor.current().1.id, doc_id, "same DocId");
    assert_eq!(
        h.app.editor.current().1.path.as_deref(),
        Some(new.as_path())
    );
    assert_eq!(
        h.app.editor.current().1.marks.get(&'a').copied(),
        mark_before
    );
    assert_eq!(
        h.app.editor.current().0.cursors.primary().pos,
        cursor_before
    );
    assert!(
        h.app.editor.views.values().all(|v| v.doc == doc_id),
        "all split views keep pointing to the same DocId"
    );

    let closed = &fake.messages("textDocument/didClose")[0];
    assert_eq!(
        closed
            .path(&["params", "textDocument", "uri"])
            .and_then(Json::as_str),
        Some(uri(&old).as_str())
    );
    let opened = &fake.messages("textDocument/didOpen")[1];
    assert_eq!(
        opened
            .path(&["params", "textDocument", "uri"])
            .and_then(Json::as_str),
        Some(uri(&new).as_str())
    );
}

#[test]
fn rename_updates_language_and_syntax_on_extension_change() {
    let fake = FakeLsp::new();
    let (mut h, dir) = start("rename_lang", &fake);
    let old = dir.join("src/main.rs");
    let py = dir.join("src/main.py");
    let txt = dir.join("src/main.txt");

    assert!(h.app.editor.current().1.syntax.is_some());
    let to_py = obj! {
        "documentChanges" => vec![obj! {
            "kind" => "rename",
            "oldUri" => uri(&old),
            "newUri" => uri(&py),
        }],
    };
    run_edit(&mut h, &fake, to_py);
    let syntax = h
        .app
        .editor
        .current()
        .1
        .syntax
        .as_ref()
        .expect("python syntax");
    assert!(
        format!("{syntax:?}").contains("python"),
        "syntax updated to python: {syntax:?}"
    );

    // Rename from .py to .txt drops syntax tree.
    let to_txt = obj! {
        "documentChanges" => vec![obj! {
            "kind" => "rename",
            "oldUri" => uri(&py),
            "newUri" => uri(&txt),
        }],
    };
    // Trigger rename directly through a fresh request on lib.rs so we have a server.
    h.keys(&format!(":e {}<CR>", dir.join("src/lib.rs").display()));
    h.wait_until(|_| fake.count("textDocument/didOpen") >= 2);
    run_edit(&mut h, &fake, to_txt);
    let txt_doc = h
        .app
        .editor
        .docs
        .values()
        .find(|d| d.path.as_deref() == Some(txt.as_path()))
        .expect("renamed doc");
    assert!(txt_doc.syntax.is_none(), "plain text has no syntax tree");
    // Rename from .txt back to .rs re-attaches syntax and LSP.
    let back_to_rs = dir.join("src/restored.rs");
    let to_rs = obj! {
        "documentChanges" => vec![obj! {
            "kind" => "rename",
            "oldUri" => uri(&txt),
            "newUri" => uri(&back_to_rs),
        }],
    };
    run_edit(&mut h, &fake, to_rs);
    h.wait_until(|_| {
        fake.messages("textDocument/didOpen").iter().any(|m| {
            m.path(&["params", "textDocument", "uri"])
                .and_then(Json::as_str)
                == Some(uri(&back_to_rs).as_str())
        })
    });
    let rs_doc = h
        .app
        .editor
        .docs
        .values()
        .find(|d| d.path.as_deref() == Some(back_to_rs.as_path()))
        .expect("restored rust doc");
    assert!(
        format!("{:?}", rs_doc.syntax).contains("rust"),
        "syntax updated back to rust: {:?}",
        rs_doc.syntax
    );
}

#[test]
fn rename_overwrite_open_target_buffer_and_closed_source() {
    let fake = FakeLsp::new();
    let (mut h, dir) = start("rename_overwrite_open", &fake);
    let main = dir.join("src/main.rs");
    let lib = dir.join("src/lib.rs");
    let extra = dir.join("src/extra.rs");
    fs::write(&extra, "pub fn extra() {}\n").expect("write extra");

    // Open lib.rs in a second split view, then rename main.rs over lib.rs.
    let main_id = h.app.editor.current().1.id;
    h.keys(&format!("<C-w>v:e {}<CR>", lib.display()));
    h.wait_until(|_| fake.count("textDocument/didOpen") >= 2);
    let lib_id = h.app.editor.current().1.id;
    assert_ne!(main_id, lib_id);

    let overwrite_open = obj! {
        "documentChanges" => vec![obj! {
            "kind" => "rename",
            "oldUri" => uri(&main),
            "newUri" => uri(&lib),
            "options" => obj! { "overwrite" => true },
        }],
    };
    run_edit(&mut h, &fake, overwrite_open);
    assert!(!main.exists());
    assert!(!h.app.editor.docs.contains_key(&lib_id));
    assert!(h.app.editor.views.values().all(|v| v.doc == main_id));
    assert_eq!(h.text(), MAIN);

    // Closed source (extra.rs) overwrites open target (lib.rs) -> reloads buffer.
    let overwrite_from_closed = obj! {
        "documentChanges" => vec![obj! {
            "kind" => "rename",
            "oldUri" => uri(&extra),
            "newUri" => uri(&lib),
            "options" => obj! { "overwrite" => true },
        }],
    };
    run_edit(&mut h, &fake, overwrite_from_closed);
    assert!(!extra.exists());
    assert_eq!(h.text(), "pub fn extra() {}\n");
}

#[test]
fn rename_directory_updates_open_buffer_inside() {
    let fake = FakeLsp::new();
    let (mut h, dir) = start("rename_dir", &fake);
    let old_dir = dir.join("src/old_mod");
    let new_dir = dir.join("src/new_mod");
    fs::create_dir_all(&old_dir).expect("create old_mod");
    let old_file = old_dir.join("item.rs");
    let new_file = new_dir.join("item.rs");
    fs::write(&old_file, "pub fn item() {}\n").expect("write item.rs");

    h.keys(&format!(":e {}<CR>", old_file.display()));
    h.wait_until(|_| fake.count("textDocument/didOpen") >= 2);
    let item_id = h.app.editor.current().1.id;

    let rename_dir = obj! {
        "documentChanges" => vec![obj! {
            "kind" => "rename",
            "oldUri" => uri(&old_dir),
            "newUri" => uri(&new_dir),
        }],
    };
    run_edit(&mut h, &fake, rename_dir);
    h.wait_until(|_| {
        fake.messages("textDocument/didOpen").iter().any(|m| {
            m.path(&["params", "textDocument", "uri"])
                .and_then(Json::as_str)
                == Some(uri(&new_file).as_str())
        })
    });
    assert!(!old_dir.exists());
    assert!(new_file.is_file());
    assert_eq!(h.app.editor.current().1.id, item_id);
    assert_eq!(
        h.app.editor.current().1.path.as_deref(),
        Some(new_file.as_path())
    );
}

#[test]
fn delete_then_create_then_edit_and_code_action_resource_op() {
    let fake = FakeLsp::new();
    let (mut h, dir) = start("delete_recreate_action", &fake);
    let lib = dir.join("src/lib.rs");
    let created = dir.join("src/generated.rs");

    // Delete lib.rs, recreate it, and write new content in one WorkspaceEdit.
    let recreate = obj! {
        "documentChanges" => vec![
            obj! { "kind" => "delete", "uri" => uri(&lib) },
            obj! { "kind" => "create", "uri" => uri(&lib) },
            doc_edit(&lib, vec![edit(0, 0, 0, 0, "pub fn fresh() {}\n")]),
        ],
    };
    run_edit(&mut h, &fake, recreate);
    let lib_doc = h
        .app
        .editor
        .docs
        .values()
        .find(|d| d.path.as_deref() == Some(lib.as_path()))
        .expect("recreated lib doc");
    assert_eq!(lib_doc.text.to_string(), "pub fn fresh() {}\n");

    // Code action (`<Space>a`) returning a WorkspaceEdit with create + edit.
    let created_uri = uri(&created);
    let created_clone = created.clone();
    fake.on("textDocument/codeAction", move |_| {
        Json::Arr(vec![obj! {
            "title" => "Extract module",
            "edit" => obj! {
                "documentChanges" => vec![
                    obj! { "kind" => "create", "uri" => created_uri.as_str() },
                    doc_edit(&created_clone, vec![edit(0, 0, 0, 0, "pub fn extracted() {}\n")]),
                ],
            },
        }])
    });
    h.keys("<Space>a");
    h.wait_until(|h| h.app.layers.has("menu"));
    h.keys("1");
    assert!(created.is_file());
    let gen_doc = h
        .app
        .editor
        .docs
        .values()
        .find(|d| d.path.as_deref() == Some(created.as_path()))
        .expect("extracted module doc");
    assert_eq!(gen_doc.text.to_string(), "pub fn extracted() {}\n");
}

#[test]
fn document_changes_takes_precedence_over_changes() {
    let fake = FakeLsp::new();
    let (mut h, dir) = start("precedence", &fake);
    let main = dir.join("src/main.rs");
    let mut legacy = obj! {};
    legacy.set(&uri(&main), vec![edit(1, 8, 1, 9, "legacy")]);
    let ws_edit = obj! {
        "changes" => legacy,
        "documentChanges" => vec![doc_edit(&main, vec![edit(1, 8, 1, 9, "modern")])],
    };
    run_edit(&mut h, &fake, ws_edit);
    assert_eq!(h.text(), "fn main() {\n    let modern = 1;\n}\n");
}

#[test]
fn rename_closed_file_and_options() {
    let fake = FakeLsp::new();
    let (mut h, dir) = start("rename_closed", &fake);
    let lib = dir.join("src/lib.rs");
    let other = dir.join("src/other.rs");
    fs::write(&other, "pub fn other() {}\n").expect("write other");

    // Target exists without options -> error.
    let conflict = obj! {
        "documentChanges" => vec![obj! {
            "kind" => "rename",
            "oldUri" => uri(&lib),
            "newUri" => uri(&other),
        }],
    };
    run_edit(&mut h, &fake, conflict);
    assert!(
        h.message().is_some_and(|m| m.contains("exists")),
        "{:?}",
        h.message()
    );
    assert!(lib.is_file());
    assert_eq!(
        fs::read_to_string(&other).expect("read"),
        "pub fn other() {}\n"
    );

    // ignoreIfExists -> no-op.
    let ignore = obj! {
        "documentChanges" => vec![obj! {
            "kind" => "rename",
            "oldUri" => uri(&lib),
            "newUri" => uri(&other),
            "options" => obj! { "ignoreIfExists" => true },
        }],
    };
    run_edit(&mut h, &fake, ignore);
    assert_eq!(h.message().as_deref(), Some("Nothing to change"));
    assert!(lib.is_file());

    // overwrite -> replaces target cleanly.
    let overwrite = obj! {
        "documentChanges" => vec![obj! {
            "kind" => "rename",
            "oldUri" => uri(&lib),
            "newUri" => uri(&other),
            "options" => obj! { "overwrite" => true, "ignoreIfExists" => true },
        }],
    };
    run_edit(&mut h, &fake, overwrite);
    assert!(!lib.exists());
    assert_eq!(fs::read_to_string(&other).expect("read"), LIB);
}

#[test]
fn delete_open_buffer_closes_cleanly_without_crashing_views() {
    let fake = FakeLsp::new();
    let (mut h, dir) = start("delete_open", &fake);
    let main = dir.join("src/main.rs");
    // Two views showing the same file.
    h.keys("<C-w>v");
    let old_id = h.app.editor.current().1.id;

    let ws_edit = obj! {
        "documentChanges" => vec![obj! { "kind" => "delete", "uri" => uri(&main) }],
    };
    run_edit(&mut h, &fake, ws_edit);
    h.wait_until(|_| fake.count("textDocument/didClose") == 1);

    assert!(!main.exists(), "deleted from disk");
    assert!(!h.app.editor.docs.contains_key(&old_id), "doc removed");
    // Views still render and point to valid documents.
    for view in h.app.editor.views.values() {
        assert!(h.app.editor.docs.contains_key(&view.doc));
    }
    h.app.render().expect("render after delete");
}

#[test]
fn delete_closed_file_missing_and_recursive_dir() {
    let fake = FakeLsp::new();
    let (mut h, dir) = start("delete_opts", &fake);
    let lib = dir.join("src/lib.rs");
    let missing = dir.join("src/nope.rs");
    let sub = dir.join("src/sub");
    fs::create_dir_all(&sub).expect("create sub");
    let inside = sub.join("a.rs");
    fs::write(&inside, "fn a() {}\n").expect("write a.rs");

    // Closed file delete.
    let del_lib = obj! {
        "documentChanges" => vec![obj! { "kind" => "delete", "uri" => uri(&lib) }],
    };
    run_edit(&mut h, &fake, del_lib);
    assert!(!lib.exists());

    // Missing without ignoreIfNotExists -> error.
    let del_missing = obj! {
        "documentChanges" => vec![obj! { "kind" => "delete", "uri" => uri(&missing) }],
    };
    run_edit(&mut h, &fake, del_missing);
    assert!(
        h.message().is_some_and(|m| m.contains("not exist")),
        "{:?}",
        h.message()
    );

    // Missing with ignoreIfNotExists -> no-op.
    let del_ignore = obj! {
        "documentChanges" => vec![obj! {
            "kind" => "delete",
            "uri" => uri(&missing),
            "options" => obj! { "ignoreIfNotExists" => true },
        }],
    };
    run_edit(&mut h, &fake, del_ignore);
    assert_eq!(h.message().as_deref(), Some("Nothing to change"));

    // Non-empty dir with recursive: false -> error, dir preserved.
    let del_nonrec = obj! {
        "documentChanges" => vec![obj! {
            "kind" => "delete",
            "uri" => uri(&sub),
            "options" => obj! { "recursive" => false },
        }],
    };
    run_edit(&mut h, &fake, del_nonrec);
    assert!(sub.is_dir() && inside.is_file(), "dir preserved");

    // Non-empty dir with recursive: true -> deleted, open doc inside removed.
    h.keys(&format!(":e {}<CR>", inside.display()));
    h.keys(&format!(":e {}<CR>", dir.join("src/main.rs").display()));
    let del_rec = obj! {
        "documentChanges" => vec![obj! {
            "kind" => "delete",
            "uri" => uri(&sub),
            "options" => obj! { "recursive" => true },
        }],
    };
    run_edit(&mut h, &fake, del_rec);
    assert!(!sub.exists(), "dir removed recursively");
    assert!(
        !h.app
            .editor
            .docs
            .values()
            .any(|d| d.path.as_deref() == Some(inside.as_path())),
        "open buffer inside deleted dir was closed"
    );
}

#[test]
fn interleaved_create_then_edit() {
    let fake = FakeLsp::new();
    let (mut h, dir) = start("interleaved_create_edit", &fake);
    let helper = dir.join("src/helper.rs");
    let ws_edit = obj! {
        "documentChanges" => vec![
            obj! { "kind" => "create", "uri" => uri(&helper) },
            doc_edit(&helper, vec![edit(0, 0, 0, 0, "pub fn help() {}\n")]),
        ],
    };
    run_edit(&mut h, &fake, ws_edit);
    let doc = h
        .app
        .editor
        .docs
        .values()
        .find(|d| d.path.as_deref() == Some(helper.as_path()))
        .expect("helper doc loaded");
    assert_eq!(doc.text.to_string(), "pub fn help() {}\n");
    assert!(doc.is_modified());
    h.keys(":wa<CR>");
    assert_eq!(
        fs::read_to_string(&helper).expect("read"),
        "pub fn help() {}\n"
    );
}

#[test]
fn interleaved_edit_then_rename_then_edit() {
    let fake = FakeLsp::new();
    let (mut h, dir) = start("interleaved_edit_rename", &fake);
    let old = dir.join("src/main.rs");
    let new = dir.join("src/app.rs");
    let doc_id = h.app.editor.current().1.id;

    let ws_edit = obj! {
        "documentChanges" => vec![
            doc_edit(&old, vec![edit(1, 8, 1, 9, "count")]),
            obj! { "kind" => "rename", "oldUri" => uri(&old), "newUri" => uri(&new) },
            doc_edit(&new, vec![edit(0, 3, 0, 7, "start")]),
        ],
    };
    run_edit(&mut h, &fake, ws_edit);
    h.wait_until(|_| {
        fake.count("textDocument/didClose") == 1 && fake.count("textDocument/didOpen") == 2
    });

    assert!(!old.exists());
    assert!(new.is_file());
    assert_eq!(h.app.editor.current().1.id, doc_id);
    assert_eq!(
        h.app.editor.current().1.path.as_deref(),
        Some(new.as_path())
    );
    assert_eq!(h.text(), "fn start() {\n    let count = 1;\n}\n");

    // The `didOpen` for the new URI carries the updated text.
    let opened = &fake.messages("textDocument/didOpen")[1];
    assert_eq!(
        opened
            .path(&["params", "textDocument", "text"])
            .and_then(Json::as_str),
        Some("fn start() {\n    let count = 1;\n}\n")
    );

    // Writing saves the edited text to the new path without mtime warnings.
    h.keys(":w<CR>");
    assert_eq!(
        fs::read_to_string(&new).expect("read"),
        "fn start() {\n    let count = 1;\n}\n"
    );
}

#[test]
fn percent_encoded_paths_roundtrip_in_workspace_edit() {
    let fake = FakeLsp::new();
    let (mut h, dir) = start("percent_encoded", &fake);
    let spaced = dir.join("src/my dir/café #1.rs");
    let renamed = dir.join("src/my dir/100% done.rs");
    let ws_edit = obj! {
        "documentChanges" => vec![
            obj! { "kind" => "create", "uri" => uri(&spaced) },
            doc_edit(&spaced, vec![edit(0, 0, 0, 0, "fn ok() {}\n")]),
            obj! { "kind" => "rename", "oldUri" => uri(&spaced), "newUri" => uri(&renamed) },
        ],
    };
    run_edit(&mut h, &fake, ws_edit);
    assert!(!spaced.exists());
    assert!(renamed.is_file());
    let doc = h
        .app
        .editor
        .docs
        .values()
        .find(|d| d.path.as_deref() == Some(renamed.as_path()))
        .expect("renamed percent-encoded doc");
    assert_eq!(doc.text.to_string(), "fn ok() {}\n");
}

#[test]
fn rejects_unsafe_and_invalid_uris_without_mutating_state() {
    let fake = FakeLsp::new();
    let (mut h, dir) = start("invalid_uris", &fake);
    let good = dir.join("src/should_not_exist.rs");

    let cases = [
        // Non-file scheme after a valid create: pre-validation aborts everything.
        obj! {
            "documentChanges" => vec![
                obj! { "kind" => "create", "uri" => uri(&good) },
                obj! { "kind" => "create", "uri" => "untitled:Untitled-1" },
            ],
        },
        // Remote host authority.
        obj! {
            "documentChanges" => vec![
                obj! { "kind" => "create", "uri" => "file://evil.example/tmp/x.rs" },
            ],
        },
        // Path traversal `..`.
        obj! {
            "documentChanges" => vec![
                obj! { "kind" => "delete", "uri" => format!("file://{}/../escape.rs", dir.display()) },
            ],
        },
        // Deleting filesystem root.
        obj! {
            "documentChanges" => vec![
                obj! { "kind" => "delete", "uri" => "file:///" },
            ],
        },
        // Unknown resource op kind.
        obj! {
            "documentChanges" => vec![
                obj! { "kind" => "create", "uri" => uri(&good) },
                obj! { "kind" => "copy", "uri" => uri(&good) },
            ],
        },
    ];

    for bad in cases {
        run_edit(&mut h, &fake, bad);
        let msg = h.app.editor.message.as_ref().expect("error message");
        assert_eq!(
            msg.level,
            vibi::editor::message::Level::Error,
            "expected error, got {msg:?}"
        );
        assert!(
            !msg.text.contains("cannot create, rename or delete"),
            "unexpected legacy error: {}",
            msg.text
        );
        assert!(!good.exists(), "invalid edit must not mutate disk");
        assert_eq!(h.text(), MAIN, "editor state stays consistent");
    }
}

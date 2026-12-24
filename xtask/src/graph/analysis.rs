//! Join the LSIF references to the parsed items.
//!
//! The result is a [`Project`]: the files of the workspace, and for each
//! identifier in them, the file and byte of its definition.

use std::collections::HashMap;
use std::fs;
use std::path::Path;

use super::lsif::Index;
use super::source::{Item, Source};

/// One source file of the workspace.
#[derive(Debug)]
pub struct File {
    /// The path from the workspace root, such as `src/core/rope.rs`.
    pub path: String,
    /// The module path, such as `core::rope`.
    pub module: String,
    /// The first part of the module path. It names the group of the file.
    pub top: String,
    /// The parse of the file.
    pub source: Source,
    names: HashMap<usize, usize>,
}

/// Where a name is defined.
#[derive(Clone, Copy, Debug)]
pub struct Def {
    /// Index into [`Project::files`].
    pub file: usize,
    /// The first byte of the name at the definition.
    pub offset: usize,
    /// True if the definition is a whole file, which is a `mod` declaration.
    pub module: bool,
}

/// One identifier in a file.
#[derive(Clone, Copy, Debug)]
pub struct Ref {
    /// Index into [`Project::files`].
    pub file: usize,
    /// The first byte of the identifier.
    pub start: usize,
    /// The definition, if the workspace has one.
    pub def: Option<Def>,
    /// True if this identifier is the definition itself.
    pub is_def: bool,
}

/// A function or type in a file: `(file index, item index)`.
pub type ItemId = (usize, usize);

/// The workspace files and all resolved identifiers.
#[derive(Debug, Default)]
pub struct Project {
    /// The source files.
    pub files: Vec<File>,
    /// All identifiers of the files.
    pub refs: Vec<Ref>,
    /// The first parts of all module paths, sorted. The position is the color.
    pub tops: Vec<String>,
    by_start: HashMap<(usize, usize), usize>,
}

impl Project {
    /// Read the files that `index` names under `root`. Files in `tests/` are
    /// left out unless `include_tests` is true.
    pub fn load(root: &Path, index: &Index, include_tests: bool) -> Result<Project, String> {
        let mut files: Vec<(String, String)> = Vec::new();
        let mut file_of_doc = vec![None; index.docs.len()];
        let mut seen: HashMap<String, usize> = HashMap::new();
        for (doc, path) in index.docs.iter().enumerate() {
            let Ok(rel) = Path::new(path).strip_prefix(root) else {
                continue;
            };
            let rel = rel.to_string_lossy().into_owned();
            let in_tests = rel.starts_with("tests/") || rel.contains("/tests/");
            if !rel.ends_with(".rs") || (in_tests && !include_tests) {
                continue;
            }
            if let Some(first) = seen.get(&rel) {
                file_of_doc[doc] = Some(*first);
                continue;
            }
            let text = fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
            seen.insert(rel.clone(), files.len());
            file_of_doc[doc] = Some(files.len());
            files.push((rel, text));
        }
        Project::assemble(files, &file_of_doc, index)
    }

    /// Build a project from file texts and a resolved index.
    /// `file_of_doc[d]` is the file of the document `d`, if it is kept.
    pub fn assemble(
        files: Vec<(String, String)>,
        file_of_doc: &[Option<usize>],
        index: &Index,
    ) -> Result<Project, String> {
        let mut project = Project::default();
        for (path, text) in files {
            let (module, top) = module_of(&path);
            let source = Source::parse(text)?;
            let names = source
                .items
                .iter()
                .enumerate()
                .map(|(i, item)| (item.name_span.start, i))
                .collect();
            project.files.push(File {
                path,
                module,
                top,
                source,
                names,
            });
        }
        let mut tops: Vec<String> = project.files.iter().map(|f| f.top.clone()).collect();
        tops.sort();
        tops.dedup();
        project.tops = tops;
        project.add_refs(file_of_doc, index);
        Ok(project)
    }

    fn add_refs(&mut self, file_of_doc: &[Option<usize>], index: &Index) {
        let at = |project: &Project, i: usize| {
            let range = &index.ranges[i];
            let file = file_of_doc[range.doc]?;
            Some((file, project.files[file].source.offset(range.start)))
        };
        for (i, range) in index.ranges.iter().enumerate() {
            let Some((file, start)) = at(self, i) else {
                continue;
            };
            let def = range.def.and_then(|d| {
                let (def_file, offset) = at(self, d)?;
                let module = index.ranges[d].start.line == 0 && index.ranges[d].start.col == 0;
                Some(Def {
                    file: def_file,
                    offset,
                    module,
                })
            });
            let is_def = range.def == Some(i);
            self.by_start.insert((file, start), self.refs.len());
            self.refs.push(Ref {
                file,
                start,
                def,
                is_def,
            });
        }
    }

    /// The item of an id.
    pub fn item(&self, id: ItemId) -> &Item {
        &self.files[id.0].source.items[id.1]
    }

    /// The function or type that a definition names.
    pub fn target_item(&self, def: Def) -> Option<ItemId> {
        let item = self.files[def.file].names.get(&def.offset)?;
        Some((def.file, *item))
    }

    /// The identifiers that use a function or a type, each with the item that
    /// it names. The name at the definition itself is not a use.
    pub fn item_uses(&self) -> impl Iterator<Item = (&Ref, ItemId)> {
        self.refs
            .iter()
            .filter(|r| !r.is_def)
            .filter_map(|r| Some((r, self.target_item(r.def?)?)))
    }

    /// The identifier that starts at a byte of a file.
    pub fn ref_at(&self, file: usize, start: usize) -> Option<&Ref> {
        self.by_start.get(&(file, start)).map(|i| &self.refs[*i])
    }

    /// The function or type that the identifier at a byte names.
    pub fn item_named_by(&self, file: usize, start: usize) -> Option<ItemId> {
        self.ref_at(file, start)?
            .def
            .and_then(|d| self.target_item(d))
    }

    /// True if the byte of a file is inside test code.
    pub fn in_test(&self, file: usize, at: usize) -> bool {
        self.files[file].source.in_test(at)
    }

    /// The color index of a top-level module.
    pub fn color(&self, top: &str) -> usize {
        self.tops.iter().position(|t| t == top).unwrap_or(0)
    }
}

/// The module path of a file and its first part.
///
/// `src/core/rope.rs` is `core::rope`. `src/editor/mod.rs` is `editor`.
/// `xtask/src/graph/json.rs` is `xtask::graph::json`. `src/lib.rs` is `crate`.
pub fn module_of(path: &str) -> (String, String) {
    let stem = path.strip_suffix(".rs").unwrap_or(path);
    let mut parts: Vec<&str> = stem.split('/').collect();
    let mut prefix = None;
    if parts.first() == Some(&"src") {
        parts.remove(0);
    } else if parts.get(1) == Some(&"src") {
        prefix = Some(parts.remove(0));
        parts.remove(0);
    }
    if parts.last() == Some(&"mod") {
        parts.pop();
    }
    if parts == ["lib"] || (parts == ["main"] && prefix.is_some()) {
        parts.clear();
    }
    let mut full: Vec<&str> = prefix.into_iter().collect();
    full.extend(parts);
    let module = if full.is_empty() {
        "crate".to_string()
    } else {
        full.join("::")
    };
    let top = full.first().map_or("crate", |t| *t).to_string();
    (module, top)
}

#[cfg(test)]
pub mod testing {
    //! A fake LSIF index for small fixtures.

    use super::*;
    use crate::graph::lsif::{Pos, RangeRef};

    /// Build a project from `(path, text)` pairs. Each identifier that has the
    /// name of an item refers to the first item of that name, and the name of
    /// an item is its own definition. This stands in for `rust-analyzer` in
    /// tests. Names that no item has get no definition.
    pub fn project(files: &[(&str, &str)]) -> Project {
        let parsed: Vec<Source> = files
            .iter()
            .map(|(_, text)| Source::parse((*text).to_string()).expect("parser starts"))
            .collect();
        let mut index = Index {
            docs: files.iter().map(|(path, _)| (*path).to_string()).collect(),
            ranges: Vec::new(),
        };
        let mut tokens: Vec<(usize, usize, usize, String)> = Vec::new();
        for (doc, (_, text)) in files.iter().enumerate() {
            for (start, end) in identifiers(text) {
                tokens.push((doc, start, end, text[start..end].to_string()));
            }
        }
        let mut first_def: HashMap<String, usize> = HashMap::new();
        let is_item = |doc: usize, start: usize| {
            parsed[doc]
                .items
                .iter()
                .any(|it| it.name_span.start == start)
        };
        for (i, (doc, start, _, name)) in tokens.iter().enumerate() {
            if is_item(*doc, *start) {
                first_def.entry(name.clone()).or_insert(i);
            }
        }
        for (i, (doc, start, _, name)) in tokens.iter().enumerate() {
            let text = files[*doc].1;
            let def = if is_item(*doc, *start) {
                Some(i)
            } else {
                first_def.get(name).copied()
            };
            index.ranges.push(RangeRef {
                doc: *doc,
                start: pos(text, *start),
                def,
            });
        }
        let paths = files
            .iter()
            .map(|(p, t)| ((*p).to_string(), (*t).to_string()))
            .collect();
        let file_of_doc: Vec<Option<usize>> = (0..files.len()).map(Some).collect();
        Project::assemble(paths, &file_of_doc, &index).expect("fixture parses")
    }

    fn pos(text: &str, at: usize) -> Pos {
        let before = &text[..at];
        let line = before.matches('\n').count();
        let col = before.rsplit('\n').next().map_or(0, str::len);
        Pos {
            line: u32::try_from(line).expect("small"),
            col: u32::try_from(col).expect("small"),
        }
    }

    fn identifiers(text: &str) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        let mut start = None;
        for (i, c) in text.char_indices().chain([(text.len(), ' ')]) {
            let word = c.is_alphanumeric() || c == '_';
            match (word, start) {
                (true, None) => start = Some(i),
                (false, Some(s)) => {
                    if !text[s..i].starts_with(|d: char| d.is_ascii_digit()) {
                        out.push((s, i));
                    }
                    start = None;
                }
                _ => {}
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn module_paths() {
        let cases = [
            ("src/core/rope.rs", "core::rope", "core"),
            ("src/editor/mod.rs", "editor", "editor"),
            ("src/lib.rs", "crate", "crate"),
            ("src/main.rs", "main", "main"),
            ("xtask/src/main.rs", "xtask", "xtask"),
            ("xtask/src/graph/json.rs", "xtask::graph::json", "xtask"),
            ("tests/motions.rs", "tests::motions", "tests"),
        ];
        for (path, module, top) in cases {
            assert_eq!(
                module_of(path),
                (module.to_string(), top.to_string()),
                "{path}"
            );
        }
    }

    #[test]
    fn resolves_a_use_to_the_definition() {
        let project = testing::project(&[
            ("src/a.rs", "pub struct Thing;\n"),
            ("src/b.rs", "fn make() -> Thing { Thing }\n"),
        ]);
        let in_b: Vec<&Ref> = project
            .refs
            .iter()
            .filter(|r| r.file == 1 && !r.is_def)
            .collect();
        let thing = in_b
            .iter()
            .find(|r| r.def.is_some_and(|d| d.file == 0))
            .expect("a use of Thing");
        let id = project
            .target_item(thing.def.expect("def"))
            .expect("an item");
        assert_eq!(project.item(id).name, "Thing");
        assert_eq!(project.tops, vec!["a", "b"]);
    }
}
